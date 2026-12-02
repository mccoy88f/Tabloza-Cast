use crate::{CastError, ErrorCode};
use serde::Serialize;
use url::Url;

/// How the receiver should treat the source: a finite file or a live stream without an end.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StreamKind {
    #[default]
    Buffered,
    Live,
}

#[derive(Clone, Debug)]
pub struct MediaSource {
    url: Url,
    mime_type: String,
    kind: StreamKind,
}

impl MediaSource {
    /// Create a source URI for the receiver to fetch directly.
    pub fn new(url: &str, mime_type: &str) -> Result<Self, CastError> {
        Self::with_kind(url, mime_type, StreamKind::Buffered)
    }

    /// Create a live source (HLS playlist or continuous MPEG-TS) that has no end.
    pub fn live(url: &str, mime_type: &str) -> Result<Self, CastError> {
        Self::with_kind(url, mime_type, StreamKind::Live)
    }

    fn with_kind(url: &str, mime_type: &str, kind: StreamKind) -> Result<Self, CastError> {
        let url = parse_media_url(url)?;
        if !valid_media_mime(mime_type) {
            return Err(CastError {
                code: ErrorCode::InvalidSource,
                message: "Specificare un tipo MIME audio, video, immagine o playlist HLS senza parametri.",
            });
        }
        Ok(Self {
            url,
            mime_type: mime_type.to_owned(),
            kind,
        })
    }

    pub fn kind(&self) -> StreamKind {
        self.kind
    }

    pub fn url(&self) -> &str {
        self.url.as_str()
    }

    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }
}

pub fn parse_media_url(raw: &str) -> Result<Url, CastError> {
    Url::parse(raw)
        .ok()
        .filter(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
                && url.port() != Some(0)
                && url.as_str().len() <= 8192
        })
        .ok_or(CastError {
            code: ErrorCode::InvalidSource,
            message: "Serve un URL media HTTP o HTTPS senza credenziali integrate.",
        })
}

/// HLS playlists use application types rather than audio/video.
const PLAYLIST_TYPES: [&str; 2] = ["application/x-mpegurl", "application/vnd.apple.mpegurl"];

pub fn valid_media_mime(mime_type: &str) -> bool {
    if PLAYLIST_TYPES.contains(&mime_type.to_ascii_lowercase().as_str()) {
        return true;
    }
    let Some((kind, subtype)) = mime_type.split_once('/') else {
        return false;
    };
    matches!(kind, "audio" | "image" | "video")
        && !subtype.is_empty()
        && mime_type.len() <= 127
        && subtype
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'+' | b'.' | b'_'))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlaybackState {
    Idle,
    Loading,
    Playing,
    Paused,
    Failed,
    SourceChanged,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StopOutcome {
    Stopped,
    AlreadyIdle,
    SourceChanged,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_hls_playlists_and_transport_streams() {
        assert!(valid_media_mime("application/x-mpegURL"));
        assert!(valid_media_mime("application/vnd.apple.mpegurl"));
        assert!(valid_media_mime("video/mp2t"));
        assert!(!valid_media_mime("application/json"));
        assert!(!valid_media_mime("video/mp4; codecs=avc1"));
    }

    #[test]
    fn keeps_the_stream_kind() {
        let file = MediaSource::new("http://192.168.1.10/a.mp4", "video/mp4").unwrap();
        let live =
            MediaSource::live("http://192.168.1.10/t/live.m3u8", "application/x-mpegurl").unwrap();
        assert_eq!(file.kind(), StreamKind::Buffered);
        assert_eq!(live.kind(), StreamKind::Live);
    }
}
