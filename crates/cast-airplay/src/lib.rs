//! AirPlay video from a URL (`POST /play`), the HTTP API of AirPlay receivers that accept
//! media without pairing: older Apple TVs and many receiver apps (e.g. on Android TV).
//! Receivers that require pairing (AirPlay 2, current Apple TVs) answer 403/470 and are
//! reported as `ReceiverRejected`. Screen mirroring needs Apple FairPlay and is not provided.
//!
//! One HTTP/1.1 connection is kept open for the whole playback, as Apple senders do: some
//! receivers stop the video when the sender's connection closes.

use cast_core::{CastError, ErrorCode, PlaybackState, StopOutcome, parse_media_url};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_BODY: usize = 64 * 1024;
const USER_AGENT: &str = "MediaControl/1.0";

/// Check that the receiver answers the AirPlay video API.
pub fn probe(address: SocketAddr) -> Result<(), CastError> {
    let mut connection = Connection::open(address)?;
    let response = connection.request("GET", "/playback-info", &new_session_id()?, None)?;
    if response.status == 200 {
        Ok(())
    } else {
        Err(status_error(response.status))
    }
}

/// Play a media URL (file or HLS playlist) on the receiver. The receiver fetches it directly.
pub fn play(
    address: SocketAddr,
    media_url: &str,
    start_position: f64,
) -> Result<Playback, CastError> {
    let url = parse_media_url(media_url)?;
    let session = new_session_id()?;
    let mut connection = Connection::open(address)?;
    let body = format!(
        "Content-Location: {}\nStart-Position: {start_position}\n",
        url.as_str()
    );
    let response = connection.request(
        "POST",
        "/play",
        &session,
        Some(("text/parameters", body.as_bytes())),
    )?;
    if response.status != 200 {
        return Err(status_error(response.status));
    }
    Ok(Playback {
        address,
        session,
        connection: Mutex::new(Some(connection)),
        stopped: None,
    })
}

pub struct Playback {
    address: SocketAddr,
    session: String,
    connection: Mutex<Option<Connection>>,
    stopped: Option<StopOutcome>,
}

impl Playback {
    pub fn status(&self) -> Result<PlaybackState, CastError> {
        if let Some(outcome) = self.stopped {
            return Ok(match outcome {
                StopOutcome::SourceChanged => PlaybackState::SourceChanged,
                _ => PlaybackState::Idle,
            });
        }
        let response = self.request("GET", "/playback-info", None)?;
        if response.status != 200 {
            return Err(status_error(response.status));
        }
        Ok(state_from_info(&response.body))
    }

    /// Stop the playback started by this handle. Successful stops are idempotent.
    pub fn stop(&mut self) -> Result<StopOutcome, CastError> {
        if let Some(outcome) = self.stopped {
            return Ok(outcome);
        }
        let outcome = match self.request("POST", "/stop", None) {
            Ok(response) if response.status == 200 => StopOutcome::Stopped,
            Ok(response) => return Err(status_error(response.status)),
            // The receiver closed the session itself (stopped from the TV, other sender).
            Err(error) if error.code == ErrorCode::NetworkUnreachable => StopOutcome::AlreadyIdle,
            Err(error) => return Err(error),
        };
        if let Ok(mut connection) = self.connection.lock() {
            connection.take();
        }
        self.stopped = Some(outcome);
        Ok(outcome)
    }

    /// Requests go on the playback's own connection; it is reopened once if the receiver closed it.
    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Result<Response, CastError> {
        let mut guard = self.connection.lock().map_err(|_| internal())?;
        if let Some(connection) = guard.as_mut()
            && let Ok(response) = connection.request(method, path, &self.session, body)
        {
            return Ok(response);
        }
        let mut connection = Connection::open(self.address)?;
        let response = connection.request(method, path, &self.session, body)?;
        *guard = Some(connection);
        Ok(response)
    }
}

struct Connection {
    socket: TcpStream,
}

struct Response {
    status: u16,
    body: String,
}

impl Connection {
    fn open(address: SocketAddr) -> Result<Self, CastError> {
        if address.port() == 0 || !local_ip(address.ip()) {
            return Err(CastError {
                code: ErrorCode::InvalidEndpoint,
                message: "Specificare un ricevitore AirPlay sulla rete locale.",
            });
        }
        let socket = TcpStream::connect_timeout(&address, TIMEOUT).map_err(|_| unreachable())?;
        socket
            .set_read_timeout(Some(TIMEOUT))
            .map_err(|_| unreachable())?;
        socket
            .set_write_timeout(Some(TIMEOUT))
            .map_err(|_| unreachable())?;
        Ok(Self { socket })
    }

    fn request(
        &mut self,
        method: &str,
        path: &str,
        session: &str,
        body: Option<(&str, &[u8])>,
    ) -> Result<Response, CastError> {
        let (content_type, content) = body.unwrap_or(("", b""));
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nUser-Agent: {USER_AGENT}\r\nX-Apple-Client-Name: {}\r\nX-Apple-Device-ID: {}\r\nX-Apple-Session-ID: {session}\r\nContent-Length: {}\r\n",
            cast_core::SENDER_NAME,
            device_id(),
            content.len()
        );
        if !content_type.is_empty() {
            head.push_str(&format!("Content-Type: {content_type}\r\n"));
        }
        head.push_str("\r\n");
        self.socket
            .write_all(head.as_bytes())
            .map_err(|_| unreachable())?;
        self.socket.write_all(content).map_err(|_| unreachable())?;
        self.read_response()
    }

    fn read_response(&mut self) -> Result<Response, CastError> {
        let mut buffer = Vec::with_capacity(1024);
        let mut byte = [0u8; 1];
        // Headers byte by byte: some receivers send no Content-Length and keep the connection.
        while !buffer.ends_with(b"\r\n\r\n") {
            match self.socket.read(&mut byte) {
                Ok(0) | Err(_) => return Err(unreachable()),
                Ok(_) => buffer.push(byte[0]),
            }
            if buffer.len() > 16 * 1024 {
                return Err(rejected());
            }
        }
        let head = String::from_utf8_lossy(&buffer);
        let status = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or_else(rejected)?;
        let length = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
            .and_then(|(_, value)| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if length > MAX_BODY {
            return Err(rejected());
        }
        let mut body = vec![0u8; length];
        self.socket
            .read_exact(&mut body)
            .map_err(|_| unreachable())?;
        Ok(Response {
            status,
            body: String::from_utf8_lossy(&body).into_owned(),
        })
    }
}

/// Playback state from the `/playback-info` property list.
fn state_from_info(plist: &str) -> PlaybackState {
    if !plist.contains("<key>") {
        return PlaybackState::Idle; // nothing loaded
    }
    let ready = plist_value(plist, "readyToPlay").is_some_and(|v| v == "1" || v == "true");
    let rate = plist_value(plist, "rate")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    match (ready, rate > 0.0) {
        (_, true) => PlaybackState::Playing,
        (true, false) => PlaybackState::Paused,
        (false, false) => PlaybackState::Loading,
    }
}

/// Value after `<key>name</key>`: the text of `<real>`/`<integer>`/`<string>`, or "true"/"false".
fn plist_value<'a>(plist: &'a str, name: &str) -> Option<&'a str> {
    let after = plist
        .split(&format!("<key>{name}</key>"))
        .nth(1)?
        .trim_start();
    if after.starts_with("<true/>") {
        return Some("true");
    }
    if after.starts_with("<false/>") {
        return Some("false");
    }
    let open = after.strip_prefix('<')?;
    let tag_end = open.find('>')?;
    let value = &open[tag_end + 1..];
    value.split('<').next().map(str::trim)
}

/// Sender identifier for the life of the process (receivers use it to recognise the sender).
fn device_id() -> &'static str {
    use std::sync::OnceLock;
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        use ring::rand::{SecureRandom, SystemRandom};
        let mut b = [0u8; 6];
        let _ = SystemRandom::new().fill(&mut b);
        b[0] = (b[0] | 0x02) & 0xFE; // locally administered, unicast
        let parts: Vec<String> = b.iter().map(|x| format!("{x:02X}")).collect();
        parts.join(":")
    })
}

fn new_session_id() -> Result<String, CastError> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut b = [0u8; 16];
    SystemRandom::new().fill(&mut b).map_err(|_| internal())?;
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02X}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

fn status_error(status: u16) -> CastError {
    match status {
        401 | 403 | 470 => CastError {
            code: ErrorCode::ReceiverRejected,
            message: "Il ricevitore AirPlay richiede l'abbinamento o una password: video da URL non disponibile.",
        },
        _ => rejected(),
    }
}

fn local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_loopback(),
    }
}

fn rejected() -> CastError {
    CastError {
        code: ErrorCode::ReceiverRejected,
        message: "Il ricevitore AirPlay ha rifiutato il comando.",
    }
}

fn unreachable() -> CastError {
    CastError {
        code: ErrorCode::NetworkUnreachable,
        message: "Impossibile comunicare con il ricevitore AirPlay.",
    }
}

fn internal() -> CastError {
    CastError {
        code: ErrorCode::Internal,
        message: "Errore interno del provider AirPlay.",
    }
}

#[cfg(test)]
mod tests;
