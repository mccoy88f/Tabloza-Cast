//! Cast Streaming (the protocol behind Chrome «Cast tab»): the built-in mirroring receiver,
//! an OFFER/ANSWER on the webrtc namespace, then encrypted RTP over UDP with RTCP sender reports.
//! Spike: video only, no retransmission yet.

use super::channel::{APP_TIMEOUT, Channel, PLATFORM, RECEIVER};
use cast_core::{CastError, ErrorCode};
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Google's built-in audio/video mirroring receiver.
pub const MIRRORING_APP: &str = "0F5096E8";
const WEBRTC: &str = "urn:x-cast:com.google.cast.webrtc";
const VIDEO_PAYLOAD_TYPE: u8 = 96;
const MAX_PAYLOAD: usize = 1200;
const VIDEO_CLOCK: u64 = 90_000;

/// Video stream proposed to the receiver.
#[derive(Clone, Debug)]
pub struct VideoOffer {
    /// "h264" or "vp8".
    pub codec: &'static str,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub max_bitrate: u32,
    /// Playout delay the receiver should target, in milliseconds.
    pub target_delay_ms: u32,
}

pub struct Mirroring {
    receiver: SocketAddr,
    udp: UdpSocket,
    ssrc: u32,
    key: [u8; 16],
    iv_mask: [u8; 16],
    frame_id: u32,
    sequence: u16,
    packets: u32,
    octets: u32,
    started: Instant,
    app_session_id: String,
    control: SocketAddr,
    stop: Arc<AtomicBool>,
    keepalive: Option<JoinHandle<()>>,
    rtcp_received: Arc<AtomicU64>,
    last_report: Option<Instant>,
    /// Last frame id (8 bits) the receiver acknowledged in Cast feedback, and NACKed packets seen.
    last_ack: Option<u8>,
    nacks: u64,
}

/// Launch the mirroring receiver and negotiate one video stream.
pub fn start(address: SocketAddr, video: &VideoOffer) -> Result<Mirroring, CastError> {
    let mut channel = Channel::open(address)?;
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
        .ok_or_else(super::channel::rejected)?;
    let transport = app["transportId"]
        .as_str()
        .ok_or_else(super::channel::rejected)?
        .to_owned();
    let app_session_id = app["sessionId"]
        .as_str()
        .ok_or_else(super::channel::rejected)?
        .to_owned();
    channel.connect(&transport)?;

    let mut secret = [0u8; 36];
    Channel::random(&mut secret)?;
    let key: [u8; 16] = secret[..16].try_into().expect("16 bytes");
    let iv_mask: [u8; 16] = secret[16..32].try_into().expect("16 bytes");
    // SSRCs are small non-zero numbers in Chrome; keep the high bit clear.
    let ssrc = (u32::from_be_bytes(secret[32..36].try_into().expect("4 bytes")) & 0x7FFF_FFFF) | 1;

    let offer = json!({
        "type": "OFFER",
        "offer": {
            "castMode": "mirroring",
            "receiverGetStatus": true,
            "supportedStreams": [{
                "index": 0,
                "type": "video_source",
                "codecName": video.codec,
                "rtpProfile": "cast",
                "rtpPayloadType": VIDEO_PAYLOAD_TYPE,
                "ssrc": ssrc,
                "targetDelay": video.target_delay_ms,
                "aesKey": hex(&key),
                "aesIvMask": hex(&iv_mask),
                "timeBase": "1/90000",
                "receiverRtcpEventLog": false,
                "maxFrameRate": format!("{}/1", video.fps),
                "maxBitRate": video.max_bitrate,
                "resolutions": [{"width": video.width, "height": video.height}],
            }],
        },
    });
    let answer: Value =
        channel.request_keyed(WEBRTC, &transport, offer, "ANSWER", APP_TIMEOUT, "seqNum")?;
    if answer["result"] != "ok" {
        return Err(CastError {
            code: ErrorCode::ReceiverRejected,
            message: "Il ricevitore ha rifiutato i formati proposti.",
        });
    }
    let port = answer["answer"]["udpPort"]
        .as_u64()
        .filter(|p| (1..=65535).contains(p))
        .ok_or_else(super::channel::rejected)? as u16;
    if !answer["answer"]["sendIndexes"]
        .as_array()
        .is_some_and(|i| i.iter().any(|x| x == 0))
    {
        return Err(CastError {
            code: ErrorCode::ReceiverRejected,
            message: "Il ricevitore non accetta il video proposto.",
        });
    }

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
        ssrc,
        key,
        iv_mask,
        frame_id: 0,
        sequence: 0,
        packets: 0,
        octets: 0,
        started: Instant::now(),
        app_session_id,
        control: address,
        stop,
        keepalive: Some(keepalive),
        rtcp_received: Arc::new(AtomicU64::new(0)),
        last_report: None,
        last_ack: None,
        nacks: 0,
    })
}

impl Mirroring {
    pub fn receiver(&self) -> SocketAddr {
        self.receiver
    }

    /// RTCP packets received from the receiver so far (feedback proves it is decoding).
    pub fn rtcp_received(&self) -> u64 {
        self.rtcp_received.load(Ordering::Relaxed)
    }

    /// Send one encoded video frame captured `capture` after the session start.
    pub fn send_video(
        &mut self,
        frame: &[u8],
        capture: Duration,
        keyframe: bool,
    ) -> Result<(), CastError> {
        let rtp_ts = (capture.as_micros() as u64 * VIDEO_CLOCK / 1_000_000) as u32;
        let mut data = frame.to_vec();
        encrypt(&self.key, &self.iv_mask, self.frame_id, &mut data);
        let chunks: Vec<&[u8]> = data.chunks(MAX_PAYLOAD).collect();
        let max_packet_id = (chunks.len() - 1) as u16;
        let reference = if keyframe {
            self.frame_id
        } else {
            self.frame_id.wrapping_sub(1)
        };
        for (packet_id, chunk) in chunks.iter().enumerate() {
            let mut packet = Vec::with_capacity(chunk.len() + 20);
            let marker = if packet_id as u16 == max_packet_id {
                0x80
            } else {
                0x00
            };
            packet.extend_from_slice(&[0x80, marker | VIDEO_PAYLOAD_TYPE]);
            packet.extend_from_slice(&self.sequence.to_be_bytes());
            packet.extend_from_slice(&rtp_ts.to_be_bytes());
            packet.extend_from_slice(&self.ssrc.to_be_bytes());
            // Cast header: key frame, reference frame id present, no extensions.
            packet.push(if keyframe { 0x80 } else { 0x00 } | 0x40);
            packet.push(self.frame_id as u8);
            packet.extend_from_slice(&(packet_id as u16).to_be_bytes());
            packet.extend_from_slice(&max_packet_id.to_be_bytes());
            packet.push(reference as u8);
            packet.extend_from_slice(chunk);
            self.send_udp(&packet);
            self.sequence = self.sequence.wrapping_add(1);
            self.packets = self.packets.wrapping_add(1);
            self.octets = self.octets.wrapping_add(chunk.len() as u32);
        }
        self.frame_id = self.frame_id.wrapping_add(1);
        if self
            .last_report
            .is_none_or(|at| at.elapsed() >= Duration::from_millis(500))
        {
            self.sender_report(capture);
        }
        self.drain_rtcp();
        Ok(())
    }

    /// RTCP sender report: maps the RTP clock to wall-clock time for playout and lip sync.
    fn sender_report(&mut self, now_capture: Duration) {
        let rtp_ts = (now_capture.as_micros() as u64 * VIDEO_CLOCK / 1_000_000) as u32;
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let ntp_seconds = (since_epoch.as_secs() + 2_208_988_800) as u32;
        let ntp_fraction = ((u64::from(since_epoch.subsec_nanos()) << 32) / 1_000_000_000) as u32;
        let mut report = vec![0x80, 200, 0x00, 0x06];
        report.extend_from_slice(&self.ssrc.to_be_bytes());
        report.extend_from_slice(&ntp_seconds.to_be_bytes());
        report.extend_from_slice(&ntp_fraction.to_be_bytes());
        report.extend_from_slice(&rtp_ts.to_be_bytes());
        report.extend_from_slice(&self.packets.to_be_bytes());
        report.extend_from_slice(&self.octets.to_be_bytes());
        self.send_udp(&report);
        self.last_report = Some(Instant::now());
    }

    /// Last frame id acknowledged by the receiver and the number of missing-packet reports.
    pub fn feedback(&self) -> (Option<u8>, u64) {
        (self.last_ack, self.nacks)
    }

    fn drain_rtcp(&mut self) {
        let mut buffer = [0u8; 2048];
        while let Ok(size) = self.udp.recv(&mut buffer) {
            if size == 0 {
                continue;
            }
            self.rtcp_received.fetch_add(1, Ordering::Relaxed);
            // Compound RTCP: look for payload-specific feedback (PT 206, FMT 15) named "CAST":
            // [sender ssrc][media ssrc]["CAST"][ack frame id][loss fields count][target delay 16]…
            let mut rest = &buffer[..size];
            while rest.len() >= 4 {
                let length = (usize::from(u16::from_be_bytes([rest[2], rest[3]])) + 1) * 4;
                if length > rest.len() {
                    break;
                }
                let packet = &rest[..length];
                if packet[1] == 206
                    && packet[0] & 0x1F == 15
                    && packet.len() >= 20
                    && &packet[12..16] == b"CAST"
                {
                    self.last_ack = Some(packet[16]);
                    self.nacks += u64::from(packet[17]);
                }
                rest = &rest[length..];
            }
        }
    }

    fn send_udp(&self, packet: &[u8]) {
        // Non-blocking socket: retry briefly when the kernel buffer is full.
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

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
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
        // The keepalive thread ends when the receiver closes its connection.
        let _ = self.keepalive.take();
        Ok(())
    }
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
