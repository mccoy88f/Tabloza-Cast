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
