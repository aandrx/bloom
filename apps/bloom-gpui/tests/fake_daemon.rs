//! Synthetic read-only integration tests against scripts/stateful-fake-daemon.py.
//!
//! Each test owns a temporary directory with its own socket and store and
//! spawns the Python fixture daemon only for the duration of the test.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use bloom_domain::{
    Conversation, ConversationId, ConversationKind, DeliveryState, Handle, HandleKind, Message,
    MessageId, MessagePart, Participant, TransportId,
};
use bloom_gpui::bridge::{Bridge, BridgeUpdate};
use bloom_gpui::model::ClientModel;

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
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/stateful-fake-daemon.py");
        let child = Command::new("python3")
            .arg(script)
            .arg("--socket")
            .arg(socket)
            .arg("--store")
            .arg(store)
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
