use cast_core::ErrorCode;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

const DESCRIPTOR: &str = include_str!("fixtures/renderer.xml");
const TRANSPORT_INFO: &str = include_str!("fixtures/transport-info.xml");

fn mock() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!(
        "http://{}/upnp/renderer.xml",
        listener.local_addr().unwrap()
    );
    (listener, url)
}

fn accept(listener: &TcpListener) -> TcpStream {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        match listener.accept() {
            Ok((stream, _)) => {
                // Accepted sockets can inherit the listener's nonblocking mode.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                return stream;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("fixture: {error}"),
        }
    }
    panic!("fixture: no HTTP request received");
}

fn request(stream: &mut TcpStream) -> (String, String) {
    let mut reader = BufReader::new(stream);
    let mut headers = String::new();
    let mut length = 0;
    loop {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse::<usize>().unwrap();
        }
        headers.push_str(&line);
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (headers, String::from_utf8(body).unwrap())
}

fn send(stream: &mut TcpStream, body: &str) {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

#[test]
fn reads_descriptor_and_gets_transport_info_over_http() {
    let (listener, url) = mock();
    let server = thread::spawn(move || {
        let mut stream = accept(&listener);
        let (headers, _) = request(&mut stream);
        assert!(headers.starts_with("GET /upnp/renderer.xml HTTP/1.1"));
        send(&mut stream, DESCRIPTOR);
        drop(stream);

        let mut stream = accept(&listener);
        let (headers, body) = request(&mut stream);
        assert!(headers.starts_with("POST /control/transport HTTP/1.1"));
        assert!(headers.to_ascii_lowercase().contains(
            "soapaction: \"urn:schemas-upnp-org:service:avtransport:1#gettransportinfo\""
        ));
        assert!(body.contains("<InstanceID>0</InstanceID>"));
        send(&mut stream, TRANSPORT_INFO);
    });
    let info = cast_dlna::probe(&url).unwrap();
    server.join().unwrap();
    assert_eq!(info.state, "STOPPED");
    assert_eq!(info.status, "OK");
    assert_eq!(info.speed, "1");
}

#[test]
fn rejects_descriptors_that_point_control_to_another_origin() {
    let (listener, url) = mock();
    let (_, alternate) = mock();
    let server = thread::spawn(move || {
        let mut stream = accept(&listener);
        request(&mut stream);
        send(
            &mut stream,
            &DESCRIPTOR.replace("../control/transport", &alternate),
        );
    });
    assert_eq!(
        cast_dlna::probe(&url).unwrap_err().code,
        ErrorCode::InvalidEndpoint
    );
    server.join().unwrap();
}

#[test]
fn rejects_redirect_without_sending_a_second_request() {
    let (listener, url) = mock();
    let redirect = url.clone();
    let server = thread::spawn(move || {
        let mut stream = accept(&listener);
        request(&mut stream);
        write!(
            stream,
            "HTTP/1.1 302 Found\r\nLocation: {redirect}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        ).unwrap();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    });
    assert_eq!(
        cast_dlna::probe(&url).unwrap_err().code,
        ErrorCode::ReceiverRejected
    );
    server.join().unwrap();
}

#[test]
fn rejects_public_ipv4_and_hostnames_before_connecting() {
    for url in [
        "http://203.0.113.1/description.xml",
        "http://receiver.local/description.xml",
        "http://user:secret@192.168.1.1/description.xml",
        "https://192.168.1.1/description.xml",
    ] {
        assert_eq!(
            cast_dlna::probe(url).unwrap_err().code,
            ErrorCode::InvalidEndpoint
        );
    }
}

const MEDIA: &str = "http://192.168.1.20/test.mp4?sample=1&quality=low";
const XML_MEDIA: &str = "http://192.168.1.20/test.mp4?sample=1&amp;quality=low";

fn response(action: &str, data: &str) -> String {
    format!(
        r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:{action}Response xmlns:u="urn:schemas-upnp-org:service:AVTransport:1">{data}</u:{action}Response></s:Body></s:Envelope>"#
    )
}

fn playback_fixture(
    steps: Vec<(&'static str, String)>,
    mime_type: Option<&'static str>,
) -> (String, thread::JoinHandle<()>) {
    let (listener, url) = mock();
    let fixture = thread::spawn(move || {
        let mut stream = accept(&listener);
        let (headers, _) = request(&mut stream);
        assert!(headers.starts_with("GET /upnp/renderer.xml HTTP/1.1"));
        send(&mut stream, DESCRIPTOR);
        drop(stream);

        for (action, reply) in steps {
            let mut stream = accept(&listener);
            let (headers, body) = request(&mut stream);
            assert!(headers.starts_with("POST /control/transport HTTP/1.1"));
            assert!(headers.contains(&format!("#{action}\"")));
            assert!(body.contains("<InstanceID>0</InstanceID>"));
            if action == "SetAVTransportURI" {
                assert!(body.contains(&format!("<CurrentURI>{XML_MEDIA}</CurrentURI>")));
                let soap = roxmltree::Document::parse(&body).unwrap();
                let metadata = soap
                    .descendants()
                    .find(|node| node.has_tag_name("CurrentURIMetaData"))
                    .unwrap();
                if let Some(mime_type) = mime_type {
                    let didl = roxmltree::Document::parse(metadata.text().unwrap()).unwrap();
                    let resource = didl
                        .descendants()
                        .find(|node| node.tag_name().name() == "res")
                        .unwrap();
                    let class = didl
                        .descendants()
                        .find(|node| node.tag_name().name() == "class")
                        .unwrap();
                    let protocol = format!("http-get:*:{mime_type}:*");
                    assert_eq!(resource.attribute("protocolInfo"), Some(protocol.as_str()));
                    assert_eq!(resource.text(), Some(MEDIA));
                    assert_eq!(class.text(), Some("object.item.videoItem"));
                } else {
                    assert!(metadata.text().is_none());
                }
            }
            if action == "Play" {
                assert!(body.contains("<Speed>1</Speed>"));
            }
            send(&mut stream, &reply);
        }

        thread::sleep(Duration::from_millis(100));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    });
    (url, fixture)
}

fn playback_start() -> Vec<(&'static str, String)> {
    vec![
        ("GetTransportInfo", TRANSPORT_INFO.to_owned()),
        ("SetAVTransportURI", response("SetAVTransportURI", "")),
        (
            "GetMediaInfo",
            response(
                "GetMediaInfo",
                &format!("<CurrentURI>{XML_MEDIA}</CurrentURI>"),
            ),
        ),
        ("Play", response("Play", "")),
    ]
}

#[test]
fn stops_loaded_source_once_even_if_called_twice() {
    let mut steps = playback_start();
    steps.extend([
        (
            "GetTransportInfo",
            TRANSPORT_INFO.replace("STOPPED", "PLAYING"),
        ),
        (
            "GetMediaInfo",
            response(
                "GetMediaInfo",
                &format!("<CurrentURI>{XML_MEDIA}</CurrentURI>"),
            ),
        ),
        ("Stop", response("Stop", "")),
    ]);
    let (url, fixture) = playback_fixture(steps, None);

    let mut playback = cast_dlna::play(&url, MEDIA).unwrap();
    assert_eq!(playback.stop().unwrap(), cast_dlna::StopOutcome::Stopped);
    assert_eq!(playback.stop().unwrap(), cast_dlna::StopOutcome::Stopped);
    fixture.join().unwrap();
}

#[test]
fn leaves_a_different_active_source_playing() {
    let mut steps = playback_start();
    steps.extend([
        (
            "GetTransportInfo",
            TRANSPORT_INFO.replace("STOPPED", "PLAYING"),
        ),
        (
            "GetMediaInfo",
            response(
                "GetMediaInfo",
                "<CurrentURI>http://192.168.1.20/other.mp4</CurrentURI>",
            ),
        ),
    ]);
    let (url, fixture) = playback_fixture(steps, None);

    let mut playback = cast_dlna::play(&url, MEDIA).unwrap();
    assert_eq!(
        playback.stop().unwrap(),
        cast_dlna::StopOutcome::SourceChanged
    );
    fixture.join().unwrap();
}

#[test]
fn does_not_load_media_when_receiver_is_busy() {
    let (url, fixture) = playback_fixture(
        vec![(
            "GetTransportInfo",
            TRANSPORT_INFO.replace("STOPPED", "PAUSED_PLAYBACK"),
        )],
        None,
    );
    assert!(
        matches!(cast_dlna::play(&url, MEDIA), Err(error) if error.code == ErrorCode::SessionConflict)
    );
    fixture.join().unwrap();
}

#[test]
fn does_not_send_play_if_loaded_source_was_replaced() {
    let mut steps = playback_start();
    steps.truncate(2);
    steps.push((
        "GetMediaInfo",
        response(
            "GetMediaInfo",
            "<CurrentURI>http://192.168.1.20/other.mp4</CurrentURI>",
        ),
    ));
    let (url, fixture) = playback_fixture(steps, None);

    assert!(
        matches!(cast_dlna::play(&url, MEDIA), Err(error) if error.code == ErrorCode::SessionConflict)
    );
    fixture.join().unwrap();
}

#[test]
fn requires_a_http_media_source_before_connecting() {
    assert!(matches!(
        cast_dlna::play("not a descriptor url", "file:///test.mp4"),
        Err(error) if error.code == ErrorCode::InvalidSource
    ));
}

#[test]
fn passes_valid_didl_lite_as_escaped_soap_text() {
    let (url, fixture) = playback_fixture(playback_start(), Some("video/mp4"));
    assert!(cast_dlna::play_with_mime(&url, MEDIA, "video/mp4").is_ok());
    fixture.join().unwrap();
}

#[test]
fn rejects_malformed_mime_before_connecting() {
    for mime in [
        "application/xml",
        "video/",
        "video/mp4; charset=utf-8",
        "video/mp4\"",
    ] {
        assert!(matches!(
            cast_dlna::play_with_mime("not a descriptor url", MEDIA, mime),
            Err(error) if error.code == ErrorCode::InvalidSource
        ));
    }
}
