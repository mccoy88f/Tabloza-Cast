//! AVTransport commands for a user-selected DLNA MediaRenderer.

pub use cast_core::StopOutcome;
use cast_core::{CastError, ErrorCode, PlaybackState, parse_media_url, valid_media_mime};
use roxmltree::{Document, Node, ParsingOptions};
use serde::Serialize;
use std::time::Duration;
use ureq::{Agent, Body, http::Response};
use url::{Host, Url};

const DEVICE_NS: &str = "urn:schemas-upnp-org:device-1-0";
const SOAP_NS: &str = "http://schemas.xmlsoap.org/soap/envelope/";
const RENDERER_PREFIX: &str = "urn:schemas-upnp-org:device:MediaRenderer:";
const SERVICE_PREFIX: &str = "urn:schemas-upnp-org:service:AVTransport:";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_XML_BYTES: u64 = 256 * 1024;

#[derive(Debug, Serialize)]
pub struct TransportInfo {
    pub state: String,
    pub status: String,
    pub speed: String,
}

/// Read the selected receiver's descriptor and query AVTransport instance zero.
pub fn probe(description_url: &str) -> Result<TransportInfo, CastError> {
    Transport::connect(description_url)?.info()
}

/// Load and play a media URL on an idle renderer. The caller must explicitly stop it.
pub fn play(description_url: &str, media_url: &str) -> Result<Playback, CastError> {
    start_playback(description_url, media_url, None)
}

/// Load and play a media URL with DIDL-Lite metadata generated from its MIME type.
pub fn play_with_mime(
    description_url: &str,
    media_url: &str,
    mime_type: &str,
) -> Result<Playback, CastError> {
    start_playback(description_url, media_url, Some(mime_type))
}

fn start_playback(
    description_url: &str,
    media_url: &str,
    mime_type: Option<&str>,
) -> Result<Playback, CastError> {
    let source = parse_media_url(media_url)?;
    let uri = escape_xml(source.as_str());
    let metadata = mime_type
        .map(|mime| media_metadata(&uri, mime))
        .transpose()?;
    let transport = Transport::connect(description_url)?;
    if !transport.info()?.idle() {
        return Err(session_conflict());
    }
    let metadata = metadata.as_deref().unwrap_or("");
    transport.command(
        "SetAVTransportURI",
        &format!(
            "<CurrentURI>{uri}</CurrentURI><CurrentURIMetaData>{metadata}</CurrentURIMetaData>"
        ),
    )?;
    if !transport.has_source(&source)? {
        return Err(session_conflict());
    }

    let mut playback = Playback {
        transport,
        source,
        stopped: None,
    };
    if let Err(error) = playback.transport.command("Play", "<Speed>1</Speed>") {
        // A timed-out Play may have applied. Only attempt Stop if this URI is still active.
        let _ = playback.stop();
        return Err(error);
    }
    Ok(playback)
}

pub struct Playback {
    transport: Transport,
    source: Url,
    stopped: Option<StopOutcome>,
}

impl Playback {
    /// Query the playback started by this handle.
    pub fn status(&self) -> Result<PlaybackState, CastError> {
        if let Some(outcome) = self.stopped {
            return Ok(match outcome {
                StopOutcome::SourceChanged => PlaybackState::SourceChanged,
                _ => PlaybackState::Idle,
            });
        }
        let info = self.transport.info()?;
        if info.status == "ERROR_OCCURRED" {
            return Ok(PlaybackState::Failed);
        }
        if info.idle() {
            return Ok(PlaybackState::Idle);
        }
        if !self.transport.has_source(&self.source)? {
            return Ok(PlaybackState::SourceChanged);
        }
        Ok(match info.state.as_str() {
            "PLAYING" => PlaybackState::Playing,
            "PAUSED_PLAYBACK" => PlaybackState::Paused,
            "TRANSITIONING" => PlaybackState::Loading,
            _ => PlaybackState::Unknown,
        })
    }

    /// Stop once, provided the renderer still reports the same active media URL.
    pub fn stop(&mut self) -> Result<StopOutcome, CastError> {
        if let Some(outcome) = self.stopped {
            return Ok(outcome);
        }
        let outcome = if self.transport.info()?.idle() {
            StopOutcome::AlreadyIdle
        } else if !self.transport.has_source(&self.source)? {
            StopOutcome::SourceChanged
        } else {
            self.transport.command("Stop", "")?;
            StopOutcome::Stopped
        };
        self.stopped = Some(outcome);
        Ok(outcome)
    }
}

impl TransportInfo {
    fn idle(&self) -> bool {
        matches!(self.state.as_str(), "STOPPED" | "NO_MEDIA_PRESENT")
    }
}

struct Transport {
    http: Agent,
    control: Url,
    service: String,
}

impl Transport {
    fn connect(description_url: &str) -> Result<Self, CastError> {
        let descriptor = Url::parse(description_url).map_err(|_| invalid_endpoint())?;
        validate_lan_url(&descriptor)?;
        let http: Agent = Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .max_response_header_size(16 * 1024)
            .build()
            .into();
        let description = read_xml(http.get(descriptor.as_str()).call().map_err(http_error)?)?;
        let (control, service) = find_transport(&description, &descriptor)?;
        Ok(Self {
            http,
            control,
            service,
        })
    }

    fn info(&self) -> Result<TransportInfo, CastError> {
        let response = self.request("GetTransportInfo", "")?;
        parse_transport_info(&response, &self.service)
    }

    fn has_source(&self, source: &Url) -> Result<bool, CastError> {
        let response = self.request("GetMediaInfo", "")?;
        let doc = xml(&response)?;
        let info = action_response(&doc, &self.service, "GetMediaInfo")?;
        let current_uri = field_text(info, &self.service, "CurrentURI").unwrap_or("");
        Ok(Url::parse(current_uri).is_ok_and(|reported| reported == *source))
    }

    fn command(&self, action: &str, args: &str) -> Result<(), CastError> {
        let response = self.request(action, args)?;
        let doc = xml(&response)?;
        action_response(&doc, &self.service, action)?;
        Ok(())
    }

    fn request(&self, action: &str, args: &str) -> Result<String, CastError> {
        let service = &self.service;
        let soap_action = format!("\"{service}#{action}\"");
        let payload = format!(
            r#"<?xml version="1.0"?><s:Envelope xmlns:s="{SOAP_NS}" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body><u:{action} xmlns:u="{service}"><InstanceID>0</InstanceID>{args}</u:{action}></s:Body></s:Envelope>"#
        );
        read_xml(
            self.http
                .post(self.control.as_str())
                .header("Content-Type", "text/xml; charset=utf-8")
                .header("SOAPAction", &soap_action)
                .send(payload.as_bytes())
                .map_err(http_error)?,
        )
    }
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn media_metadata(escaped_uri: &str, mime_type: &str) -> Result<String, CastError> {
    if !valid_media_mime(mime_type) {
        return Err(invalid_mime());
    }
    let class = if mime_type.starts_with("audio/") {
        "object.item.audioItem"
    } else if mime_type.starts_with("image/") {
        "object.item.imageItem"
    } else {
        "object.item.videoItem"
    };

    let didl = format!(
        r#"<DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/"><item id="1" parentID="0" restricted="1"><dc:title>UnyCast</dc:title><upnp:class>{class}</upnp:class><res protocolInfo="http-get:*:{mime_type}:*">{escaped_uri}</res></item></DIDL-Lite>"#
    );
    Ok(escape_xml(&didl))
}

fn invalid_mime() -> CastError {
    CastError {
        code: ErrorCode::InvalidSource,
        message: "Specificare un tipo MIME audio, video o immagine senza parametri.",
    }
}

fn session_conflict() -> CastError {
    CastError {
        code: ErrorCode::SessionConflict,
        message: "Il ricevitore è occupato o ha cambiato sorgente.",
    }
}

fn validate_lan_url(url: &Url) -> Result<(), CastError> {
    let Some(Host::Ipv4(peer)) = url.host() else {
        return Err(invalid_endpoint());
    };
    if url.scheme() != "http"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
        || !(peer.is_private() || peer.is_loopback() || peer.is_link_local())
    {
        return Err(invalid_endpoint());
    }
    Ok(())
}

fn read_xml(mut response: Response<Body>) -> Result<String, CastError> {
    if !response.status().is_success() {
        return Err(rejected());
    }
    response
        .body_mut()
        .with_config()
        .limit(MAX_XML_BYTES)
        .read_to_string()
        .map_err(http_error)
}

fn xml(input: &str) -> Result<Document<'_>, CastError> {
    Document::parse_with_options(
        input,
        ParsingOptions {
            nodes_limit: 8192,
            ..ParsingOptions::default()
        },
    )
    .map_err(|_| rejected())
}

fn find_transport(input: &str, descriptor: &Url) -> Result<(Url, String), CastError> {
    let doc = xml(input)?;
    let root = doc.root_element();
    if !root.has_tag_name((DEVICE_NS, "root")) {
        return Err(rejected());
    }
    let base = match child_text(root, DEVICE_NS, "URLBase") {
        Some(value) => Url::parse(value).map_err(|_| invalid_endpoint())?,
        None => descriptor.clone(),
    };
    validate_lan_url(&base)?;
    if base.origin() != descriptor.origin() {
        return Err(invalid_endpoint());
    }

    for device in root
        .descendants()
        .filter(|node| node.has_tag_name((DEVICE_NS, "device")))
    {
        if !child_text(device, DEVICE_NS, "deviceType")
            .is_some_and(|text| versioned(text, RENDERER_PREFIX))
        {
            continue;
        }
        let Some(list) = child(device, DEVICE_NS, "serviceList") else {
            continue;
        };
        for node in list
            .children()
            .filter(|node| node.has_tag_name((DEVICE_NS, "service")))
        {
            let Some(service) = child_text(node, DEVICE_NS, "serviceType")
                .filter(|text| versioned(text, SERVICE_PREFIX))
            else {
                continue;
            };
            let control = child_text(node, DEVICE_NS, "controlURL").ok_or_else(rejected)?;
            let control = base.join(control).map_err(|_| invalid_endpoint())?;
            validate_lan_url(&control)?;
            if control.origin() != descriptor.origin() {
                return Err(invalid_endpoint());
            }
            return Ok((control, service.to_owned()));
        }
    }

    Err(CastError {
        code: ErrorCode::UnsupportedMode,
        message: "Il descrittore non espone AVTransport su un MediaRenderer.",
    })
}

fn versioned(text: &str, prefix: &str) -> bool {
    text.strip_prefix(prefix).is_some_and(|value| {
        !value.is_empty()
            && value.bytes().all(|byte| byte.is_ascii_digit())
            && value.parse::<u16>().is_ok_and(|version| version > 0)
    })
}

fn parse_transport_info(input: &str, service: &str) -> Result<TransportInfo, CastError> {
    let doc = xml(input)?;
    let info = action_response(&doc, service, "GetTransportInfo")?;
    let field = |key| {
        field_text(info, service, key)
            .filter(|text| {
                !text.is_empty() && text.len() <= 64 && !text.chars().any(char::is_control)
            })
            .map(str::to_owned)
            .ok_or_else(rejected)
    };
    Ok(TransportInfo {
        state: field("CurrentTransportState")?,
        status: field("CurrentTransportStatus")?,
        speed: field("CurrentSpeed")?,
    })
}

fn action_response<'a, 'input>(
    doc: &'a Document<'input>,
    service: &str,
    action: &str,
) -> Result<Node<'a, 'input>, CastError> {
    let envelope = doc.root_element();
    if !envelope.has_tag_name((SOAP_NS, "Envelope")) {
        return Err(rejected());
    }
    let body = child(envelope, SOAP_NS, "Body").ok_or_else(rejected)?;
    child(body, service, &format!("{action}Response")).ok_or_else(rejected)
}

fn field_text<'a>(node: Node<'a, '_>, service: &str, name: &str) -> Option<&'a str> {
    child_text(node, "", name).or_else(|| child_text(node, service, name))
}

fn child<'a, 'input>(
    node: Node<'a, 'input>,
    namespace: &str,
    name: &str,
) -> Option<Node<'a, 'input>> {
    node.children().find(|child| {
        child.is_element()
            && child.tag_name().name() == name
            && child.tag_name().namespace().unwrap_or("") == namespace
    })
}

fn child_text<'a>(node: Node<'a, '_>, namespace: &str, name: &str) -> Option<&'a str> {
    child(node, namespace, name)?.text().map(str::trim)
}

fn invalid_endpoint() -> CastError {
    CastError {
        code: ErrorCode::InvalidEndpoint,
        message: "Serve un URL HTTP del ricevitore su IPv4 locale con controllo AVTransport sullo stesso endpoint.",
    }
}

fn rejected() -> CastError {
    CastError {
        code: ErrorCode::ReceiverRejected,
        message: "Risposta DLNA non valida o richiesta rifiutata dal ricevitore.",
    }
}

fn http_error(error: ureq::Error) -> CastError {
    match error {
        ureq::Error::Timeout(_) => CastError {
            code: ErrorCode::Timeout,
            message: "Il ricevitore DLNA non ha risposto entro il limite.",
        },
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => CastError {
            code: ErrorCode::NetworkUnreachable,
            message: "Impossibile comunicare con il ricevitore DLNA.",
        },
        _ => rejected(),
    }
}
