//! Live HLS stream served on the LAN from audio and video encoded by the host.
//!
//! The host pushes H.264 access units (Annex B, no B-frames) and AAC-LC ADTS frames with their
//! presentation times. The stream cuts MPEG-TS segments on keyframes, keeps a sliding live
//! playlist and serves both over HTTP to private and link-local addresses only. A receiver loads
//! `url_for(receiver_ip)` as a live HLS source.

mod es;
mod server;
mod ts;

use cast_core::{CastError, ErrorCode};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use ts::{AUDIO_PID, Muxer, PTS_OFFSET, Pes, VIDEO_PID};

/// Settings for a live stream.
#[derive(Clone, Copy, Debug)]
pub struct StreamConfig {
    /// Minimum segment length; segments end on the first keyframe after it.
    pub segment_target: Duration,
    /// Segments kept in the live playlist.
    pub window: usize,
    /// Where the receiver should start, in segments behind the live edge (`EXT-X-START`).
    /// Fewer means less delay; players that stall at the edge need about three.
    pub start_behind: u32,
}

impl Default for StreamConfig {
    fn default() -> Self {
        // 2 s segments: receivers stay about three segments behind the live edge and stall with
        // shorter ones (measured on a BRAVIA with 1 s segments).
        Self {
            segment_target: Duration::from_secs(2),
            window: 8,
            start_behind: 3,
        }
    }
}

/// Counters for the host (diagnostics and the panel).
#[derive(Clone, Copy, Debug, Default)]
pub struct StreamStats {
    pub video_frames: u64,
    pub audio_frames: u64,
    pub segments: u64,
    pub requests: u64,
}

/// Receives every frame pushed into the stream, besides the HLS output (e.g. a Cast Streaming
/// session). Called on the host's thread, outside the stream lock.
pub trait FrameSink: Send {
    /// One H.264 access unit (Annex B; keyframes carry SPS and PPS). Return false to be removed.
    fn video(&mut self, access_unit: &[u8], pts_us: u64, keyframe: bool) -> bool;
    /// One AAC ADTS frame. Return false to be removed.
    fn audio(&mut self, adts_frame: &[u8], pts_us: u64) -> bool;
}

/// The sinks attached to a stream, shared with the sessions that own them.
#[derive(Default)]
pub struct Sinks {
    list: Mutex<Vec<(u64, Box<dyn FrameSink>)>>,
    next: AtomicU64,
    keyframe_wanted: AtomicBool,
}

impl Sinks {
    pub fn add(&self, sink: Box<dyn FrameSink>) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut list) = self.list.lock() {
            list.push((id, sink));
        }
        // A new receiver can only start from a keyframe.
        self.request_keyframe();
        id
    }

    pub fn remove(&self, id: u64) {
        if let Ok(mut list) = self.list.lock() {
            list.retain(|(sink, _)| *sink != id);
        }
    }

    pub fn request_keyframe(&self) {
        self.keyframe_wanted.store(true, Ordering::Relaxed);
    }

    fn each(&self, mut f: impl FnMut(&mut dyn FrameSink) -> bool) {
        if let Ok(mut list) = self.list.lock() {
            list.retain_mut(|(_, sink)| f(sink.as_mut()));
        }
    }
}

pub struct Stream {
    shared: Arc<Shared>,
    port: u16,
    token: String,
    server: Mutex<Option<JoinHandle<()>>>,
    sinks: Arc<Sinks>,
    audio_format: Mutex<Option<(u32, u32)>>,
}

pub(crate) struct Shared {
    state: Mutex<State>,
    produced: Condvar,
    pub(crate) stopped: AtomicBool,
    pub(crate) requests: AtomicU64,
}

struct State {
    config: StreamConfig,
    muxer: Muxer,
    building: Option<Building>,
    segments: VecDeque<Segment>,
    next_sequence: u64,
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    last_video: Option<u64>,
    last_audio: Option<u64>,
    video_frames: u64,
    audio_frames: u64,
}

struct Building {
    sequence: u64,
    start: u64,
    data: Vec<u8>,
}

#[derive(Clone)]
pub(crate) struct Segment {
    pub(crate) sequence: u64,
    pub(crate) seconds: f64,
    pub(crate) data: Arc<Vec<u8>>,
}

impl Stream {
    /// Start the HTTP server on an ephemeral port of every interface. Only LAN peers are served.
    pub fn start(config: StreamConfig) -> Result<Self, CastError> {
        if config.start_behind as usize >= config.window {
            return Err(invalid(
                "Il punto di partenza deve stare dentro la finestra della playlist.",
            ));
        }
        if config.window < 3
            || config.window > 60
            || config.segment_target.is_zero()
            || config.segment_target > Duration::from_secs(10)
        {
            return Err(invalid(
                "Specificare da 3 a 60 segmenti e una durata fino a 10 s.",
            ));
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                config,
                muxer: Muxer::default(),
                building: None,
                segments: VecDeque::new(),
                next_sequence: 0,
                sps: None,
                pps: None,
                last_video: None,
                last_audio: None,
                video_frames: 0,
                audio_frames: 0,
            }),
            produced: Condvar::new(),
            stopped: AtomicBool::new(false),
            requests: AtomicU64::new(0),
        });
        let token = random_token()?;
        let (port, handle) = server::spawn(shared.clone(), token.clone())?;
        Ok(Self {
            shared,
            port,
            token,
            server: Mutex::new(Some(handle)),
            sinks: Arc::new(Sinks::default()),
            audio_format: Mutex::new(None),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Extra outputs fed with every frame (Cast Streaming sessions).
    pub fn sinks(&self) -> Arc<Sinks> {
        self.sinks.clone()
    }

    /// True once when a receiver needs a keyframe (new session, picture lost): the host should
    /// make its encoder produce one now.
    pub fn take_keyframe_request(&self) -> bool {
        self.sinks.keyframe_wanted.swap(false, Ordering::Relaxed)
    }

    /// Sample rate and channels of the audio, from the first ADTS header.
    pub fn audio_format(&self) -> Option<(u32, u32)> {
        self.audio_format.lock().ok().and_then(|f| *f)
    }

    /// Playlist URL for `receiver` with its own start point, in segments behind the live edge.
    pub fn url_for_behind(&self, receiver: IpAddr, behind: u32) -> Result<String, CastError> {
        Ok(format!("{}?behind={behind}", self.url_for(receiver)?))
    }

    /// Playlist URL as seen from `receiver`: the host address on the route towards it.
    pub fn url_for(&self, receiver: IpAddr) -> Result<String, CastError> {
        let local = local_address_towards(receiver)?;
        Ok(format!(
            "http://{local}:{}/{}/live.m3u8",
            self.port, self.token
        ))
    }

    /// Push one H.264 access unit (Annex B). The first one must be a keyframe with SPS and PPS.
    pub fn push_video(
        &self,
        access_unit: &[u8],
        pts_us: u64,
        keyframe: bool,
    ) -> Result<(), CastError> {
        if access_unit.is_empty() {
            return Err(invalid("Frame video vuoto."));
        }
        let pts = to_ticks(pts_us);
        let mut state = self.lock()?;
        if state.last_video.is_some_and(|last| pts <= last) {
            return Err(invalid("I tempi del video devono crescere."));
        }
        let types = es::nal_types(access_unit);
        if keyframe {
            for unit in es::nal_units(access_unit) {
                match es::nal_types(unit).first() {
                    Some(7) => state.sps = Some(unit.to_vec()),
                    Some(8) => state.pps = Some(unit.to_vec()),
                    _ => {}
                }
            }
        }
        if state.building.is_none() && !keyframe {
            // Nothing to start from: wait for the first keyframe.
            return Ok(());
        }
        if keyframe && (state.sps.is_none() || state.pps.is_none()) {
            return Err(invalid("Il primo keyframe deve contenere SPS e PPS."));
        }
        if keyframe {
            let cut = match &state.building {
                None => true,
                Some(building) => {
                    pts.saturating_sub(building.start)
                        >= duration_ticks(state.config.segment_target)
                }
            };
            if cut {
                state.finish_segment(pts);
                state.begin_segment(pts);
                self.shared.produced.notify_all();
            }
        }
        let mut payload = Vec::with_capacity(access_unit.len() + 64);
        if types.first() != Some(&9) {
            payload.extend_from_slice(&es::AUD);
        }
        if keyframe && !types.contains(&7) {
            let (sps, pps) = (
                state.sps.clone().unwrap_or_default(),
                state.pps.clone().unwrap_or_default(),
            );
            payload.extend_from_slice(&sps);
            payload.extend_from_slice(&pps);
        }
        payload.extend_from_slice(access_unit);
        let State {
            muxer, building, ..
        } = &mut *state;
        let building = building.as_mut().expect("segment started on keyframe");
        muxer.pes(
            Pes {
                pid: VIDEO_PID,
                stream_id: 0xE0,
                pts,
                pcr: Some(pts - PTS_OFFSET),
                random_access: keyframe,
            },
            &payload,
            &mut building.data,
        );
        state.last_video = Some(pts);
        state.video_frames += 1;
        drop(state);
        self.sinks
            .each(|sink| sink.video(&payload, pts_us, keyframe));
        Ok(())
    }

    /// Push one or more AAC ADTS frames starting at `pts_us`.
    pub fn push_audio(&self, adts: &[u8], pts_us: u64) -> Result<(), CastError> {
        let frames = es::adts_frames(adts)
            .ok_or_else(|| invalid("L'audio deve essere AAC in frame ADTS."))?;
        let pts = to_ticks(pts_us);
        let mut state = self.lock()?;
        if state.last_audio.is_some_and(|last| pts <= last) {
            return Err(invalid("I tempi dell'audio devono crescere."));
        }
        let State {
            muxer, building, ..
        } = &mut *state;
        let Some(building) = building.as_mut() else {
            return Ok(()); // before the first keyframe
        };
        muxer.pes(
            Pes {
                pid: AUDIO_PID,
                stream_id: 0xC0,
                pts,
                pcr: None,
                random_access: false,
            },
            adts,
            &mut building.data,
        );
        state.last_audio = Some(pts);
        state.audio_frames += frames.len() as u64;
        drop(state);
        if let Some(first) = frames.first()
            && let Ok(mut format) = self.audio_format.lock()
            && format.is_none()
        {
            let channels = u32::from(((first[2] & 0x01) << 2) | (first[3] >> 6));
            *format = adts_sample_rate(first).map(|rate| (rate, channels.max(1)));
        }
        let rate = self
            .audio_format()
            .map_or(48_000, |(rate, _)| u64::from(rate));
        for (n, frame) in frames.iter().enumerate() {
            let at = pts_us + n as u64 * 1024 * 1_000_000 / rate;
            self.sinks.each(|sink| sink.audio(frame, at));
        }
        Ok(())
    }

    /// Wait until the playlist holds `segments` complete segments (receivers need a few to start).
    pub fn wait_ready(&self, segments: usize, timeout: Duration) -> Result<(), CastError> {
        let deadline = Instant::now() + timeout;
        let mut state = self.lock()?;
        while state.segments.len() < segments {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(CastError {
                    code: ErrorCode::Timeout,
                    message: "Il flusso non ha ancora abbastanza segmenti.",
                });
            }
            state = self
                .shared
                .produced
                .wait_timeout(state, left)
                .map_err(|_| internal())?
                .0;
        }
        Ok(())
    }

    pub fn stats(&self) -> StreamStats {
        let state = self.shared.state.lock();
        let (video_frames, audio_frames, segments) = match state {
            Ok(state) => (
                state.video_frames,
                state.audio_frames,
                state
                    .next_sequence
                    .saturating_sub(u64::from(state.building.is_some())),
            ),
            Err(_) => (0, 0, 0),
        };
        StreamStats {
            video_frames,
            audio_frames,
            segments,
            requests: self.shared.requests.load(Ordering::Relaxed),
        }
    }

    /// Stop serving. Pending requests end; the receiver sees the stream stop.
    pub fn close(&self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        if let Ok(mut server) = self.server.lock()
            && let Some(handle) = server.take()
        {
            let _ = handle.join();
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>, CastError> {
        self.shared.state.lock().map_err(|_| internal())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.close();
    }
}

impl State {
    fn begin_segment(&mut self, pts: u64) {
        let mut data = Vec::with_capacity(512 * 1024);
        self.muxer.tables(&mut data);
        self.building = Some(Building {
            sequence: self.next_sequence,
            start: pts,
            data,
        });
        self.next_sequence += 1;
    }

    fn finish_segment(&mut self, end: u64) {
        let Some(building) = self.building.take() else {
            return;
        };
        self.segments.push_back(Segment {
            sequence: building.sequence,
            seconds: end.saturating_sub(building.start) as f64 / 90_000.0,
            data: Arc::new(building.data),
        });
        while self.segments.len() > self.config.window {
            self.segments.pop_front();
        }
    }
}

impl Shared {
    /// Live playlist; `behind` overrides `config.start_behind` for one receiver's URL.
    pub(crate) fn playlist(&self, behind: Option<u32>) -> Option<String> {
        let state = self.state.lock().ok()?;
        let first = state.segments.front()?;
        // Start a few segments behind the live edge so the player never runs dry
        // (on a BRAVIA it otherwise sits at the edge and rebuffers at every segment).
        let behind = behind
            .filter(|&b| (b as usize) < state.config.window)
            .unwrap_or(state.config.start_behind);
        let start = state.config.segment_target.as_secs_f64() * f64::from(behind);
        let target = state
            .segments
            .iter()
            .map(|s| s.seconds.ceil() as u64)
            .max()
            .unwrap_or(1)
            .max(1);
        let mut out = format!(
            "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-START:TIME-OFFSET=-{start:.1},PRECISE=NO\n#EXT-X-MEDIA-SEQUENCE:{}\n",
            first.sequence
        );
        for segment in &state.segments {
            out.push_str(&format!(
                "#EXTINF:{:.3},\nseg{}.ts\n",
                segment.seconds, segment.sequence
            ));
        }
        Some(out)
    }

    pub(crate) fn segment(&self, sequence: u64) -> Option<Arc<Vec<u8>>> {
        let state = self.state.lock().ok()?;
        state
            .segments
            .iter()
            .find(|s| s.sequence == sequence)
            .map(|s| s.data.clone())
    }
}

fn to_ticks(pts_us: u64) -> u64 {
    pts_us.saturating_mul(9) / 100 + PTS_OFFSET
}

fn duration_ticks(duration: Duration) -> u64 {
    (duration.as_micros() as u64).saturating_mul(9) / 100
}

/// Address of this host on the route towards `receiver` (no packet is sent).
pub fn local_address_towards(receiver: IpAddr) -> Result<IpAddr, CastError> {
    let unspecified: SocketAddr = match receiver {
        IpAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
        IpAddr::V6(_) => (std::net::Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let socket = UdpSocket::bind(unspecified).map_err(|_| unreachable())?;
    socket.connect((receiver, 9)).map_err(|_| unreachable())?;
    let local = socket.local_addr().map_err(|_| unreachable())?.ip();
    if local.is_unspecified() {
        return Err(unreachable());
    }
    Ok(local)
}

pub(crate) fn is_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(v4) => is_lan(IpAddr::V4(v4)),
            None => ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_loopback(),
        },
    }
}

fn random_token() -> Result<String, CastError> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| internal())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn invalid(message: &'static str) -> CastError {
    CastError {
        code: ErrorCode::InvalidSource,
        message,
    }
}

fn internal() -> CastError {
    CastError {
        code: ErrorCode::Internal,
        message: "Errore interno del flusso.",
    }
}

fn unreachable() -> CastError {
    CastError {
        code: ErrorCode::NetworkUnreachable,
        message: "Nessuna interfaccia di rete verso il ricevitore.",
    }
}

/// One H.264 access unit read from an Annex B file written with access unit delimiters.
pub struct AccessUnit<'a> {
    pub data: &'a [u8],
    pub keyframe: bool,
}

/// Split an Annex B elementary stream into access units at each delimiter (NAL type 9).
/// Encoders must write delimiters, e.g. x264 with `aud=1`.
pub fn access_units(annexb: &[u8]) -> Vec<AccessUnit<'_>> {
    let units = es::nal_units(annexb);
    let mut out: Vec<AccessUnit<'_>> = Vec::new();
    let mut start: Option<usize> = None;
    let mut keyframe = false;
    let offset = |unit: &[u8]| unit.as_ptr() as usize - annexb.as_ptr() as usize;
    for unit in &units {
        let kind = es::nal_types(unit).first().copied();
        if kind == Some(9) {
            if let Some(begin) = start {
                out.push(AccessUnit {
                    data: &annexb[begin..offset(unit)],
                    keyframe,
                });
            }
            start = Some(offset(unit));
            keyframe = false;
        } else if kind == Some(5) {
            keyframe = true;
        }
    }
    if let Some(begin) = start {
        out.push(AccessUnit {
            data: &annexb[begin..],
            keyframe,
        });
    }
    out
}

/// Split ADTS data into frames; returns None unless the data is whole ADTS frames.
pub fn adts_frames(data: &[u8]) -> Option<Vec<&[u8]>> {
    es::adts_frames(data)
}

/// Sample rate declared by an ADTS frame header.
pub fn adts_sample_rate(frame: &[u8]) -> Option<u32> {
    const RATES: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    RATES.get(usize::from((frame.get(2)? >> 2) & 0x0F)).copied()
}

#[cfg(test)]
mod tests;
