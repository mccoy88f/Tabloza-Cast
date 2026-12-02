//! Bounded snapshots of Google Cast DNS-SD advertisements.

mod ssdp;
pub use ssdp::discover_dlna;

use cast_core::{Capability, CastError, Device, Endpoint, ErrorCode, Mode, Protocol, Support};
use mdns_sd::{ResolvedService, ServiceDaemon, ServiceEvent};
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

const CAST_SERVICE: &str = "_googlecast._tcp.local.";
const MAX_DEVICES: usize = 256;
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// Browse for the supplied duration and return the advertisements still present.
pub fn discover_google_cast(timeout: Duration) -> Result<Vec<Device>, CastError> {
    let daemon = ServiceDaemon::new().map_err(|_| CastError {
        code: ErrorCode::DiscoveryDenied,
        message: "Impossibile avviare la discovery mDNS.",
    })?;

    let result = browse(&daemon, timeout);
    let shutdown = daemon
        .shutdown()
        .ok()
        .and_then(|status| status.recv_timeout(SHUTDOWN_TIMEOUT).ok());
    result.and_then(|devices| {
        if shutdown == Some(mdns_sd::DaemonStatus::Shutdown) {
            Ok(devices)
        } else {
            Err(CastError {
                code: ErrorCode::Internal,
                message: "Chiusura della discovery mDNS non confermata.",
            })
        }
    })
}

fn browse(daemon: &ServiceDaemon, timeout: Duration) -> Result<Vec<Device>, CastError> {
    let events = daemon.browse(CAST_SERVICE).map_err(|_| CastError {
        code: ErrorCode::DiscoveryDenied,
        message: "Impossibile avviare la ricerca dei ricevitori Google Cast.",
    })?;
    let started = Instant::now();
    let mut devices = BTreeMap::new();

    loop {
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            break;
        }
        match events.recv_timeout(remaining) {
            Ok(event) => apply_event(&mut devices, event),
            Err(mdns_sd::RecvTimeoutError::Timeout) => break,
            Err(mdns_sd::RecvTimeoutError::Disconnected) => {
                return Err(CastError {
                    code: ErrorCode::Internal,
                    message: "Il servizio mDNS si è interrotto durante la ricerca.",
                });
            }
        }
    }

    Ok(devices.into_values().collect())
}

fn apply_event(devices: &mut BTreeMap<String, Device>, event: ServiceEvent) {
    match event {
        ServiceEvent::ServiceResolved(service) => {
            let key = service.get_fullname().to_ascii_lowercase();
            if devices.len() < MAX_DEVICES || devices.contains_key(&key) {
                if let Some(device) = device_from_service(&service) {
                    devices.insert(key, device);
                } else {
                    devices.remove(&key);
                }
            }
        }
        ServiceEvent::ServiceRemoved(_, fullname) => {
            devices.remove(&fullname.to_ascii_lowercase());
        }
        _ => {}
    }
}

fn device_from_service(service: &ResolvedService) -> Option<Device> {
    device_from_record(
        service.get_fullname(),
        service.get_property_val_str("fn"),
        service.get_port(),
        service.get_addresses_v4(),
    )
}

fn device_from_record(
    fullname: &str,
    name: Option<&str>,
    port: u16,
    addresses: impl IntoIterator<Item = Ipv4Addr>,
) -> Option<Device> {
    let mut addresses: Vec<Ipv4Addr> = addresses
        .into_iter()
        .filter(|address| {
            !address.is_unspecified() && !address.is_multicast() && !address.is_broadcast()
        })
        .collect();
    addresses.sort_unstable();
    addresses.dedup();
    if port == 0 || addresses.is_empty() {
        return None;
    }

    let id = format!("google-cast:{}", fullname.to_ascii_lowercase());
    let name = name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(fullname)
        .to_owned();
    let endpoints = addresses
        .into_iter()
        .map(|ip| {
            let address = SocketAddr::from((ip, port));
            Endpoint {
                protocol: Protocol::GoogleCast,
                id: format!("{id}:{address}"),
                address,
                description_url: None,
                capabilities: [Mode::Web, Mode::Media, Mode::Mirror]
                    .into_iter()
                    .map(|mode| Capability {
                        mode,
                        support: Support::Unknown,
                        audio: None,
                    })
                    .collect(),
            }
        })
        .collect();
    Some(Device {
        id,
        name,
        endpoints,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULLNAME: &str = "Sala._googlecast._tcp.local.";
    const IP: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 21);

    #[test]
    fn resolves_unique_endpoints_without_claiming_support() {
        let device = device_from_record(
            FULLNAME,
            Some("Sala riunioni"),
            8009,
            [IP, Ipv4Addr::UNSPECIFIED, IP],
        )
        .expect("valid advertisement");

        assert_eq!(device.name, "Sala riunioni");
        assert_eq!(device.endpoints.len(), 1);
        assert_eq!(device.endpoints[0].address, SocketAddr::from((IP, 8009)));
        assert_eq!(device.endpoints[0].capabilities.len(), 3);
        assert!(device.endpoints[0].capabilities.iter().all(|capability| {
            capability.support == Support::Unknown && capability.audio.is_none()
        }));
    }

    #[test]
    fn rejects_missing_endpoint() {
        assert!(device_from_record(FULLNAME, None, 0, [IP]).is_none());
        assert!(device_from_record(FULLNAME, None, 8009, [Ipv4Addr::BROADCAST]).is_none());
    }

    #[test]
    fn removes_records_case_insensitively() {
        let device = device_from_record(FULLNAME, None, 8009, [IP]).expect("valid advertisement");
        assert_eq!(device.name, FULLNAME);
        let mut devices = BTreeMap::from([(FULLNAME.to_ascii_lowercase(), device)]);
        apply_event(
            &mut devices,
            ServiceEvent::ServiceRemoved(CAST_SERVICE.to_owned(), FULLNAME.to_ascii_uppercase()),
        );
        assert!(devices.is_empty());
    }
}
