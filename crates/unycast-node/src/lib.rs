//! Node-API adapter for UnyCast.

use napi::bindgen_prelude::{retain_current_module_for_unload_safety, spawn_blocking};
use napi::{Error, Result};
use napi_derive::napi;
use serde::Serialize;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use unycast::{CastError, Device, DiscoveryWatch, Endpoint, MediaSource, Mode, Session};

#[napi]
pub async fn discover(timeout_ms: u32) -> Result<Value> {
    let timeout = duration(timeout_ms, 30_000)?;
    blocking(move || to_value(unycast::discover(timeout))).await
}

#[napi]
pub fn options(device: Value, mode: String) -> Result<Value> {
    let device: Device = serde_json::from_value(device)
        .map_err(|_| error("InvalidEndpoint", "Expected a device from discovery"))?;
    let mode: Mode = serde_json::from_value(Value::String(mode))
        .map_err(|_| error("UnsupportedMode", "Expected media, web or mirror"))?;
    to_value(unycast::options(&device, mode).collect::<Vec<_>>())
}

#[napi(js_name = "probeMedia")]
pub async fn probe_media(endpoint: Value) -> Result<()> {
    let endpoint = parse_endpoint(endpoint)?;
    blocking(move || unycast::probe_media(&endpoint).map_err(cast_error)).await
}

#[napi]
pub async fn play(endpoint: Value, url: String, mime_type: String) -> Result<NodeSession> {
    let endpoint = parse_endpoint(endpoint)?;
    let source = MediaSource::new(&url, &mime_type).map_err(cast_error)?;
    blocking(move || {
        let session = unycast::play(&endpoint, &source).map_err(cast_error)?;
        Ok(NodeSession {
            endpoint_id: session.endpoint_id().to_owned(),
            protocol: to_value(session.protocol())?,
            session: Arc::new(Mutex::new(session)),
        })
    })
    .await
}

#[napi(js_name = "Session")]
pub struct NodeSession {
    endpoint_id: String,
    protocol: Value,
    session: Arc<Mutex<Session>>,
}

#[napi]
impl NodeSession {
    #[napi(getter, js_name = "endpointId")]
    pub fn endpoint_id(&self) -> String {
        self.endpoint_id.clone()
    }

    #[napi(getter)]
    pub fn protocol(&self) -> Value {
        self.protocol.clone()
    }

    #[napi]
    pub async fn status(&self) -> Result<Value> {
        let session = self.session.clone();
        blocking(move || {
            let session = session.lock().map_err(|_| worker_error())?;
            to_value(session.status().map_err(cast_error)?)
        })
        .await
    }

    #[napi]
    pub async fn stop(&self) -> Result<Value> {
        let session = self.session.clone();
        blocking(move || {
            let mut session = session.lock().map_err(|_| worker_error())?;
            to_value(session.stop().map_err(cast_error)?)
        })
        .await
    }
}

#[napi]
pub fn watch(scan_timeout_ms: u32, interval_ms: u32) -> Result<NodeDiscoveryWatch> {
    let timeout = duration(scan_timeout_ms, 30_000)?;
    let interval = duration(interval_ms, 60_000)?;
    retain_current_module_for_unload_safety();
    let watch = unycast::watch(timeout, interval).map_err(cast_error)?;
    Ok(NodeDiscoveryWatch {
        watch: Arc::new(watch),
    })
}

#[napi(js_name = "DiscoveryWatch")]
pub struct NodeDiscoveryWatch {
    watch: Arc<DiscoveryWatch>,
}

#[napi]
impl NodeDiscoveryWatch {
    #[napi]
    pub async fn next(&self, timeout_ms: u32) -> Result<Value> {
        let timeout = duration(timeout_ms, 60_000)?;
        let watch = self.watch.clone();
        blocking(move || to_value(watch.next_timeout(timeout))).await
    }

    #[napi]
    pub async fn stop(&self) -> Result<()> {
        let watch = self.watch.clone();
        blocking(move || watch.stop().map_err(cast_error)).await
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    spawn_blocking(work).await.map_err(|_| worker_error())?
}

fn parse_endpoint(value: Value) -> Result<Endpoint> {
    serde_json::from_value(value)
        .map_err(|_| error("InvalidEndpoint", "Expected an endpoint from discovery"))
}

fn duration(ms: u32, max: u32) -> Result<Duration> {
    if (1..=max).contains(&ms) {
        Ok(Duration::from_millis(u64::from(ms)))
    } else {
        Err(error(
            "InvalidSource",
            "Timeout is outside the supported range",
        ))
    }
}

fn to_value(value: impl Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|_| worker_error())
}

fn cast_error(value: CastError) -> Error {
    error(&format!("{:?}", value.code), value.message)
}

fn error(code: &str, message: &str) -> Error {
    Error::from_reason(format!("[UnyCast:{code}] {message}"))
}

fn worker_error() -> Error {
    error(
        "Internal",
        "The UnyCast worker could not finish the operation",
    )
}
