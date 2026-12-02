//! Minimal HTTP/1.1 server for the playlist and segments. One thread per connection.

use crate::{Shared, is_lan};
use cast_core::{CastError, ErrorCode};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const MAX_REQUEST: usize = 8 * 1024;

pub(crate) fn spawn(
    shared: Arc<Shared>,
    token: String,
) -> Result<(u16, JoinHandle<()>), CastError> {
    // IPv4 on every interface: receivers are discovered over IPv4. A dual-stack IPv6 socket
    // would not accept IPv4 clients on Windows, where IPV6_V6ONLY is on by default.
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|_| failed())?;
    listener.set_nonblocking(true).map_err(|_| failed())?;
    let port = listener.local_addr().map_err(|_| failed())?.port();
    let handle = thread::Builder::new()
        .name("unycast-stream-http".into())
        .spawn(move || accept_loop(listener, shared, token))
        .map_err(|_| failed())?;
    Ok((port, handle))
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>, token: String) {
    while !shared.stopped.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((socket, peer)) => {
                let shared = shared.clone();
                let token = token.clone();
                let _ = thread::Builder::new()
                    .name("unycast-stream-client".into())
                    .spawn(move || serve(socket, peer, &shared, &token));
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20))
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn serve(mut socket: TcpStream, peer: SocketAddr, shared: &Shared, token: &str) {
    let _ = socket.set_nonblocking(false);
    let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = socket.set_write_timeout(Some(Duration::from_secs(10)));
    if !is_lan(peer.ip()) {
        let _ = respond(&mut socket, 403, "text/plain", b"forbidden", false);
        return;
    }
    let Some((method, path)) = read_request(&mut socket) else {
        return;
    };
    if std::env::var_os("UNYCAST_DEBUG").is_some() {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() % 100_000)
            .unwrap_or(0);
        let short = path.rsplit('/').next().unwrap_or_default();
        eprintln!("[http] {millis:>6} {} {method} {short}", peer.ip());
    }
    shared.requests.fetch_add(1, Ordering::Relaxed);
    let head = method == "HEAD";
    if method == "OPTIONS" {
        let _ = respond(&mut socket, 204, "text/plain", b"", true);
        return;
    }
    if method != "GET" && !head {
        let _ = respond(&mut socket, 405, "text/plain", b"method", false);
        return;
    }
    let (path, query) = path.split_once('?').unwrap_or((path.as_str(), ""));
    let behind = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("behind="))
        .and_then(|v| v.parse::<u32>().ok());
    let Some(rest) = path
        .strip_prefix('/')
        .and_then(|p| p.strip_prefix(token))
        .and_then(|p| p.strip_prefix('/'))
    else {
        let _ = respond(&mut socket, 404, "text/plain", b"not found", head);
        return;
    };
    if rest == "live.m3u8" {
        match shared.playlist(behind) {
            Some(playlist) => {
                let _ = respond(
                    &mut socket,
                    200,
                    "application/vnd.apple.mpegurl",
                    playlist.as_bytes(),
                    head,
                );
            }
            None => {
                let _ = respond(&mut socket, 404, "text/plain", b"not ready", head);
            }
        }
        return;
    }
    let segment = rest
        .strip_prefix("seg")
        .and_then(|r| r.strip_suffix(".ts"))
        .and_then(|n| n.parse::<u64>().ok())
        .and_then(|n| shared.segment(n));
    match segment {
        Some(data) => {
            let _ = respond(&mut socket, 200, "video/mp2t", &data, head);
        }
        None => {
            let _ = respond(&mut socket, 404, "text/plain", b"gone", head);
        }
    }
}

fn read_request(socket: &mut TcpStream) -> Option<(String, String)> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while !buffer.windows(4).any(|w| w == b"\r\n\r\n") {
        let read = socket.read(&mut chunk).ok()?;
        if read == 0 || buffer.len() + read > MAX_REQUEST {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let text = std::str::from_utf8(&buffer).ok()?;
    let mut parts = text.lines().next()?.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    Some((method, path))
}

fn respond(
    socket: &mut TcpStream,
    status: u16,
    mime: &str,
    body: &[u8],
    head: bool,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        403 => "Forbidden",
        405 => "Method Not Allowed",
        _ => "Not Found",
    };
    // Cast receivers fetch HLS from a web page: CORS headers are required.
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: *\r\nAccess-Control-Allow-Methods: GET, HEAD, OPTIONS\r\nConnection: close\r\n\r\n",
        body.len()
    );
    socket.write_all(header.as_bytes())?;
    if !head {
        socket.write_all(body)?;
    }
    socket.flush()
}

fn failed() -> CastError {
    CastError {
        code: ErrorCode::NetworkUnreachable,
        message: "Impossibile avviare il server del flusso.",
    }
}
