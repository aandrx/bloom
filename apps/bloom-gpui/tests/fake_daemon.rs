//! Synthetic read-only integration tests against scripts/stateful-fake-daemon.py.
//!
//! Each test owns a temporary directory with its own socket and store and
//! spawns the Python fixture daemon only for the duration of the test.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use bloom_client::outbox::SendPhase;
use bloom_domain::{
    Conversation, ConversationId, ConversationKind, DeliveryState, Handle, HandleKind, Message,
    MessageId, MessagePart, Participant, SessionState, TransportId,
};
use bloom_gpui::bridge::{Bridge, BridgeUpdate};
use bloom_gpui::model::ClientModel;
use bloom_gpui::send::{PREPARING_REFUSAL, READ_ONLY_REFUSAL, RECOVERED_NOTICE, WAIT_FOR_SEND};
use bloom_gpui::state::ClientState;

const TIMEOUT: Duration = Duration::from_secs(5);

fn transport() -> TransportId {
    TransportId::new("openbubbles").unwrap()
}

fn handle(value: &str) -> Handle {
    Handle::new(HandleKind::Email, value).unwrap()
}

fn conversation(value: &str, title: &str, last_message_at: i64) -> Conversation {
    Conversation {
        id: ConversationId::new(transport(), value).unwrap(),
        remote_id: format!("iMessage;-;{value}"),
        kind: ConversationKind::Direct,
        title: Some(title.to_string()),
        participants: vec![
            Participant {
                handle: handle("me@example.invalid"),
                display_name: None,
                is_me: true,
            },
            Participant {
                handle: handle(value),
                display_name: Some(title.to_string()),
                is_me: false,
            },
        ],
        created_at: 1_700_000_000_000,
        last_message_at: Some(last_message_at),
        aliases: Vec::new(),
        preview: Some(format!("synthetic preview: {title}")),
    }
}

fn message(
    conversation: &Conversation,
    value: &str,
    from_me: bool,
    text: &str,
    created_at: i64,
) -> Message {
    Message::new(
        MessageId::new(transport(), value).unwrap(),
        conversation.id.clone(),
        None,
        if from_me {
            handle("me@example.invalid")
        } else {
            handle(conversation.id.value())
        },
        vec![MessagePart::Text(text.to_string())],
        created_at,
        Some(created_at),
        DeliveryState::Delivered,
        from_me,
        None,
        Vec::new(),
        None,
    )
    .unwrap()
}

struct FakeDaemon {
    child: Child,
}

impl FakeDaemon {
    fn start(socket: &Path, store: &Path) -> Self {
        Self::start_with_args(socket, store, &[])
    }

    fn start_with_args(socket: &Path, store: &Path, extra: &[&str]) -> Self {
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/stateful-fake-daemon.py");
        let child = Command::new("python3")
            .arg(script)
            .arg("--socket")
            .arg(socket)
            .arg("--store")
            .arg(store)
            .args(extra)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("failed to spawn synthetic fake daemon");
        let mut daemon = Self { child };
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            if let Some(status) = daemon.child.try_wait().expect("failed to poll fake daemon") {
                panic!("synthetic fake daemon exited early with {status}");
            }
            if socket.exists() && UnixStream::connect(socket).is_ok() {
                return daemon;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("synthetic fake daemon did not open its socket in time");
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

async fn wait_for_model(
    bridge: &mut Bridge,
    model: &mut ClientModel,
    done: impl Fn(&ClientModel) -> bool,
) {
    let deadline = Instant::now() + TIMEOUT;
    while !done(model) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for bridge update");
        let update = tokio::time::timeout(remaining, bridge.next_update())
            .await
            .expect("timed out waiting for bridge update")
            .expect("bridge closed before reaching expected model state");
        if let BridgeUpdate::Failed(message) = &update {
            panic!("bridge reported failure: {message}");
        }
        model.apply_update(update);
    }
}

async fn wait_for_state(
    bridge: &mut Bridge,
    state: &mut ClientState,
    done: impl Fn(&ClientState) -> bool,
) {
    let deadline = Instant::now() + TIMEOUT;
    while !done(state) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for bridge update");
        let update = tokio::time::timeout(remaining, bridge.next_update())
            .await
            .expect("timed out waiting for bridge update")
            .expect("bridge closed before reaching expected state");
        if let BridgeUpdate::Failed(message) = &update {
            panic!("bridge reported failure: {message}");
        }
        state.apply_update(update);
    }
}

fn seeded_pair(
    dir: &tempfile::TempDir,
) -> (PathBuf, PathBuf, ConversationId, ConversationId, Vec<u8>) {
    let socket = dir.path().join("ipc.sock");
    let store = dir.path().join("store.json");
    let alice = conversation("alice@example.invalid", "Alice", 1_700_000_060_000);
    let bob = conversation("bob@example.invalid", "Bob", 1_700_000_120_000);
    let alice_id = alice.id.clone();
    let bob_id = bob.id.clone();
    let initial_bytes = serde_json::to_vec(&synthetic_store(&alice, &bob)).unwrap();
    std::fs::write(&store, &initial_bytes).unwrap();
    (socket, store, alice_id, bob_id, initial_bytes)
}

fn stored_messages(store: &Path) -> Vec<serde_json::Value> {
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(store).unwrap()).unwrap();
    value["messages"].as_array().cloned().unwrap_or_default()
}

fn synthetic_store(alice: &Conversation, bob: &Conversation) -> serde_json::Value {
    let alice_message = message(
        alice,
        "synthetic-alice-message",
        false,
        "Synthetic transcript body for Alice",
        1_700_000_060_000,
    );
    let bob_message = message(
        bob,
        "synthetic-bob-message",
        true,
        "Synthetic transcript body for Bob",
        1_700_000_120_000,
    );
    serde_json::json!({
        "conversations": [
            serde_json::to_value(alice).unwrap(),
            serde_json::to_value(bob).unwrap(),
        ],
        "messages": [
            serde_json::to_value(alice_message).unwrap(),
            serde_json::to_value(bob_message).unwrap(),
        ],
        "drafts": [],
    })
}

#[test]
fn bridge_loads_conversation_list_and_selected_transcript_from_synthetic_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let socket: PathBuf = dir.path().join("ipc.sock");
    let store = dir.path().join("store.json");
    let alice = conversation("alice@example.invalid", "Alice", 1_700_000_060_000);
    let bob = conversation("bob@example.invalid", "Bob", 1_700_000_120_000);
    let alice_id = alice.id.clone();
    let bob_id = bob.id.clone();
    let initial_store = synthetic_store(&alice, &bob);
    let initial_bytes = serde_json::to_vec(&initial_store).unwrap();
    std::fs::write(&store, &initial_bytes).unwrap();

    let _daemon = FakeDaemon::start(&socket, &store);
    let mut bridge = Bridge::spawn(socket);
    let mut model = ClientModel::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    runtime.block_on(async {
        wait_for_model(&mut bridge, &mut model, |model| {
            !model.loading && !model.transcript.is_empty()
        })
        .await;
        assert_eq!(model.conversations.len(), 2);
        assert_eq!(model.conversations[0].id, alice_id);
        assert_eq!(model.conversations[0].title, "Alice");
        assert_eq!(model.conversations[1].id, bob_id);
        assert_eq!(model.conversations[1].title, "Bob");
        assert_eq!(model.selected, Some(alice_id.clone()));
        assert_eq!(model.visible_title.as_deref(), Some("Alice"));
        assert_eq!(model.transcript.len(), 1);
        assert_eq!(model.transcript[0].sender, "Alice");
        assert_eq!(
            model.transcript[0].body,
            "Synthetic transcript body for Alice"
        );
        assert!(!model.transcript[0].outgoing);

        assert!(model.begin_select(bob_id.clone()));
        assert!(model.transcript.is_empty());
        assert!(model.loading);
        assert!(bridge.select(bob_id.clone()));
        wait_for_model(&mut bridge, &mut model, |model| {
            !model.loading && !model.transcript.is_empty()
        })
        .await;
        assert_eq!(model.selected, Some(bob_id.clone()));
        assert_eq!(model.visible_title.as_deref(), Some("Bob"));
        assert_eq!(model.transcript.len(), 1);
        assert_eq!(model.transcript[0].sender, "You");
        assert_eq!(
            model.transcript[0].body,
            "Synthetic transcript body for Bob"
        );
        assert!(model.transcript[0].outgoing);
    });

    bridge.shutdown();
    assert_eq!(
        std::fs::read(&store).unwrap(),
        initial_bytes,
        "read-only client must not mutate the fixture store"
    );
}

#[test]
fn send_persists_exact_body_clears_parked_draft_and_shows_sent_feedback() {
    let dir = tempfile::tempdir().unwrap();
    let (socket, store, alice_id, _bob_id, _initial_bytes) = seeded_pair(&dir);
    let _daemon = FakeDaemon::start(&socket, &store);
    let mut bridge = Bridge::spawn(socket);
    let mut state = ClientState::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let body = "  Exact synthetic outbound body\nsecond line  ";

    runtime.block_on(async {
        wait_for_state(&mut bridge, &mut state, |state| {
            !state.model.loading
                && !state.model.transcript.is_empty()
                && state.send.outbound_allowed()
        })
        .await;
        assert_eq!(state.model.selected, Some(alice_id.clone()));
        state.send.set_active_draft(body.to_string());
        let request = state.send.submit().expect("send should be accepted");
        assert_eq!(request.attempt, 1);
        assert_eq!(request.conversation, alice_id);
        assert_eq!(request.body, body);
        assert_eq!(state.send.active_draft(), "");
        assert_eq!(
            state
                .send
                .outbox()
                .parked_send()
                .map(|parked| parked.saved.text.as_str()),
            Some(body)
        );
        assert!(bridge.send(request.attempt, request.conversation, request.body));

        wait_for_state(&mut bridge, &mut state, |state| {
            state
                .model
                .transcript
                .iter()
                .any(|message| message.outgoing && message.body == body)
                && state
                    .send
                    .visible_feedback()
                    .is_some_and(|feedback| feedback.phase == SendPhase::Sent)
        })
        .await;
        assert_eq!(state.send.active_draft(), "");
        assert!(state.send.outbox().parked_send().is_none());
        assert!(state.send.error().is_none());
    });

    bridge.shutdown();
    let messages = stored_messages(&store);
    assert_eq!(messages.len(), 3, "one synthetic message was appended");
    let sent = messages.last().expect("sent message");
    assert_eq!(
        sent["conversation_id"],
        serde_json::to_value(&alice_id).unwrap()
    );
    assert_eq!(sent["parts"][0]["value"], body);
}

#[test]
fn second_send_while_in_flight_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (socket, store, alice_id, _bob_id, _initial_bytes) = seeded_pair(&dir);
    let _daemon = FakeDaemon::start_with_args(&socket, &store, &["--delay", "0.5"]);
    let mut bridge = Bridge::spawn(socket);
    let mut state = ClientState::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let first_body = "first delayed synthetic body";
    let refused_body = "second synthetic body while in flight";

    runtime.block_on(async {
        wait_for_state(&mut bridge, &mut state, |state| {
            !state.model.loading
                && !state.model.transcript.is_empty()
                && state.send.outbound_allowed()
        })
        .await;
        state.send.set_active_draft(first_body.to_string());
        let first = state.send.submit().expect("first send accepted");
        assert!(bridge.send(first.attempt, first.conversation, first.body));

        state.send.set_active_draft(refused_body.to_string());
        assert!(state.send.submit().is_none());
        assert_eq!(state.send.error(), Some(WAIT_FOR_SEND));
        assert_eq!(state.send.active_draft(), refused_body);
        assert_eq!(state.send.pending_send_attempt(), Some(first.attempt));

        wait_for_state(&mut bridge, &mut state, |state| {
            state
                .model
                .transcript
                .iter()
                .any(|message| message.outgoing && message.body == first_body)
                && state
                    .send
                    .visible_feedback()
                    .is_some_and(|feedback| feedback.phase == SendPhase::Sent)
        })
        .await;
        assert_eq!(state.send.active_draft(), refused_body);
    });

    bridge.shutdown();
    let messages = stored_messages(&store);
    assert_eq!(messages.len(), 3, "only the first message was sent");
    let sent = messages.last().expect("sent message");
    assert_eq!(
        sent["conversation_id"],
        serde_json::to_value(&alice_id).unwrap()
    );
    assert_eq!(sent["parts"][0]["value"], first_body);
}

#[test]
fn rejected_first_send_restores_draft_without_auto_retry_then_explicit_retry_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let (socket, store, alice_id, _bob_id, initial_bytes) = seeded_pair(&dir);
    let _daemon = FakeDaemon::start_with_args(&socket, &store, &["--reject-first-send"]);
    let mut bridge = Bridge::spawn(socket);
    let mut state = ClientState::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let body = "retry synthetic body";

    runtime.block_on(async {
        wait_for_state(&mut bridge, &mut state, |state| {
            !state.model.loading
                && !state.model.transcript.is_empty()
                && state.send.outbound_allowed()
        })
        .await;
        state.send.set_active_draft(body.to_string());
        let first = state.send.submit().expect("first attempt accepted");
        assert_eq!(first.attempt, 1);
        assert!(bridge.send(first.attempt, first.conversation, first.body));

        wait_for_state(&mut bridge, &mut state, |state| {
            state.send.pending_send_attempt().is_none()
                && state.send.error().is_some()
                && state.send.draft(&alice_id) == body
        })
        .await;
        assert_eq!(state.send.notice(), Some(RECOVERED_NOTICE));
        assert!(state.send.deferred_front().is_none());
        assert!(state.send.outbox().parked_send().is_none());
        assert_eq!(
            state.send.error(),
            Some("Bloom rejected the request. The message was not sent.")
        );

        // No automatic retry: the fixture store is still byte-for-byte unchanged.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(std::fs::read(&store).unwrap(), initial_bytes);

        let retry = state.send.submit().expect("explicit retry accepted");
        assert_eq!(retry.attempt, 2);
        assert_eq!(retry.conversation, alice_id);
        assert_eq!(retry.body, body);
        assert!(bridge.send(retry.attempt, retry.conversation, retry.body));
        wait_for_state(&mut bridge, &mut state, |state| {
            state
                .model
                .transcript
                .iter()
                .any(|message| message.outgoing && message.body == body)
                && state
                    .send
                    .visible_feedback()
                    .is_some_and(|feedback| feedback.phase == SendPhase::Sent)
        })
        .await;
        assert_eq!(state.send.active_draft(), "");
        assert!(state.send.outbox().parked_send().is_none());
    });

    bridge.shutdown();
    let messages = stored_messages(&store);
    assert_eq!(messages.len(), 3, "exactly one retry message was appended");
    let sent = messages.last().expect("sent message");
    assert_eq!(
        sent["conversation_id"],
        serde_json::to_value(&alice_id).unwrap()
    );
    assert_eq!(sent["parts"][0]["value"], body);
}

#[test]
fn startup_identity_conflict_refuses_before_ipc_and_leaves_store_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let (socket, store, _alice_id, _bob_id, initial_bytes) = seeded_pair(&dir);
    let _daemon = FakeDaemon::start_with_args(&socket, &store, &["--startup-identity-conflict"]);
    let mut bridge = Bridge::spawn(socket);
    let mut state = ClientState::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    runtime.block_on(async {
        wait_for_state(&mut bridge, &mut state, |state| {
            !state.model.loading && state.send.readiness().is_some()
        })
        .await;
        assert!(state.send.read_only());
        assert!(!state.send.outbound_allowed());
        let selected = state.model.selected.clone().expect("selected chat");
        state
            .send
            .set_active_draft("blocked synthetic body".to_string());
        assert!(state.send.submit().is_none());
        assert_eq!(state.send.notice(), Some(READ_ONLY_REFUSAL));
        assert_eq!(state.send.draft(&selected), "blocked synthetic body");
        assert!(state.send.pending_send_attempt().is_none());
        assert!(state.send.outbox().parked_send().is_none());
    });

    bridge.shutdown();
    assert_eq!(std::fs::read(&store).unwrap(), initial_bytes);
    assert_eq!(stored_messages(&store).len(), 2);
}

#[test]
fn blocked_session_event_refuses_send_while_ready() {
    let dir = tempfile::tempdir().unwrap();
    let (socket, store, _alice_id, _bob_id, initial_bytes) = seeded_pair(&dir);
    let _daemon = FakeDaemon::start_with_args(&socket, &store, &["--session-state", "blocked"]);
    let mut bridge = Bridge::spawn(socket);
    let mut state = ClientState::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    runtime.block_on(async {
        wait_for_state(&mut bridge, &mut state, |state| {
            !state.model.loading
                && state.send.session() == Some(SessionState::Blocked)
                && state.send.readiness().is_some()
        })
        .await;
        assert!(!state.send.outbound_allowed());
        let selected = state.model.selected.clone().expect("selected chat");
        state
            .send
            .set_active_draft("session blocked synthetic body".to_string());
        assert!(state.send.submit().is_none());
        assert_eq!(state.send.notice(), Some(PREPARING_REFUSAL));
        assert_eq!(
            state.send.draft(&selected),
            "session blocked synthetic body"
        );
        assert!(state.send.pending_send_attempt().is_none());
    });

    bridge.shutdown();
    assert_eq!(std::fs::read(&store).unwrap(), initial_bytes);
}
