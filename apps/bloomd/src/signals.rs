//! Termination signal handling shared by the normal daemon and the demo.
//!
//! The launcher stops the daemon with SIGTERM on exit, so handling only Ctrl+C
//! would take the ungraceful path on every normal shutdown: no drain, and no
//! record of why it stopped.
//!
//! Install once, before any startup side effect, and reuse the handle for every
//! wait. Creating the streams per select iteration drops a notification that
//! arrives while another branch wins: the signal handler stays installed, but the
//! discarded receiver takes the queued notification with it, so a SIGTERM sent
//! during a successful accept would never be seen. Reusing a cancel-safe receiver
//! keeps that notification pending for the next iteration. Installing the
//! handlers early also keeps a signal that arrives during startup pending for the
//! normal drain instead of taking the default abrupt-kill disposition.

#[cfg(unix)]
pub struct TerminationSignals {
    interrupt: tokio::signal::unix::Signal,
    terminate: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl TerminationSignals {
    /// Install the handlers. Failing closed is explicit: without a handler the
    /// default disposition would kill the daemon without draining.
    pub fn install() -> std::io::Result<Self> {
        use tokio::signal::unix::{signal, SignalKind};
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
        })
    }

    /// Wait for the next termination signal, naming it for the log.
    ///
    /// Both receives are cancel safe, so dropping this future keeps any queued
    /// notification in the retained streams.
    pub async fn recv(&mut self) -> &'static str {
        tokio::select! {
            _ = self.interrupt.recv() => "SIGINT",
            _ = self.terminate.recv() => "SIGTERM",
        }
    }
}

#[cfg(not(unix))]
pub struct TerminationSignals;

#[cfg(not(unix))]
impl TerminationSignals {
    pub fn install() -> std::io::Result<Self> {
        Ok(Self)
    }

    pub async fn recv(&mut self) -> &'static str {
        let _ = tokio::signal::ctrl_c().await;
        "SIGINT"
    }
}
