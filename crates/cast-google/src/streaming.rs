//! Cast Streaming (the protocol behind Chrome «Cast tab»): the built-in mirroring receiver,
//! an OFFER/ANSWER on the webrtc namespace, then encrypted RTP over UDP with RTCP. Each stream
//! (video, audio) has its own SSRC, AES key, frame ids and acknowledgements. Packets the receiver
//! reports missing are sent again from a short history; a picture-loss report asks the host for
//! a keyframe.

use super::channel::{APP_TIMEOUT, Channel, PLATFORM, RECEIVER, rejected};
use cast_core::{CastError, ErrorCode};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Google's built-in audio/video mirroring receiver.
pub const MIRRORING_APP: &str = "0F5096E8";
const WEBRTC: &str = "urn:x-cast:com.google.cast.webrtc";
const MAX_PAYLOAD: usize = 1200;
/// Frames kept for retransmission (about four seconds of video at 30 fps).
const HISTORY: usize = 128;

/// Video stream proposed to the receiver.
#[derive(Clone, Debug)]
pub struct VideoOffer {
    /// "h264" or "vp8".
    pub codec: &'static str,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub max_bitrate: u32,
}

/// Audio stream proposed to the receiver.
#[derive(Clone, Debug)]
pub struct AudioOffer {
    /// "aac" or "opus".
    pub codec: &'static str,
    pub sample_rate: u32,
    pub channels: u32,
    pub bitrate: u32,
}

/// What to propose; `target_delay_ms` is the playout delay the receiver should keep.
#[derive(Clone, Debug)]
pub struct Offer {
    pub video: Option<VideoOffer>,
    pub audio: Option<AudioOffer>,
    pub target_delay_ms: u32,
}

/// Stream statistics for diagnostics.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct MirrorStats {
    pub video_frames: u64,
    pub audio_frames: u64,
    pub rtcp_packets: u64,
    pub retransmitted_packets: u64,
    pub keyframe_requests: u64,
    pub last_video_ack: Option<u8>,
    pub last_audio_ack: Option<u8>,
}

struct Output {
    ssrc: u32,
    payload_type: u8,
    clock: u64,
    key: [u8; 16],
    iv_mask: [u8; 16],
    frame_id: u32,
    sequence: u16,
    packets: u32,
    octets: u32,
    /// Sent packets by 8-bit frame id, for retransmission.
    history: VecDeque<(u8, Vec<Vec<u8>>)>,
    last_ack: Option<u8>,
    frames: u64,
}

impl Output {
    fn new(payload_type: u8, clock: u64) -> Result<Self, CastError> {
        let mut secret = [0u8; 36];
        Channel::random(&mut secret)?;
        Ok(Self {
            ssrc: (u32::from_be_bytes(secret[32..36].try_into().expect("4 bytes")) & 0x7FFF_FFFF)
                | 1,
            payload_type,
            clock,
            key: secret[..16].try_into().expect("16 bytes"),
            iv_mask: secret[16..32].try_into().expect("16 bytes"),
            frame_id: 0,
            sequence: 0,
            packets: 0,
            octets: 0,
            history: VecDeque::with_capacity(HISTORY),
            last_ack: None,
            frames: 0,
        })
    }

    fn rtp_time(&self, at: Duration) -> u32 {
        (at.as_micros() as u64 * self.clock / 1_000_000) as u32
    }

    /// Encrypt and packetise one frame; returns the packets to send.
    fn packetise(&mut self, frame: &[u8], at: Duration, keyframe: bool) -> Vec<Vec<u8>> {
        let rtp_ts = self.rtp_time(at);
        let mut data = frame.to_vec();
        encrypt(&self.key, &self.iv_mask, self.frame_id, &mut data);
        let chunks: Vec<&[u8]> = if data.is_empty() {
            vec![&data[..]]
        } else {
            data.chunks(MAX_PAYLOAD).collect()
        };
        let max_packet_id = (chunks.len() - 1) as u16;
        let reference = if keyframe {
            self.frame_id
        } else {
            self.frame_id.wrapping_sub(1)
        };
        let mut packets = Vec::with_capacity(chunks.len());
        for (packet_id, chunk) in chunks.iter().enumerate() {
            let mut packet = Vec::with_capacity(chunk.len() + 20);
            let marker = if packet_id as u16 == max_packet_id {
                0x80
            } else {
                0x00
            };
            packet.extend_from_slice(&[0x80, marker | self.payload_type]);
            packet.extend_from_slice(&self.sequence.to_be_bytes());
            packet.extend_from_slice(&rtp_ts.to_be_bytes());
            packet.extend_from_slice(&self.ssrc.to_be_bytes());
            // Cast header: key frame bit, reference frame id present, no extensions.
            packet.push(if keyframe { 0x80 } else { 0x00 } | 0x40);
            packet.push(self.frame_id as u8);
            packet.extend_from_slice(&(packet_id as u16).to_be_bytes());
            packet.extend_from_slice(&max_packet_id.to_be_bytes());
            packet.push(reference as u8);
            packet.extend_from_slice(chunk);
            self.sequence = self.sequence.wrapping_add(1);
            self.packets = self.packets.wrapping_add(1);
            self.octets = self.octets.wrapping_add(chunk.len() as u32);
            packets.push(packet);
        }
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history
            .push_back((self.frame_id as u8, packets.clone()));
        self.frame_id = self.frame_id.wrapping_add(1);
        self.frames += 1;
        packets
    }

    /// Sender report mapping this stream's clock to wall-clock time.
    fn sender_report(&self, at: Duration) -> Vec<u8> {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let ntp_seconds = (since_epoch.as_secs() + 2_208_988_800) as u32;
        let ntp_fraction = ((u64::from(since_epoch.subsec_nanos()) << 32) / 1_000_000_000) as u32;
        let mut report = vec![0x80, 200, 0x00, 0x06];
        report.extend_from_slice(&self.ssrc.to_be_bytes());
        report.extend_from_slice(&ntp_seconds.to_be_bytes());
        report.extend_from_slice(&ntp_fraction.to_be_bytes());
        report.extend_from_slice(&self.rtp_time(at).to_be_bytes());
        report.extend_from_slice(&self.packets.to_be_bytes());
        report.extend_from_slice(&self.octets.to_be_bytes());
        report
    }

    /// Packets of `frame` to resend: one packet id, or all of them for 0xFFFF.
    fn lost(&self, frame: u8, packet: u16, bitmask: u8) -> Vec<Vec<u8>> {
        let Some((_, packets)) = self.history.iter().rev().find(|(id, _)| *id == frame) else {
            return Vec::new();
        };
        if packet == 0xFFFF {
            return packets.clone();
        }
        let mut wanted = vec![packet];
        for bit in 0..8u16 {
            if bitmask & (1 << bit) != 0 {
                wanted.push(packet.wrapping_add(bit + 1));
            }
        }
        wanted
            .into_iter()
            .filter_map(|id| packets.get(usize::from(id)).cloned())
            .collect()
    }
}

pub struct Mirroring {
    receiver: SocketAddr,
    udp: UdpSocket,
    video: Option<Output>,
    audio: Option<Output>,
    started: Instant,
    app_session_id: String,
    control: SocketAddr,
    stop: Arc<AtomicBool>,
    keepalive: Option<JoinHandle<()>>,
    last_report: Option<Instant>,
    stats: MirrorStats,
    keyframe_wanted: bool,
    last_feedback: Option<Instant>,
}

/// Launch the mirroring receiver and negotiate the offered streams. Another running app is
/// a `SessionConflict` unless `replace_running_app` is set (only after the user agreed).
pub fn start(
    address: SocketAddr,
    offer: &Offer,
    replace_running_app: bool,
) -> Result<Mirroring, CastError> {
    if offer.video.is_none() && offer.audio.is_none() {
        return Err(CastError {
            code: ErrorCode::InvalidSource,
            message: "Proporre almeno un flusso audio o video.",
        });
    }
    let mut channel = Channel::open(address)?;
    let status: Value = channel.request(
        RECEIVER,
        PLATFORM,
        json!({"type": "GET_STATUS"}),
        "RECEIVER_STATUS",
    )?;
    let busy = status["status"]["applications"]
        .as_array()
        .is_some_and(|apps| {
            apps.iter().any(|app| {
                app["isIdleScreen"] != true
                    && app["appId"] != "E8C28D3C"
                    && app["appId"] != MIRRORING_APP
            })
        });
    if busy && !replace_running_app {
        return Err(CastError {
            code: ErrorCode::SessionConflict,
            message: "Il ricevitore Google Cast è già occupato.",
        });
    }
    let launched: Value = channel.request_within(
        RECEIVER,
        PLATFORM,
        json!({"type": "LAUNCH", "appId": MIRRORING_APP}),
        "RECEIVER_STATUS",
        APP_TIMEOUT,
    )?;
    let app = launched["status"]["applications"]
        .as_array()
        .and_then(|apps| apps.iter().find(|app| app["appId"] == MIRRORING_APP))
        .cloned()
        .ok_or_else(rejected)?;
    let transport = app["transportId"].as_str().ok_or_else(rejected)?.to_owned();
    let app_session_id = app["sessionId"].as_str().ok_or_else(rejected)?.to_owned();
    channel.connect(&transport)?;

    let mut video = offer
        .video
        .as_ref()
        .map(|_| Output::new(96, 90_000))
        .transpose()?;
    let mut audio = offer
        .audio
        .as_ref()
        .map(|a| Output::new(127, u64::from(a.sample_rate)))
        .transpose()?;
    let mut streams = Vec::new();
    if let (Some(v), Some(out)) = (&offer.video, &video) {
        streams.push(json!({
            "index": 0, "type": "video_source", "codecName": v.codec, "rtpProfile": "cast",
            "rtpPayloadType": out.payload_type, "ssrc": out.ssrc, "targetDelay": offer.target_delay_ms,
            "aesKey": hex(&out.key), "aesIvMask": hex(&out.iv_mask), "timeBase": "1/90000",
            "receiverRtcpEventLog": false, "maxFrameRate": format!("{}/1", v.fps), "maxBitRate": v.max_bitrate,
            "resolutions": [{"width": v.width, "height": v.height}],
        }));
    }
    if let (Some(a), Some(out)) = (&offer.audio, &audio) {
        streams.push(json!({
            "index": 1, "type": "audio_source", "codecName": a.codec, "rtpProfile": "cast",
            "rtpPayloadType": out.payload_type, "ssrc": out.ssrc, "targetDelay": offer.target_delay_ms,
            "aesKey": hex(&out.key), "aesIvMask": hex(&out.iv_mask), "timeBase": format!("1/{}", a.sample_rate),
            "receiverRtcpEventLog": false, "bitRate": a.bitrate, "sampleRate": a.sample_rate, "channels": a.channels,
        }));
    }
    let request = json!({"type": "OFFER", "offer": {"castMode": "mirroring", "receiverGetStatus": true, "supportedStreams": streams}});
    let answer: Value =
        channel.request_keyed(WEBRTC, &transport, request, "ANSWER", APP_TIMEOUT, "seqNum")?;
    if answer["result"] != "ok" {
        return Err(CastError {
            code: ErrorCode::ReceiverRejected,
            message: "Il ricevitore ha rifiutato i formati proposti.",
        });
    }
    let accepted: Vec<u64> = answer["answer"]["sendIndexes"]
        .as_array()
        .map(|i| i.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();
    if !accepted.contains(&0) {
        video = None;
    }
    if !accepted.contains(&1) {
        audio = None;
    }
    if video.is_none() && audio.is_none() {
        return Err(CastError {
            code: ErrorCode::ReceiverRejected,
            message: "Il ricevitore non accetta nessuno dei flussi proposti.",
        });
    }
    let port = answer["answer"]["udpPort"]
        .as_u64()
        .filter(|p| (1..=65535).contains(p))
        .ok_or_else(rejected)? as u16;

    let receiver = SocketAddr::new(address.ip(), port);
    let bind: SocketAddr = match address.ip() {
        IpAddr::V4(_) => "0.0.0.0:0".parse().expect("addr"),
        IpAddr::V6(_) => "[::]:0".parse().expect("addr"),
    };
    let udp = UdpSocket::bind(bind).map_err(|_| unreachable())?;
    udp.connect(receiver).map_err(|_| unreachable())?;
    udp.set_nonblocking(true).map_err(|_| unreachable())?;

    let stop = Arc::new(AtomicBool::new(false));
    let keepalive = {
        let stop = stop.clone();
        thread::Builder::new()
            .name("unycast-cast-keepalive".into())
            .spawn(move || channel.serve_heartbeats(&stop))
            .map_err(|_| unreachable())?
    };
    Ok(Mirroring {
        receiver,
        udp,
        video,
        audio,
        started: Instant::now(),
        app_session_id,
        control: address,
        stop,
        keepalive: Some(keepalive),
        last_report: None,
        stats: MirrorStats::default(),
        keyframe_wanted: false,
        last_feedback: None,
    })
}

impl Mirroring {
    pub fn receiver(&self) -> SocketAddr {
        self.receiver
    }

    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// When the receiver last acknowledged frames (None before the first acknowledgement).
    pub fn last_feedback(&self) -> Option<Instant> {
        self.last_feedback
    }

    pub fn stats(&self) -> MirrorStats {
        let mut stats = self.stats;
        stats.video_frames = self.video.as_ref().map_or(0, |o| o.frames);
        stats.audio_frames = self.audio.as_ref().map_or(0, |o| o.frames);
        stats.last_video_ack = self.video.as_ref().and_then(|o| o.last_ack);
        stats.last_audio_ack = self.audio.as_ref().and_then(|o| o.last_ack);
        stats
    }

    /// True once after the receiver lost a picture: the host should send a keyframe next.
    pub fn take_keyframe_request(&mut self) -> bool {
        std::mem::take(&mut self.keyframe_wanted)
    }

    /// Send one encoded video frame; `at` is its capture time on the session clock.
    pub fn send_video(
        &mut self,
        frame: &[u8],
        at: Duration,
        keyframe: bool,
    ) -> Result<(), CastError> {
        let Some(out) = self.video.as_mut() else {
            return Ok(());
        };
        for packet in out.packetise(frame, at, keyframe) {
            self.send_udp(&packet);
        }
        self.after_send(at);
        Ok(())
    }

    /// Send one encoded audio frame (AAC raw access unit or Opus packet).
    pub fn send_audio(&mut self, frame: &[u8], at: Duration) -> Result<(), CastError> {
        let Some(out) = self.audio.as_mut() else {
            return Ok(());
        };
        // Audio frames decode independently: every one is a key frame.
        for packet in out.packetise(frame, at, true) {
            self.send_udp(&packet);
        }
        self.after_send(at);
        Ok(())
    }

    fn after_send(&mut self, at: Duration) {
        if self
            .last_report
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
        {
            for out in [&self.video, &self.audio].into_iter().flatten() {
                let report = out.sender_report(at);
                self.send_udp(&report);
            }
            self.last_report = Some(Instant::now());
        }
        self.drain_rtcp();
    }

    fn drain_rtcp(&mut self) {
        let mut buffer = [0u8; 2048];
        while let Ok(size) = self.udp.recv(&mut buffer) {
            self.stats.rtcp_packets += 1;
            for (kind, fmt, media_ssrc, packet) in rtcp_packets(&buffer[..size]) {
                if kind == 206 && fmt == 15 && packet.len() >= 20 && &packet[12..16] == b"CAST" {
                    self.on_cast_feedback(media_ssrc, &packet[16..]);
                } else if kind == 206
                    && fmt == 1
                    && self.video.as_ref().is_some_and(|o| o.ssrc == media_ssrc)
                {
                    // Picture loss indication.
                    self.keyframe_wanted = true;
                    self.stats.keyframe_requests += 1;
                }
            }
        }
    }

    /// Cast feedback: [ack frame id][loss field count][target delay 16][loss fields: frame 8, packet 16, bitmask 8].
    fn on_cast_feedback(&mut self, media_ssrc: u32, body: &[u8]) {
        let resend = {
            let Some(out) = [self.video.as_mut(), self.audio.as_mut()]
                .into_iter()
                .flatten()
                .find(|o| o.ssrc == media_ssrc)
            else {
                return;
            };
            out.last_ack = Some(body[0]);
            self.last_feedback = Some(Instant::now());
            let count = usize::from(body[1]);
            let mut resend = Vec::new();
            for field in body[4..].chunks_exact(4).take(count) {
                resend.extend(out.lost(
                    field[0],
                    u16::from_be_bytes([field[1], field[2]]),
                    field[3],
                ));
            }
            resend
        };
        self.stats.retransmitted_packets += resend.len() as u64;
        for packet in resend {
            self.send_udp(&packet);
        }
    }

    fn send_udp(&self, packet: &[u8]) {
        for _ in 0..50 {
            match self.udp.send(packet) {
                Ok(_) => return,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(1))
                }
                Err(_) => return,
            }
        }
    }

    /// Stop the mirroring app started by this session.
    pub fn stop(mut self) -> Result<(), CastError> {
        self.stop.store(true, Ordering::Relaxed);
        let mut channel = Channel::open(self.control)?;
        let _: Value = channel.request_within(
            RECEIVER,
            PLATFORM,
            json!({"type": "STOP", "sessionId": self.app_session_id}),
            "RECEIVER_STATUS",
            APP_TIMEOUT,
        )?;
        let _ = self.keepalive.take();
        Ok(())
    }
}

/// Compound RTCP packet split into (packet type, format/count, media SSRC, packet). Packets
/// shorter than 12 bytes (receiver reports without blocks, BYE, ...) are valid RTCP but carry no
/// media SSRC: they are skipped, never indexed.
fn rtcp_packets(mut rest: &[u8]) -> Vec<(u8, u8, u32, &[u8])> {
    let mut out = Vec::new();
    while rest.len() >= 4 {
        let length = (usize::from(u16::from_be_bytes([rest[2], rest[3]])) + 1) * 4;
        if length > rest.len() {
            break;
        }
        let packet = &rest[..length];
        if packet.len() >= 12 {
            let ssrc = u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]);
            out.push((packet[1], packet[0] & 0x1F, ssrc, packet));
        }
        rest = &rest[length..];
    }
    out
}

/// AES-128-CTR over the whole frame; nonce = IV mask with the frame id XOR-ed into bytes 8..12.
fn encrypt(key: &[u8; 16], iv_mask: &[u8; 16], frame_id: u32, data: &mut [u8]) {
    use aes::cipher::{KeyIvInit, StreamCipher};
    let mut nonce = *iv_mask;
    for (byte, id) in nonce[8..12].iter_mut().zip(frame_id.to_be_bytes()) {
        *byte ^= id;
    }
    let mut cipher = ctr::Ctr128BE::<aes::Aes128>::new(key.into(), &nonce.into());
    cipher.apply_keystream(data);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unreachable() -> CastError {
    CastError {
        code: ErrorCode::NetworkUnreachable,
        message: "Impossibile aprire il canale media verso il ricevitore.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_compound_rtcp_without_reading_past_short_packets() {
        // Empty receiver report (4 bytes), BYE with one SSRC (8 bytes), then a PLI (12 bytes).
        let mut buf = vec![0x80, 201, 0, 0];
        buf.extend([0x81, 203, 0, 1, 1, 2, 3, 4]);
        buf.extend([0x81, 206, 0, 2, 0, 0, 0, 9, 0, 0, 0, 7]);
        let packets = rtcp_packets(&buf);
        assert_eq!(packets.len(), 1);
        assert_eq!((packets[0].0, packets[0].1, packets[0].2), (206, 1, 7));
        // Truncated or tiny input: nothing, no panic.
        assert!(rtcp_packets(&[0x80, 201]).is_empty());
        assert!(rtcp_packets(&[0x80, 206, 0, 9, 0, 0]).is_empty());
    }

    #[test]
    fn packetises_with_cast_header_and_encrypts_per_frame() {
        let mut out = Output::new(96, 90_000).unwrap();
        let frame = vec![7u8; 3000];
        let packets = out.packetise(&frame, Duration::from_millis(100), true);
        assert_eq!(packets.len(), 3);
        let first = &packets[0];
        assert_eq!(first[0], 0x80);
        assert_eq!(first[1] & 0x7F, 96);
        assert_eq!(packets[2][1] & 0x80, 0x80, "marker on the last packet");
        assert_eq!(first[12] & 0xC0, 0xC0, "key frame with reference id");
        assert_eq!(
            u16::from_be_bytes([first[16], first[17]]),
            2,
            "max packet id"
        );
        // Decrypting the joined payloads restores the frame.
        let mut data: Vec<u8> = packets.iter().flat_map(|p| p[19..].to_vec()).collect();
        encrypt(&out.key, &out.iv_mask, 0, &mut data);
        assert_eq!(data, frame);
        assert_eq!(out.frame_id, 1);
    }

    #[test]
    fn resends_reported_packets_from_history() {
        let mut out = Output::new(96, 90_000).unwrap();
        out.packetise(&vec![1u8; 5000], Duration::ZERO, true);
        assert_eq!(out.lost(0, 0xFFFF, 0).len(), 5);
        assert_eq!(
            out.lost(0, 1, 0b0000_0101).len(),
            3,
            "packet 1, plus 2 and 4 from the bitmask"
        );
        assert!(out.lost(9, 0, 0).is_empty());
    }
}
