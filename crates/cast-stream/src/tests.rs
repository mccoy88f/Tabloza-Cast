use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;

fn keyframe() -> Vec<u8> {
    let mut au = vec![0, 0, 0, 1, 0x67, 0x64, 0x00, 0x28];
    au.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xEE, 0x3C, 0x80]);
    au.extend_from_slice(&[0, 0, 0, 1, 0x65]);
    au.extend(std::iter::repeat_n(0x11, 3000));
    au
}

fn delta() -> Vec<u8> {
    let mut au = vec![0, 0, 0, 1, 0x41];
    au.extend(std::iter::repeat_n(0x22, 400));
    au
}

fn adts() -> Vec<u8> {
    let len = 40usize;
    let mut f = vec![
        0xFF,
        0xF1,
        0x50,
        0x80 | ((len >> 11) as u8 & 0x03),
        (len >> 3) as u8,
        ((len as u8 & 0x07) << 5) | 0x1F,
        0xFC,
    ];
    f.resize(len, 0);
    f
}

/// 30 fps, keyframe every second, AAC every 21.333 ms, for `seconds`.
fn feed(stream: &Stream, seconds: u64) {
    let frames = seconds * 30;
    for n in 0..frames {
        let pts = n * 1_000_000 / 30;
        let key = n % 30 == 0;
        let au = if key { keyframe() } else { delta() };
        stream.push_video(&au, pts, key).unwrap();
    }
    let mut pts = 0u64;
    while pts < seconds * 1_000_000 {
        stream.push_audio(&adts(), pts + 1).unwrap();
        pts += 21_333;
    }
}

fn one_second() -> StreamConfig {
    StreamConfig {
        segment_target: Duration::from_secs(1),
        window: 6,
        start_behind: 3,
    }
}

fn get(port: u16, path: &str) -> (String, Vec<u8>) {
    let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(socket, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut data = Vec::new();
    socket.read_to_end(&mut data).unwrap();
    let split = data.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (
        String::from_utf8_lossy(&data[..split]).into_owned(),
        data[split + 4..].to_vec(),
    )
}

#[test]
fn cuts_segments_on_keyframes_and_serves_a_live_playlist() {
    let stream = Stream::start(one_second()).unwrap();
    feed(&stream, 4);
    stream.wait_ready(3, Duration::from_secs(1)).unwrap();

    let url = stream.url_for("127.0.0.1".parse().unwrap()).unwrap();
    let path = url
        .split_once(&format!(":{}", stream.port()))
        .unwrap()
        .1
        .to_owned();
    let (head, body) = get(stream.port(), &path);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("Access-Control-Allow-Origin: *"));
    let playlist = String::from_utf8(body).unwrap();
    assert!(playlist.contains("#EXT-X-MEDIA-SEQUENCE:0"), "{playlist}");
    assert!(
        playlist.contains("#EXT-X-START:TIME-OFFSET=-3.0"),
        "{playlist}"
    );
    assert!(playlist.contains("#EXTINF:1.000,"), "{playlist}");
    assert!(!playlist.contains("#EXT-X-ENDLIST"));

    let segment = path.replace("live.m3u8", "seg0.ts");
    let (head, body) = get(stream.port(), &segment);
    assert!(head.contains("Content-Type: video/mp2t"));
    assert_eq!(body.len() % 188, 0);
    assert!(body.chunks(188).all(|p| p[0] == 0x47));
    // PAT, PMT, then a video packet with random access and PCR.
    assert_eq!(body[188 * 2 + 1] & 0x1F, (VIDEO_PID >> 8) as u8);
    assert_eq!(body[188 * 2 + 5] & 0x50, 0x50);
    assert_eq!(stream.stats().segments, 3);
}

#[test]
fn rejects_unknown_tokens_and_waits_for_a_keyframe() {
    let stream = Stream::start(StreamConfig::default()).unwrap();
    stream.push_video(&delta(), 0, false).unwrap();
    assert_eq!(stream.stats().video_frames, 0);
    let (head, _) = get(stream.port(), "/not-the-token/live.m3u8");
    assert!(head.starts_with("HTTP/1.1 404"));
    stream.push_video(&keyframe(), 100, true).unwrap();
    assert_eq!(stream.stats().video_frames, 1);
    assert!(
        stream.push_video(&delta(), 100, false).is_err(),
        "pts must grow"
    );
}

#[test]
fn keeps_only_the_window_and_drops_old_segments() {
    let stream = Stream::start(StreamConfig {
        window: 3,
        start_behind: 1,
        ..one_second()
    })
    .unwrap();
    feed(&stream, 8);
    let playlist = stream.shared.playlist(None).unwrap();
    assert_eq!(playlist.matches("#EXTINF").count(), 3);
    assert!(stream.shared.segment(0).is_none());
    assert!(stream.shared.segment(6).is_some());
}

#[test]
fn recognises_lan_addresses() {
    assert!(is_lan("192.168.1.2".parse().unwrap()));
    assert!(is_lan("::ffff:10.0.0.2".parse().unwrap()));
    assert!(!is_lan("8.8.8.8".parse().unwrap()));
    assert!(!is_lan("::ffff:8.8.8.8".parse().unwrap()));
}

struct Recorder(std::sync::Arc<std::sync::Mutex<Vec<(char, u64, bool)>>>);

impl FrameSink for Recorder {
    fn video(&mut self, au: &[u8], pts_us: u64, keyframe: bool) -> bool {
        // Keyframes reach sinks with SPS and PPS and an access unit delimiter.
        if keyframe {
            assert_eq!(es::nal_types(au)[..2], [9, 7]);
        }
        self.0.lock().unwrap().push(('v', pts_us, keyframe));
        true
    }

    fn audio(&mut self, _frame: &[u8], pts_us: u64) -> bool {
        self.0.lock().unwrap().push(('a', pts_us, false));
        self.0.lock().unwrap().len() < 40
    }
}

#[test]
fn feeds_sinks_and_asks_for_a_keyframe_when_one_joins() {
    let stream = Stream::start(one_second()).unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    assert!(!stream.take_keyframe_request());
    let id = stream.sinks().add(Box::new(Recorder(seen.clone())));
    assert!(stream.take_keyframe_request());
    assert!(!stream.take_keyframe_request(), "reported once");
    feed(&stream, 2);
    let events = seen.lock().unwrap().clone();
    assert!(events.iter().any(|e| e.0 == 'v' && e.2));
    assert!(events.iter().any(|e| e.0 == 'a'));
    assert_eq!(
        stream.audio_format(),
        Some((44_100, 2)),
        "from the test ADTS header"
    );
    // The sink asked to leave after 40 events; removing it again is harmless.
    let count = events.len();
    feed_more(&stream);
    assert_eq!(seen.lock().unwrap().len(), count);
    stream.sinks().remove(id);
}

fn feed_more(stream: &Stream) {
    let au = keyframe();
    stream.push_video(&au, 10_000_000, true).unwrap();
}

#[test]
fn a_receiver_url_can_start_closer_to_the_live_edge() {
    let stream = Stream::start(one_second()).unwrap();
    feed(&stream, 5);
    assert!(
        stream
            .shared
            .playlist(None)
            .unwrap()
            .contains("TIME-OFFSET=-3.0")
    );
    assert!(
        stream
            .shared
            .playlist(Some(1))
            .unwrap()
            .contains("TIME-OFFSET=-1.0")
    );
    assert!(
        stream
            .shared
            .playlist(Some(99))
            .unwrap()
            .contains("TIME-OFFSET=-3.0"),
        "out of window"
    );
    let url = stream
        .url_for_behind("127.0.0.1".parse().unwrap(), 1)
        .unwrap();
    assert!(url.ends_with("/live.m3u8?behind=1"));
}
