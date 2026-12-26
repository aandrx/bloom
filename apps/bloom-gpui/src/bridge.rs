//! Tokio worker thread and channel bridge for the GPUI client.
//!
//! All socket work runs on a dedicated background thread with its own Tokio
//! runtime. The UI only exchanges plain messages over channels; it never
//! blocks on IPC and never needs a window to exercise this module in tests.

use bloom_client::daemon::{self, ConnectionState, Snapshot, SnapshotRequest};
use bloom_client::outbox::SendFailure;
use bloom_domain::{
    Conversation, ConversationId, Message, MessageId, MessagePart, OutgoingBody, SessionState,
};
use bloom_ipc::client::BloomClient;
use bloom_ipc::{EventKind, ReadinessSnapshot};
use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use futures::StreamExt;
use std::path::PathBuf;
use std::thread::JoinHandle;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeCommand {
    Select(ConversationId),
    Send {
        attempt: u64,
        conversation: ConversationId,
        body: String,
    },
    StartConversation {
        attempt: u64,
        address: String,
        body: String,
    },
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeUpdate {
    Connection(ConnectionState),
    Readiness(ReadinessSnapshot),
    Session(SessionState),
    Snapshot(Snapshot),
    Conversations(Vec<Conversation>),
    Message {
        conversation_id: ConversationId,
        message: Message,
    },
    SendFinished {
        attempt: u64,
        conversation: ConversationId,
        result: Result<MessageId, SendFailure>,
    },
    StartFinished {
        attempt: u64,
        address: String,
        result: Result<MessageId, SendFailure>,
        resolved: Option<(ConversationId, Snapshot)>,
    },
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

    pub fn send(&self, attempt: u64, conversation: ConversationId, body: String) -> bool {
        self.commands
            .unbounded_send(BridgeCommand::Send {
                attempt,
                conversation,
                body,
            })
            .is_ok()
    }

    pub fn start_conversation(&self, attempt: u64, address: String, body: String) -> bool {
        self.commands
            .unbounded_send(BridgeCommand::StartConversation {
                attempt,
                address,
                body,
            })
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
        let initial = match daemon::snapshot(&client, SnapshotRequest::default()).await {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let _ =
                    updates.unbounded_send(BridgeUpdate::Failed(format!("Read failed: {error}")));
                let _ =
                    updates.unbounded_send(BridgeUpdate::Connection(ConnectionState::Disconnected));
                return;
            }
        };
        match client.readiness().await {
            Ok(readiness) => {
                let _ = updates.unbounded_send(BridgeUpdate::Readiness(readiness));
            }
            Err(error) => {
                let _ = updates
                    .unbounded_send(BridgeUpdate::Failed(format!("Readiness failed: {error}")));
            }
        }
        let _ = updates.unbounded_send(BridgeUpdate::Connection(ConnectionState::Connected));
        let _ = updates.unbounded_send(BridgeUpdate::Snapshot(initial));

        // A refused subscription is not a usable window: with no live events the
        // view would never learn about arrivals, session changes or readiness
        // updates, yet it would keep offering sends against stale state. Report
        // the failure and mark the connection down, which closes the send gate.
        // Snapshot reads still work, so the command loop keeps serving.
        let subscribed = match client.subscribe().await {
            Ok(stream) => Some(stream),
            Err(error) => {
                let _ = updates.unbounded_send(BridgeUpdate::Failed(format!(
                    "Live updates unavailable: {error}"
                )));
                let _ =
                    updates.unbounded_send(BridgeUpdate::Connection(ConnectionState::Disconnected));
                None
            }
        };
        if let Some(mut stream) = subscribed {
            let event_updates = updates.clone();
            let (refresh_tx, mut refresh_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
            let refresh_client = client.clone();
            let refresh_updates = updates.clone();
            // Conversation-list refreshes run off the event loop so a slow list
            // read never delays Message/Readiness/Session delivery. The worker
            // is single-flight and coalesces bursts while a fetch is in flight,
            // keeping refresh results ordered.
            tokio::spawn(async move {
                while refresh_rx.recv().await.is_some() {
                    while refresh_rx.try_recv().is_ok() {}
                    let update = match daemon::conversations(&refresh_client).await {
                        Ok(conversations) => BridgeUpdate::Conversations(conversations),
                        Err(error) => BridgeUpdate::Failed(format!(
                            "Conversation list refresh failed: {error}"
                        )),
                    };
                    if refresh_updates.unbounded_send(update).is_err() {
                        break;
                    }
                }
            });
            tokio::spawn(async move {
                while let Ok(event) = stream.next().await {
                    let update = match event.event {
                        EventKind::Message {
                            conversation_id,
                            message,
                            ..
                        } => BridgeUpdate::Message {
                            conversation_id,
                            message,
                        },
                        EventKind::ConversationsChanged => {
                            let _ = refresh_tx.send(());
                            continue;
                        }
                        EventKind::Session { state } => BridgeUpdate::Session(state),
                        EventKind::Readiness { snapshot } => BridgeUpdate::Readiness(snapshot),
                        _ => continue,
                    };
                    if event_updates.unbounded_send(update).is_err() {
                        break;
                    }
                }
            });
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
                BridgeCommand::Send {
                    attempt,
                    conversation,
                    body,
                } => {
                    let send_client = client.clone();
                    let send_updates = updates.clone();
                    tokio::spawn(async move {
                        let result = send_client
                            .send(
                                conversation.clone(),
                                OutgoingBody {
                                    parts: vec![MessagePart::Text(body)],
                                },
                            )
                            .await
                            .map_err(SendFailure::from);
                        let _ = send_updates.unbounded_send(BridgeUpdate::SendFinished {
                            attempt,
                            conversation,
                            result,
                        });
                    });
                }
                BridgeCommand::StartConversation {
                    attempt,
                    address,
                    body,
                } => {
                    let start_client = client.clone();
                    let start_updates = updates.clone();
                    tokio::spawn(async move {
                        let result = start_client
                            .start_conversation(
                                address.clone(),
                                OutgoingBody {
                                    parts: vec![MessagePart::Text(body)],
                                },
                            )
                            .await;
                        match result {
                            Ok(message_id) => {
                                let resolved = resolve_started_conversation(
                                    &start_client,
                                    &address,
                                    &message_id,
                                )
                                .await;
                                let _ = start_updates.unbounded_send(BridgeUpdate::StartFinished {
                                    attempt,
                                    address,
                                    result: Ok(message_id),
                                    resolved,
                                });
                            }
                            Err(error) => {
                                let _ = start_updates.unbounded_send(BridgeUpdate::StartFinished {
                                    attempt,
                                    address,
                                    result: Err(SendFailure::from(error)),
                                    resolved: None,
                                });
                            }
                        }
                    });
                }
                BridgeCommand::Shutdown => break,
            }
        }
    });
}

fn normalize_address_key(value: &str) -> String {
    let mut trimmed = value.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("mailto:") {
        trimmed = &trimmed[7..];
    } else if lower.starts_with("tel:") {
        trimmed = &trimmed[4..];
    }
    let trimmed = trimmed.trim();
    if trimmed.contains('@') {
        return trimmed.to_ascii_lowercase();
    }
    let digits: String = trimmed
        .chars()
        .filter(|character| character.is_ascii_digit())
        .collect();
    if digits.len() >= 7 {
        format!("+{digits}")
    } else {
        trimmed.to_ascii_lowercase()
    }
}

fn conversation_matches_address(conversation: &Conversation, address: &str) -> bool {
    let key = normalize_address_key(address);
    if key.is_empty() {
        return false;
    }
    if normalize_address_key(conversation.id.value()) == key {
        return true;
    }
    if conversation
        .aliases
        .iter()
        .any(|alias| normalize_address_key(alias.value()) == key)
    {
        return true;
    }
    conversation
        .participants
        .iter()
        .filter(|participant| !participant.is_me)
        .any(|participant| normalize_address_key(participant.handle.value()) == key)
}

/// Resolve the conversation created or reused by `start_conversation` without
/// inventing an id format. The address narrows the candidate list; the returned
/// message id confirms the exact conversation in its latest history. A fresh
/// snapshot then carries the authoritative list, preview and transcript.
async fn resolve_started_conversation(
    client: &BloomClient,
    address: &str,
    message_id: &MessageId,
) -> Option<(ConversationId, Snapshot)> {
    let conversations = client.list_conversations().await.ok()?;
    let mut target = None;
    for conversation in conversations
        .iter()
        .filter(|conversation| conversation_matches_address(conversation, address))
    {
        let Ok(history) = client
            .history(conversation.id.clone(), daemon::HISTORY_LIMIT)
            .await
        else {
            continue;
        };
        if history.iter().any(|message| message.id() == message_id) {
            target = Some(conversation.id.clone());
            break;
        }
    }
    let target = target?;
    let snapshot = daemon::snapshot(client, Some(target.clone()).into())
        .await
        .ok()?;
    Some((target, snapshot))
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
