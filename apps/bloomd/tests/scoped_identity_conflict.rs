//! A small identity conflict blocks only the affected chat. The rest of the
//! account stays sendable, and sends that resolve to the blocked chat are
//! refused before the engine sees them. Synthetic identities only.

use bloom_domain::{ConversationId, MessagePart, OutgoingBody, TransportId};
use bloom_ipc::{ProtocolError, ReadinessPhase, MAX_BLOCKED_CONVERSATIONS};
use bloom_secrets::SecretStoreError;
use bloomd::{
    engine::{Engine, EngineConfig},
    ipc::{RequestHandler, SubscriptionHub},
    readiness::Readiness,
    service::Service,
    store::EncryptedStore,
    supervisor::Supervisor,
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc;

struct TestSecrets;
impl bloom_secrets::SecretStore for TestSecrets {
    fn get(&self, _key: &str) -> Result<Option<Vec<u8>>, SecretStoreError> {
        Ok(Some(vec![9u8; 32]))
    }
    fn set(&self, _key: &str, _value: &[u8]) -> Result<(), SecretStoreError> {
        Ok(())
    }
}

fn direct_chat(peer: &str, listed: &str) -> String {
    format!(
        r#"{{"guid":"iMessage;-;{peer}","title":null,"participants":["mailto:{listed}","mailto:me@example.invalid"],"is_group":false}}"#
    )
}

/// A sidecar that lists `chats` on every sync and confirms every send,
/// logging each send line to `<script>.send-log`.
fn fake_sidecar(dir: &Path, name: &str, chats: &[String]) -> PathBuf {
    let path = dir.join(name);
    let mut listing = String::new();
    for (index, chat) in chats.iter().enumerate() {
        listing.push_str(&format!(
            "      printf '%s\\n' '{{\"version\":1,\"type\":\"conversation\",\"sequence\":{},\"conversation\":{chat}}}'\n",
            index + 1
        ));
    }
    let script = format!(
        r#"#!/bin/sh
cat <<'FRAMES'
{{"version":1,"type":"ready","engine_version":"fake","handles":["mailto:me@example.invalid"],"capabilities":{{"send":true,"history":false}}}}
FRAMES
while IFS= read -r line; do
  case "$line" in
    *'"type":"sync_conversations"'*)
      id=$(printf '%s' "$line" | sed -n 's/.*"request_id":\([0-9]*\).*/\1/p')
{listing}      printf '{{"version":1,"type":"sync_result","request_id":%s,"status":"complete","conversations":{count}}}\n' "$id"
      ;;
    *'"type":"send"'*)
      printf '%s\n' "$line" >> "$0.send-log"
      id=$(printf '%s' "$line" | sed -n 's/.*"request_id":\([0-9]*\).*/\1/p')
      printf '{{"version":1,"type":"send_confirmation","request_id":%s,"message_id":"outbound-%s","accepted":true}}\n' "$id" "$id"
      ;;
    *'"type":"shutdown"'*)
      printf '{{"version":1,"type":"shutdown_ack","request_id":1}}\n'
      exit 0
      ;;
  esac
done
"#,
        count = chats.len()
    );
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

fn sends(script: &Path) -> usize {
    fs::read_to_string(script.with_extension("sh.send-log"))
        .map(|log| log.lines().count())
        .unwrap_or(0)
}

struct Daemon {
    service: Arc<Service>,
    readiness: Readiness,
    supervisor: Supervisor,
    persistence: tokio::task::JoinHandle<()>,
}

async fn boot(private: &Path, sidecar: PathBuf) -> Daemon {
    let store = EncryptedStore::open(private.join("store.db"), &TestSecrets).unwrap();
    let store = Arc::new(Mutex::new(store));
    let hub = SubscriptionHub::with_default_capacity();
    let readiness = Readiness::new_starting(hub.clone());
    let engine = Arc::new(Engine::new(EngineConfig {
        sync_chats: false,
        dart_executable: sidecar,
        script: PathBuf::from("ignored"),
        state_dir: private.to_path_buf(),
        library: PathBuf::from("ignored"),
    }));
    let (sink, events) = mpsc::channel(64);
    let mut supervisor = Supervisor::new(engine.clone(), sink);
    let service = Arc::new(Service::with_engine_slot_and_readiness(
        store,
        bloomd::engine::engine_slot(engine),
        hub,
        readiness.clone(),
    ));
    let persistence = tokio::spawn(service.clone().persist_events(events));
    supervisor.start().await.expect("engine starts");
    service.clone().run_sync_for_generation(1).await;
    Daemon {
        service,
        readiness,
        supervisor,
        persistence,
    }
}

async fn shutdown(mut daemon: Daemon) {
    let report = daemon
        .supervisor
        .shutdown(Duration::from_secs(5))
        .await
        .expect("shutdown completes");
    assert!(!report.drain_incomplete);
    daemon.persistence.abort();
}

fn private_dir(dir: &Path) -> PathBuf {
    let private = dir.join("private");
    fs::create_dir(&private).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
    private
}

fn chat_id(peer: &str) -> ConversationId {
    ConversationId::new(
        TransportId::new("openbubbles").unwrap(),
        format!("iMessage;-;{peer}"),
    )
    .unwrap()
}

fn text(body: &str) -> OutgoingBody {
    OutgoingBody {
        parts: vec![MessagePart::Text(body.to_owned())],
    }
}

#[tokio::test]
async fn a_different_recipient_blocks_only_that_chat() {
    let dir = tempfile::tempdir().unwrap();
    let private = private_dir(dir.path());
    let stable = direct_chat("stable@example.invalid", "stable@example.invalid");

    // Boot 1 stores both chats normally.
    let first = fake_sidecar(
        dir.path(),
        "first.sh",
        &[
            direct_chat("peer@example.invalid", "peer@example.invalid"),
            stable.clone(),
        ],
    );
    let daemon = boot(&private, first).await;
    assert!(daemon.readiness.can_send());
    shutdown(daemon).await;

    // Boot 2: the same chat ID now names a different peer.
    let second = fake_sidecar(
        dir.path(),
        "second.sh",
        &[
            direct_chat("peer@example.invalid", "other@example.invalid"),
            stable,
        ],
    );
    let daemon = boot(&private, second.clone()).await;
    let snapshot = daemon.readiness.snapshot();
    assert_eq!(snapshot.phase, ReadinessPhase::Ready);
    assert!(snapshot.can_send, "the rest of the account stays sendable");
    assert_eq!(snapshot.bounded_error, None);
    assert_eq!(
        snapshot.observed_records, 1,
        "only persisted rows are claimed"
    );
    assert_eq!(
        snapshot.blocked_conversations,
        vec![chat_id("peer@example.invalid")]
    );

    let service = &daemon.service;
    service
        .send(chat_id("stable@example.invalid"), text("synthetic hello"))
        .await
        .expect("an unaffected chat sends");
    assert_eq!(sends(&second), 1);

    assert_eq!(
        service
            .send(chat_id("peer@example.invalid"), text("synthetic blocked"))
            .await,
        Err(ProtocolError::ConversationBlocked)
    );
    assert_eq!(
        service
            .send_attachment(
                chat_id("peer@example.invalid"),
                "/nonexistent/synthetic".to_owned()
            )
            .await,
        Err(ProtocolError::ConversationBlocked),
        "refused before the path is even checked"
    );
    assert_eq!(
        service
            .start_conversation("peer@example.invalid".to_owned(), text("synthetic new"))
            .await,
        Err(ProtocolError::ConversationBlocked),
        "an address resolving to the blocked chat is refused"
    );
    assert_eq!(sends(&second), 1, "the engine never saw a blocked send");
    shutdown(daemon).await;

    // A later listing without the conflict clears the block.
    let third = fake_sidecar(
        dir.path(),
        "third.sh",
        &[direct_chat(
            "stable@example.invalid",
            "stable@example.invalid",
        )],
    );
    let daemon = boot(&private, third).await;
    assert!(daemon.readiness.snapshot().blocked_conversations.is_empty());
    shutdown(daemon).await;
}

#[tokio::test]
async fn too_many_conflicts_keep_the_global_gate_closed() {
    let dir = tempfile::tempdir().unwrap();
    let private = private_dir(dir.path());
    let count = MAX_BLOCKED_CONVERSATIONS + 1;
    let peers = (0..count)
        .map(|index| format!("peer{index}@example.invalid"))
        .collect::<Vec<_>>();

    let first = fake_sidecar(
        dir.path(),
        "first.sh",
        &peers
            .iter()
            .map(|peer| direct_chat(peer, peer))
            .collect::<Vec<_>>(),
    );
    shutdown(boot(&private, first).await).await;

    let second = fake_sidecar(
        dir.path(),
        "second.sh",
        &peers
            .iter()
            .map(|peer| direct_chat(peer, "other@example.invalid"))
            .collect::<Vec<_>>(),
    );
    let daemon = boot(&private, second).await;
    let snapshot = daemon.readiness.snapshot();
    assert!(!snapshot.can_send, "over the bound, nothing is sendable");
    assert_eq!(snapshot.phase, ReadinessPhase::Limited);
    assert_eq!(
        snapshot.bounded_error,
        Some(bloom_ipc::ReadinessError::IdentityConflict)
    );
    assert!(snapshot.blocked_conversations.is_empty());
    shutdown(daemon).await;
}
