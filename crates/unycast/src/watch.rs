use crate::{CastError, DiscoverySnapshot, ErrorCode, discover};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Runs repeated discovery snapshots in a worker. Slow consumers receive the
/// latest completed snapshot. The first scan starts immediately.
pub fn watch(scan_timeout: Duration, interval: Duration) -> Result<DiscoveryWatch, CastError> {
    if scan_timeout.is_zero() || scan_timeout > Duration::from_secs(30) || interval.is_zero() {
        return Err(CastError {
            code: ErrorCode::InvalidSource,
            message: "Specificare una scansione da 1 ns a 30 s e un intervallo positivo.",
        });
    }
    let mailbox = Arc::new(Mailbox::default());
    let worker_mailbox = mailbox.clone();
    let worker = thread::Builder::new()
        .name("unycast-discovery".into())
        .spawn(move || {
            loop {
                if worker_mailbox.state.lock().unwrap().stopped {
                    break;
                }
                let snapshot = discover(scan_timeout);
                let mut state = worker_mailbox.state.lock().unwrap();
                if state.stopped {
                    break;
                }
                state.latest = Some(snapshot);
                worker_mailbox.changed.notify_all();
                let (state, _) = worker_mailbox
                    .changed
                    .wait_timeout_while(state, interval, |state| !state.stopped)
                    .unwrap();
                if state.stopped {
                    break;
                }
            }
        })
        .map_err(|_| CastError {
            code: ErrorCode::Internal,
            message: "Impossibile avviare il monitor di discovery.",
        })?;
    Ok(DiscoveryWatch {
        mailbox,
        worker: Mutex::new(Some(worker)),
    })
}

pub struct DiscoveryWatch {
    mailbox: Arc<Mailbox>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl DiscoveryWatch {
    /// Wait up to `timeout` for the latest unconsumed snapshot.
    pub fn next_timeout(&self, timeout: Duration) -> Option<DiscoverySnapshot> {
        let state = self.mailbox.state.lock().unwrap();
        let (mut state, _) = self
            .mailbox
            .changed
            .wait_timeout_while(state, timeout, |state| {
                state.latest.is_none() && !state.stopped
            })
            .unwrap();
        state.latest.take()
    }

    /// Cancel future scans and wait for any active bounded scan to close.
    pub fn stop(&self) -> Result<(), CastError> {
        self.cancel();
        let mut worker = self.worker.lock().unwrap();
        let Some(handle) = worker.take() else {
            return Ok(());
        };
        handle.join().map_err(|_| CastError {
            code: ErrorCode::Internal,
            message: "Il monitor di discovery si è interrotto.",
        })
    }

    fn cancel(&self) {
        let mut state = self.mailbox.state.lock().unwrap();
        state.stopped = true;
        state.latest = None;
        self.mailbox.changed.notify_all();
    }
}

impl Drop for DiscoveryWatch {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Default)]
struct Mailbox {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    latest: Option<DiscoverySnapshot>,
    stopped: bool,
}
