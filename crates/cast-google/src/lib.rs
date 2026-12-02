//! Media playback through the Google Cast Default Media Receiver.

mod channel;

use cast_core::{CastError, ErrorCode, MediaSource, PlaybackState, StopOutcome};
use channel::{Channel, MEDIA, PLATFORM, RECEIVER, rejected};
use serde::Deserialize;
use serde_json::json;
use std::net::SocketAddr;

const DEFAULT_MEDIA_RECEIVER: &str = "CC1AD845";
const BACKDROP: &str = "E8C28D3C";

/// Check that the selected receiver responds to the Cast control channel.
pub fn probe(address: SocketAddr) -> Result<(), CastError> {
    receiver_status(&mut Channel::open(address)?).map(|_| ())
}

/// Load media on the selected receiver. An active app or media session is preserved.
pub fn play(address: SocketAddr, media: &MediaSource) -> Result<Playback, CastError> {
    let mut channel = Channel::open(address)?;
    let status = receiver_status(&mut channel)?;
    if status.other_active_app() {
        return Err(busy());
    }
    let app = if let Some(app) = status.media_app() {
        app.clone()
    } else {
        let reply: ReceiverReply = channel.request(
            RECEIVER,
            PLATFORM,
            json!({"type": "LAUNCH", "appId": DEFAULT_MEDIA_RECEIVER}),
            "RECEIVER_STATUS",
        )?;
        reply
            .status
            .applications
            .into_iter()
            .find(|app| app.id == DEFAULT_MEDIA_RECEIVER)
            .ok_or_else(rejected)?
    };
    channel.connect(&app.transport_id)?;
    if media_status(&mut channel, &app)?
        .iter()
        .any(MediaStatus::active)
    {
        return Err(busy());
    }
    let reply: MediaReply = channel.request(
        MEDIA,
        &app.transport_id,
        json!({
            "type": "LOAD",
            "sessionId": app.session_id,
            "autoplay": true,
            "media": {
                "contentId": media.url(),
                "contentType": media.mime_type(),
                "streamType": "BUFFERED"
            }
        }),
        "MEDIA_STATUS",
    )?;
    let status = reply
        .status
        .iter()
        .find(|status| {
            status
                .media
                .as_ref()
                .is_some_and(|entry| entry.content_id == media.url())
        })
        .or_else(|| match reply.status.as_slice() {
            [status] if status.media.is_none() => Some(status),
            _ => None,
        })
        .ok_or_else(rejected)?;
    if status.state() == PlaybackState::Failed {
        return Err(rejected());
    }

    Ok(Playback {
        address,
        app_session_id: app.session_id,
        media_session_id: status.media_session_id,
        content_id: media.url().to_owned(),
        stopped: None,
    })
}

pub struct Playback {
    address: SocketAddr,
    app_session_id: String,
    media_session_id: i64,
    content_id: String,
    stopped: Option<StopOutcome>,
}

impl Playback {
    /// Query the media session returned by this handle's LOAD request.
    pub fn status(&self) -> Result<PlaybackState, CastError> {
        if let Some(outcome) = self.stopped {
            return Ok(match outcome {
                StopOutcome::SourceChanged => PlaybackState::SourceChanged,
                _ => PlaybackState::Idle,
            });
        }
        let (_, playback) = self.inspect()?;
        Ok(playback.state())
    }

    /// Stop the media session started by this handle. Successful stops are idempotent.
    pub fn stop(&mut self) -> Result<StopOutcome, CastError> {
        if let Some(outcome) = self.stopped {
            return Ok(outcome);
        }
        let (mut channel, playback) = self.inspect()?;
        let outcome = match playback {
            Inspection::Idle => StopOutcome::AlreadyIdle,
            Inspection::Changed => StopOutcome::SourceChanged,
            Inspection::Owned {
                state: PlaybackState::Idle | PlaybackState::Failed,
                ..
            } => StopOutcome::AlreadyIdle,
            Inspection::Owned { destination, .. } => {
                let _: MediaReply = channel.request(
                    MEDIA,
                    &destination,
                    json!({"type": "STOP", "mediaSessionId": self.media_session_id}),
                    "MEDIA_STATUS",
                )?;
                StopOutcome::Stopped
            }
        };
        self.stopped = Some(outcome);
        Ok(outcome)
    }

    fn inspect(&self) -> Result<(Channel, Inspection), CastError> {
        let mut channel = Channel::open(self.address)?;
        let status = receiver_status(&mut channel)?;
        let Some(app) = status.media_app() else {
            let inspection = if status.other_active_app() {
                Inspection::Changed
            } else {
                Inspection::Idle
            };
            return Ok((channel, inspection));
        };
        if app.session_id != self.app_session_id {
            return Ok((channel, Inspection::Changed));
        }
        channel.connect(&app.transport_id)?;
        let statuses = media_status(&mut channel, app)?;
        let inspection = classify_media(
            &statuses,
            self.media_session_id,
            &self.content_id,
            &app.transport_id,
        );
        Ok((channel, inspection))
    }
}

fn classify_media(
    statuses: &[MediaStatus],
    session_id: i64,
    content_id: &str,
    destination: &str,
) -> Inspection {
    if let Some(status) = statuses.iter().find(|status| {
        status.media_session_id == session_id
            && status
                .media
                .as_ref()
                .is_none_or(|media| media.content_id == content_id)
    }) {
        Inspection::Owned {
            state: status.state(),
            destination: destination.to_owned(),
        }
    } else if statuses.iter().any(MediaStatus::active) {
        Inspection::Changed
    } else {
        Inspection::Idle
    }
}

enum Inspection {
    Owned {
        state: PlaybackState,
        destination: String,
    },
    Idle,
    Changed,
}

impl Inspection {
    fn state(&self) -> PlaybackState {
        match self {
            Self::Owned { state, .. } => *state,
            Self::Idle => PlaybackState::Idle,
            Self::Changed => PlaybackState::SourceChanged,
        }
    }
}

fn receiver_status(channel: &mut Channel) -> Result<ReceiverStatus, CastError> {
    let reply: ReceiverReply = channel.request(
        RECEIVER,
        PLATFORM,
        json!({"type": "GET_STATUS"}),
        "RECEIVER_STATUS",
    )?;
    Ok(reply.status)
}

fn media_status(channel: &mut Channel, app: &App) -> Result<Vec<MediaStatus>, CastError> {
    let reply: MediaReply = channel.request(
        MEDIA,
        &app.transport_id,
        json!({"type": "GET_STATUS"}),
        "MEDIA_STATUS",
    )?;
    Ok(reply.status)
}

fn busy() -> CastError {
    CastError {
        code: ErrorCode::SessionConflict,
        message: "Il ricevitore Google Cast è già occupato.",
    }
}

#[derive(Deserialize)]
struct ReceiverReply {
    status: ReceiverStatus,
}

#[derive(Deserialize)]
struct ReceiverStatus {
    #[serde(default)]
    applications: Vec<App>,
}

impl ReceiverStatus {
    fn media_app(&self) -> Option<&App> {
        self.applications
            .iter()
            .find(|app| app.id == DEFAULT_MEDIA_RECEIVER)
    }

    fn other_active_app(&self) -> bool {
        self.applications.iter().any(|app| {
            !app.is_idle_screen && app.id != DEFAULT_MEDIA_RECEIVER && app.id != BACKDROP
        })
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct App {
    #[serde(rename = "appId")]
    id: String,
    session_id: String,
    transport_id: String,
    #[serde(default)]
    is_idle_screen: bool,
}

#[derive(Deserialize)]
struct MediaReply {
    status: Vec<MediaStatus>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MediaStatus {
    media_session_id: i64,
    player_state: String,
    idle_reason: Option<String>,
    media: Option<MediaInfo>,
}

impl MediaStatus {
    fn state(&self) -> PlaybackState {
        match self.player_state.as_str() {
            "PLAYING" => PlaybackState::Playing,
            "BUFFERING" | "LOADING" => PlaybackState::Loading,
            "PAUSED" => PlaybackState::Paused,
            "IDLE" if self.idle_reason.as_deref() == Some("ERROR") => PlaybackState::Failed,
            "IDLE" => PlaybackState::Idle,
            _ => PlaybackState::Unknown,
        }
    }

    fn active(&self) -> bool {
        !matches!(self.state(), PlaybackState::Idle | PlaybackState::Failed)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MediaInfo {
    content_id: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_playing_owned_media_from_replacement() {
        let statuses = serde_json::from_value::<MediaReply>(json!({"status": [
            {"mediaSessionId": 2, "playerState": "PLAYING", "media": {"contentId": "video"}}
        ]}))
        .unwrap()
        .status;

        assert_eq!(
            classify_media(&statuses, 2, "video", "app").state(),
            PlaybackState::Playing
        );
        assert_eq!(
            classify_media(&statuses, 1, "video", "app").state(),
            PlaybackState::SourceChanged
        );
        assert_eq!(
            classify_media(&statuses, 2, "other-video", "app").state(),
            PlaybackState::SourceChanged
        );
        assert_eq!(
            classify_media(&[], 2, "video", "app").state(),
            PlaybackState::Idle
        );
    }
}
