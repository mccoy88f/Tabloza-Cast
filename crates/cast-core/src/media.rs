use crate::{CastError, ErrorCode};
use serde::Serialize;
use url::Url;

#[derive(Clone, Debug)]
pub struct MediaSource {
    url: Url,
    mime_type: String,
}

impl MediaSource {
    /// Create a source URI for the receiver to fetch directly.
    pub fn new(url: &str, mime_type: &str) -> Result<Self, CastError> {
        let url = parse_media_url(url)?;
        if !valid_media_mime(mime_type) {
            return Err(CastError {
                code: ErrorCode::InvalidSource,
                message: "Specificare un tipo MIME audio, video o immagine senza parametri.",
            });
        }
        Ok(Self {
            url,
            mime_type: mime_type.to_owned(),
        })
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

pub fn valid_media_mime(mime_type: &str) -> bool {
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
