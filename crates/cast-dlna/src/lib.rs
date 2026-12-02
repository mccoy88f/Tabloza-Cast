//! Read-only probes for a user-selected DLNA MediaRenderer.

use cast_core::{CastError, ErrorCode};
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
    let action = format!("\"{service}#GetTransportInfo\"");
    let payload = format!(
        r#"<?xml version="1.0"?><s:Envelope xmlns:s="{SOAP_NS}" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body><u:GetTransportInfo xmlns:u="{service}"><InstanceID>0</InstanceID></u:GetTransportInfo></s:Body></s:Envelope>"#
    );
    let response = read_xml(
        http.post(control.as_str())
            .header("Content-Type", "text/xml; charset=utf-8")
            .header("SOAPAction", &action)
            .send(payload.as_bytes())
            .map_err(http_error)?,
    )?;
    parse_transport_info(&response, &service)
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
    let envelope = doc.root_element();
    if !envelope.has_tag_name((SOAP_NS, "Envelope")) {
        return Err(rejected());
    }
    let body = child(envelope, SOAP_NS, "Body").ok_or_else(rejected)?;
    let info = child(body, service, "GetTransportInfoResponse").ok_or_else(rejected)?;
    let field = |key| {
        child_text(info, "", key)
            .or_else(|| child_text(info, service, key))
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
