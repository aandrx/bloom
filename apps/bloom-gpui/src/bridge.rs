//! Tokio worker thread and channel bridge for the read-only GPUI client.
//!
//! All socket work runs on a dedicated background thread with its own Tokio
//! runtime. The UI only exchanges plain messages over channels; it never
//! blocks on IPC and never needs a window to exercise this module in tests.

use bloom_client::daemon::{self, ConnectionState, Snapshot, SnapshotRequest};
use bloom_domain::ConversationId;
use bloom_ipc::client::BloomClient;
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use futures::StreamExt;
use std::path::PathBuf;
use std::thread::JoinHandle;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeCommand {
    Select(ConversationId),
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeUpdate {
    Connection(ConnectionState),
    Snapshot(Snapshot),
    Failed(String),
}

pub struct Bridge {
    commands: UnboundedSender<BridgeCommand>,
    updates: UnboundedReceiver<BridgeUpdate>,
    worker: Option<JoinHandle<()>>,
}

impl Bridge {
    pub fn spawn(socket: PathBuf) -> Self {
        let (commands, command_rx) = unbounded();
        let (update_tx, updates) = unbounded();
        let worker = std::thread::Builder::new()
            .name("bloom-gpui-bridge".to_string())
            .spawn(move || run_worker(socket, command_rx, update_tx))
            .expect("failed to start bloom-gpui bridge thread");
        Self {
            commands,
            updates,
            worker: Some(worker),
        }
    }

    pub fn command_sender(&self) -> UnboundedSender<BridgeCommand> {
        self.commands.clone()
    }

    pub fn select(&self, id: ConversationId) -> bool {
        self.commands
            .unbounded_send(BridgeCommand::Select(id))
            .is_ok()
    }

    pub fn try_update(&mut self) -> Option<BridgeUpdate> {
        self.updates.try_recv().ok()
    }

    pub async fn next_update(&mut self) -> Option<BridgeUpdate> {
        self.updates.next().await
    }

    pub fn shutdown(mut self) {
        let _ = self.commands.unbounded_send(BridgeCommand::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.commands.unbounded_send(BridgeCommand::Shutdown);
        // Do not join in Drop: the UI may close while an IPC read is still
        // timing out, and the worker thread has no owned daemon state.
        self.worker.take();
    }
}

fn run_worker(
    socket: PathBuf,
    mut commands: UnboundedReceiver<BridgeCommand>,
    updates: UnboundedSender<BridgeUpdate>,
) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("failed to build bloom-gpui bridge runtime");
    runtime.block_on(async move {
        let client = BloomClient::new(socket);
        let _ = updates.unbounded_send(BridgeUpdate::Connection(ConnectionState::Connecting));
        match daemon::snapshot(&client, SnapshotRequest::default()).await {
            Ok(snapshot) => {
                let _ =
                    updates.unbounded_send(BridgeUpdate::Connection(ConnectionState::Connected));
                let _ = updates.unbounded_send(BridgeUpdate::Snapshot(snapshot));
            }
            Err(error) => {
                let _ =
                    updates.unbounded_send(BridgeUpdate::Failed(format!("Read failed: {error}")));
                let _ =
                    updates.unbounded_send(BridgeUpdate::Connection(ConnectionState::Disconnected));
                return;
            }
        }

        while let Some(command) = commands.next().await {
            match command {
                BridgeCommand::Select(id) => {
                    match daemon::snapshot(&client, Some(id).into()).await {
                        Ok(snapshot) => {
                            let _ = updates.unbounded_send(BridgeUpdate::Snapshot(snapshot));
                        }
                        Err(error) => {
                            let _ = updates.unbounded_send(BridgeUpdate::Failed(format!(
                                "Selected chat could not be read: {error}"
                            )));
                        }
                    }
                }
                BridgeCommand::Shutdown => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bloom_client::daemon::ConnectionState;
    use std::time::Duration;

    #[test]
    fn bridge_reports_connect_failure_without_a_daemon() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("missing.sock");
        let mut bridge = Bridge::spawn(socket);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let first = runtime
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(5), bridge.next_update()).await
            })
            .unwrap()
            .unwrap();
        assert_eq!(first, BridgeUpdate::Connection(ConnectionState::Connecting));
        let failed = runtime
            .block_on(async {
                tokio::time::timeout(Duration::from_secs(5), bridge.next_update()).await
            })
            .unwrap()
            .unwrap();
        match failed {
            BridgeUpdate::Failed(message) => {
                assert!(message.starts_with("Read failed:"), "{message}");
            }
            other => panic!("unexpected update: {other:?}"),
        }
        bridge.shutdown();
    }
}
