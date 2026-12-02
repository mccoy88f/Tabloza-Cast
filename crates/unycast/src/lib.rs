//! Discovery and media sessions for applications embedding UnyCast.
#![doc = include_str!("../../../docs/integrazione.md")]

pub use cast_core::{
    Capability, CastError, Device, Endpoint, ErrorCode, MediaSource, Mode, PlaybackState, Protocol,
    StopOutcome, StreamKind, Support,
};
pub use cast_discovery::{DiscoveryFailure, DiscoverySnapshot, discover_all as discover};

mod watch;
pub use cast_stream::{
    AccessUnit, Stream, StreamConfig, StreamStats, access_units, adts_frames, adts_sample_rate,
};
pub use watch::{DiscoveryWatch, watch};

use serde::Serialize;
use std::net::{IpAddr, SocketAddr};
use url::{Host, Url};

#[derive(Debug, Serialize)]
pub struct CastingOption<'a> {
    pub endpoint: &'a Endpoint,
    pub mode: Mode,
    pub support: Support,
}

/// List the modes implemented by this build for the detected endpoints.
/// This is a local check. Use `probe_media` to check receiver reachability.
pub fn options(device: &Device, mode: Mode) -> impl Iterator<Item = CastingOption<'_>> {
    device.endpoints.iter().map(move |endpoint| CastingOption {
        endpoint,
        mode,
        support: match mode {
            Mode::Media if backend(endpoint).is_ok() => Support::Experimental,
            // Mirror = live stream produced by the host (HLS); Google Cast only for now.
            Mode::Mirror if matches!(backend(endpoint), Ok(Backend::GoogleCast(_))) => {
                Support::Experimental
            }
            _ => Support::Unsupported,
        },
    })
}

/// Check that the selected endpoint responds to the media control protocol.
/// A successful probe does not establish support for a particular file or codec.
pub fn probe_media(endpoint: &Endpoint) -> Result<(), CastError> {
    match backend(endpoint)? {
        Backend::GoogleCast(address) => cast_google::probe(address),
        Backend::Dlna(url) => cast_dlna::probe(url).map(|_| ()),
    }
}

/// Options for starting a playback or a live stream.
#[derive(Clone, Copy, Debug, Default)]
pub struct CastOptions {
    /// Stop another app running on the receiver (Google Cast) instead of failing with
    /// `SessionConflict`. Set it only after the user confirmed.
    pub replace_running_app: bool,
}

/// Start playback on the exact endpoint selected by the host application.
pub fn play(endpoint: &Endpoint, media: &MediaSource) -> Result<Session, CastError> {
    play_with(endpoint, media, CastOptions::default())
}

/// `play` with options.
pub fn play_with(
    endpoint: &Endpoint,
    media: &MediaSource,
    options: CastOptions,
) -> Result<Session, CastError> {
    let playback = match backend(endpoint)? {
        Backend::GoogleCast(address) => Playback::GoogleCast(cast_google::play_with(
            address,
            media,
            options.replace_running_app,
        )?),
        Backend::Dlna(url) => Playback::Dlna(cast_dlna::play_with_mime(
            url,
            media.url(),
            media.mime_type(),
        )?),
    };
    Ok(Session {
        endpoint_id: endpoint.id.clone(),
        protocol: endpoint.protocol,
        playback,
    })
}

pub use cast_google::RunningApp;

/// Applications running on a Google Cast receiver (diagnostics, session conflicts).
pub fn running_apps(endpoint: &Endpoint) -> Result<Vec<RunningApp>, CastError> {
    match backend(endpoint)? {
        Backend::GoogleCast(address) => cast_google::running_apps(address),
        Backend::Dlna(_) => Err(CastError {
            code: ErrorCode::UnsupportedMode,
            message: "Disponibile solo per Google Cast.",
        }),
    }
}

/// Show a live stream produced by the host on the selected receiver.
/// The stream must already hold a few segments (`Stream::wait_ready`).
pub fn mirror(endpoint: &Endpoint, stream: &Stream) -> Result<Session, CastError> {
    mirror_with(endpoint, stream, CastOptions::default())
}

/// `mirror` with options.
pub fn mirror_with(
    endpoint: &Endpoint,
    stream: &Stream,
    options: CastOptions,
) -> Result<Session, CastError> {
    match backend(endpoint)? {
        Backend::GoogleCast(address) => {
            let url = stream.url_for(address.ip())?;
            let source = MediaSource::live(&url, "application/x-mpegurl")?;
            play_with(endpoint, &source, options)
        }
        Backend::Dlna(_) => Err(CastError {
            code: ErrorCode::UnsupportedMode,
            message: "La trasmissione live su DLNA non è ancora disponibile.",
        }),
    }
}

/// Handle to one playback. The host can move it to a worker and query or stop it.
/// Dropping the handle performs no network I/O.
pub struct Session {
    endpoint_id: String,
    protocol: Protocol,
    playback: Playback,
}

impl Session {
    pub fn endpoint_id(&self) -> &str {
        &self.endpoint_id
    }

    pub fn protocol(&self) -> Protocol {
        self.protocol
    }

    pub fn status(&self) -> Result<PlaybackState, CastError> {
        match &self.playback {
            Playback::GoogleCast(playback) => playback.status(),
            Playback::Dlna(playback) => playback.status(),
        }
    }

    pub fn stop(&mut self) -> Result<StopOutcome, CastError> {
        match &mut self.playback {
            Playback::GoogleCast(playback) => playback.stop(),
            Playback::Dlna(playback) => playback.stop(),
        }
    }
}

enum Playback {
    GoogleCast(cast_google::Playback),
    Dlna(cast_dlna::Playback),
}

enum Backend<'a> {
    GoogleCast(SocketAddr),
    Dlna(&'a str),
}

fn backend(endpoint: &Endpoint) -> Result<Backend<'_>, CastError> {
    let invalid = || CastError {
        code: ErrorCode::InvalidEndpoint,
        message: "L’endpoint deve indicare un ricevitore sulla rete locale.",
    };
    let address = endpoint.address;
    let local = match address.ip() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_loopback(),
    };
    match endpoint.protocol {
        Protocol::GoogleCast if local && address.port() != 0 => Ok(Backend::GoogleCast(address)),
        Protocol::GoogleCast => Err(invalid()),
        Protocol::Dlna => {
            let raw = endpoint.description_url.as_deref().ok_or_else(invalid)?;
            let url = Url::parse(raw).map_err(|_| invalid())?;
            if !local
                || url.scheme() != "http"
                || !matches!(url.host(), Some(Host::Ipv4(ip)) if IpAddr::from(ip) == address.ip())
                || url.port_or_known_default() != Some(address.port())
                || address.port() == 0
                || !url.username().is_empty()
                || url.password().is_some()
                || url.fragment().is_some()
            {
                return Err(invalid());
            }
            Ok(Backend::Dlna(raw))
        }
        _ => Err(CastError {
            code: ErrorCode::UnsupportedMode,
            message: "Questo protocollo non ha un provider di riproduzione media.",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(protocol: Protocol, description_url: Option<&str>) -> Endpoint {
        Endpoint {
            protocol,
            id: "endpoint".into(),
            address: "192.168.1.50:8009".parse().unwrap(),
            description_url: description_url.map(str::to_owned),
            capabilities: Vec::new(),
        }
    }

    #[test]
    fn offers_only_media_adapters_present_in_this_build() {
        let device = Device {
            id: "receiver".into(),
            name: "Receiver".into(),
            endpoints: vec![
                endpoint(Protocol::GoogleCast, None),
                endpoint(
                    Protocol::Dlna,
                    Some("http://192.168.1.50:8009/renderer.xml"),
                ),
                endpoint(Protocol::AirPlay, None),
            ],
        };
        assert_eq!(
            options(&device, Mode::Media)
                .map(|option| option.support)
                .collect::<Vec<_>>(),
            [
                Support::Experimental,
                Support::Experimental,
                Support::Unsupported
            ]
        );
        assert_eq!(
            options(&device, Mode::Mirror)
                .map(|option| option.support)
                .collect::<Vec<_>>(),
            [
                Support::Experimental,
                Support::Unsupported,
                Support::Unsupported
            ]
        );
    }

    #[test]
    fn rejects_a_descriptor_from_another_endpoint_before_connecting() {
        let endpoint = endpoint(
            Protocol::Dlna,
            Some("http://192.168.1.51:8009/renderer.xml"),
        );
        assert_eq!(
            probe_media(&endpoint).unwrap_err().code,
            ErrorCode::InvalidEndpoint
        );
    }

    #[test]
    fn handles_can_move_to_an_application_worker() {
        fn assert_send<T: Send>() {}
        assert_send::<Session>();
        assert_send::<DiscoveryWatch>();
    }
}
