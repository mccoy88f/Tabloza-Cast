use super::*;
use cast_core::{MediaSource, PlaybackState, StopOutcome};
use rustls::pki_types::PrivatePkcs8KeyDer;
use rustls::{ServerConfig, ServerConnection};
use std::net::TcpListener;
use std::thread;

const TEST_MEDIA: &str = "http://192.168.1.9/test.mp4";
const APP: &str = "test-transport";

struct Receiver {
    stream: StreamOwned<ServerConnection, TcpStream>,
    sender: String,
}

impl Receiver {
    fn accept(listener: &TcpListener, config: &Arc<ServerConfig>) -> Self {
        let deadline = Instant::now() + TIMEOUT;
        let socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("test receiver: {error}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        socket.set_write_timeout(Some(TIMEOUT)).unwrap();
        let mut receiver = Self {
            stream: StreamOwned::new(ServerConnection::new(config.clone()).unwrap(), socket),
            sender: String::new(),
        };
        receiver.expect(CONNECTION, PLATFORM, "CONNECT");
        receiver
    }

    fn expect(&mut self, namespace: &str, destination: &str, kind: &str) -> Value {
        let mut size = [0; 4];
        self.stream.read_exact(&mut size).unwrap();
        let mut bytes = vec![0; u32::from_be_bytes(size) as usize];
        self.stream.read_exact(&mut bytes).unwrap();
        let frame = Frame::decode(bytes.as_slice()).unwrap();
        assert_eq!(frame.namespace, namespace);
        assert_eq!(frame.destination, destination);
        if self.sender.is_empty() {
            self.sender = frame.source;
        } else {
            assert_eq!(self.sender, frame.source);
        }
        let payload = serde_json::from_str::<Value>(&frame.payload.unwrap()).unwrap();
        assert_eq!(payload["type"], kind);
        payload
    }

    fn send(&mut self, namespace: &str, source: &str, body: Value) {
        let frame = Frame {
            version: 0,
            source: source.into(),
            destination: self.sender.clone(),
            namespace: namespace.into(),
            payload_type: 0,
            payload: Some(body.to_string()),
        }
        .encode_to_vec();
        self.stream
            .write_all(&(frame.len() as u32).to_be_bytes())
            .unwrap();
        self.stream.write_all(&frame).unwrap();
    }

    fn app_status(&mut self, request: &Value) {
        self.send(
            RECEIVER,
            PLATFORM,
            json!({
                "requestId": request["requestId"],
                "type": "RECEIVER_STATUS",
                "status": {"applications": [{
                    "appId": "CC1AD845",
                    "transportId": APP,
                    "sessionId": "test-app-session"
                }]}
            }),
        );
    }

    fn media_status(&mut self, request: &Value, state: &str) {
        self.send(MEDIA, APP, json!({
            "requestId": request["requestId"], "type": "MEDIA_STATUS",
            "status": [{"mediaSessionId": 14, "playerState": state, "media": {"contentId": TEST_MEDIA}}]
        }));
    }

    fn empty_media_status(&mut self, request: &Value) {
        self.send(
            MEDIA,
            APP,
            json!({
                "requestId": request["requestId"], "type": "MEDIA_STATUS", "status": []
            }),
        );
    }
}

#[test]
fn plays_queries_and_stops_a_correlated_session_over_tls() {
    let receiver = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let cert = receiver.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(receiver.signing_key.serialize_der()).into();
    let config = Arc::new(
        ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();

    let receiver = thread::spawn(move || {
        let mut receiver = Receiver::accept(&listener, &config);
        let request = receiver.expect(RECEIVER, PLATFORM, "GET_STATUS");
        receiver.send(HEARTBEAT, PLATFORM, json!({"type": "PING"}));
        receiver.expect(HEARTBEAT, PLATFORM, "PONG");
        receiver.send(
            RECEIVER,
            PLATFORM,
            json!({
                "requestId": 999, "type": "LAUNCH_ERROR", "reason": "unrelated request"
            }),
        );
        receiver.send(
            RECEIVER,
            PLATFORM,
            json!({
                "requestId": request["requestId"], "type": "RECEIVER_STATUS", "status": {}
            }),
        );
        let launch = receiver.expect(RECEIVER, PLATFORM, "LAUNCH");
        assert_eq!(launch["appId"], "CC1AD845");
        receiver.app_status(&launch);
        receiver.expect(CONNECTION, APP, "CONNECT");
        let status = receiver.expect(MEDIA, APP, "GET_STATUS");
        receiver.empty_media_status(&status);
        let load = receiver.expect(MEDIA, APP, "LOAD");
        assert_eq!(load["media"]["contentId"], TEST_MEDIA);
        assert_eq!(load["media"]["contentType"], "video/mp4");
        receiver.media_status(&load, "BUFFERING");

        let mut receiver = Receiver::accept(&listener, &config);
        let request = receiver.expect(RECEIVER, PLATFORM, "GET_STATUS");
        receiver.app_status(&request);
        receiver.expect(CONNECTION, APP, "CONNECT");
        let request = receiver.expect(MEDIA, APP, "GET_STATUS");
        receiver.media_status(&request, "PLAYING");

        let mut receiver = Receiver::accept(&listener, &config);
        let request = receiver.expect(RECEIVER, PLATFORM, "GET_STATUS");
        receiver.app_status(&request);
        receiver.expect(CONNECTION, APP, "CONNECT");
        let request = receiver.expect(MEDIA, APP, "GET_STATUS");
        receiver.media_status(&request, "PLAYING");
        let stop = receiver.expect(MEDIA, APP, "STOP");
        assert_eq!(stop["mediaSessionId"], 14);
        receiver.empty_media_status(&stop);
    });

    let mut playback =
        crate::play(address, &MediaSource::new(TEST_MEDIA, "video/mp4").unwrap()).unwrap();
    assert_eq!(playback.status().unwrap(), PlaybackState::Playing);
    assert_eq!(playback.stop().unwrap(), StopOutcome::Stopped);
    assert_eq!(playback.stop().unwrap(), StopOutcome::Stopped);
    receiver.join().unwrap();
}
