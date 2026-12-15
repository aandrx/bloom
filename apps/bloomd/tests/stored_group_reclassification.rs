//! Reproduction: a direct chat that an older sidecar stored as a group (by the
//! legacy participant-count rule) blocks the next startup refresh once the
//! sidecar classifies it correctly as direct. Synthetic identities only.

use bloom_secrets::SecretStoreError;
use bloomd::{
    engine::{Engine, EngineConfig},
    ipc::SubscriptionHub,
    readiness::Readiness,
    service::Service,
    store::{self, EncryptedStore},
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

/// One peer plus two of our own addresses, as the cloud listing reports a
/// direct chat for an account with an email and a phone handle.
const DIRECT_CHAT: &str = r#""guid":"iMessage;-;peer@example.invalid","title":null,"participants":["mailto:peer@example.invalid","mailto:me@example.invalid","tel:+15550000000"]"#;

/// A three-person group listing that omits our own address: two peers.
const GROUP_WITHOUT_SELF: &str = r#""guid":"iMessage;+;synthetic-group","title":null,"participants":["mailto:one@example.invalid","mailto:two@example.invalid"]"#;

fn fake_sidecar(dir: &Path, name: &str, is_group: bool) -> PathBuf {
    fake_sidecar_with(dir, name, DIRECT_CHAT, is_group)
}

fn fake_sidecar_with(dir: &Path, name: &str, chat: &str, is_group: bool) -> PathBuf {
    let path = dir.join(name);
    let script = format!(
        r#"#!/bin/sh
cat <<'FRAMES'
{{"version":1,"type":"ready","engine_version":"fake","handles":["mailto:me@example.invalid","tel:+15550000000"],"capabilities":{{"send":true,"history":false}}}}
FRAMES
while IFS= read -r line; do
  case "$line" in
    *'"type":"sync_conversations"'*)
      id=$(printf '%s' "$line" | sed -n 's/.*"request_id":\([0-9]*\).*/\1/p')
      printf '{{"version":1,"type":"conversation","sequence":1,"conversation":{{{chat},"is_group":{is_group}}}}}\n'
      printf '{{"version":1,"type":"sync_result","request_id":%s,"status":"complete","conversations":1}}\n' "$id"
      ;;
    *'"type":"shutdown"'*)
      printf '{{"version":1,"type":"shutdown_ack","request_id":1}}\n'
      exit 0
      ;;
  esac
done
"#
    );
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

/// Boot a daemon slice over the given store file, run the startup refresh,
/// shut down, and return the readiness snapshot.
async fn boot_and_refresh(
    private: &Path,
    sidecar: PathBuf,
) -> (bloom_ipc::ReadinessSnapshot, bloom_domain::ConversationKind) {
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
        store.clone(),
        bloomd::engine::engine_slot(engine),
        hub,
        readiness.clone(),
    ));
    // Same persistence path as the real daemon (main.rs).
    let persistence = tokio::spawn(service.clone().persist_events(events));
    supervisor.start().await.expect("engine starts");
    service.clone().run_sync_for_generation(1).await;
    let snapshot = readiness.snapshot();
    let report = supervisor
        .shutdown(Duration::from_secs(5))
        .await
        .expect("shutdown completes");
    assert!(!report.drain_incomplete);
    persistence.abort();
    let rows = store::list_conversations(&store.lock().unwrap()).unwrap();
    assert_eq!(rows.len(), 1, "one chat row, never a duplicate");
    (snapshot, rows[0].kind.clone())
}

#[tokio::test]
async fn legacy_group_row_then_corrected_direct_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("private");
    fs::create_dir(&private).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();

    // Boot 1: legacy count rule (3 listed addresses -> group).
    let legacy = fake_sidecar(dir.path(), "legacy.sh", true);
    let (first, first_kind) = boot_and_refresh(&private, legacy).await;
    assert_eq!(first_kind, bloom_domain::ConversationKind::Group);
    assert_eq!(first.phase, bloom_ipc::ReadinessPhase::Ready);
    assert_eq!(first.observed_records, 1);

    // Boot 2: corrected style-based classification (direct), same store.
    let corrected = fake_sidecar(dir.path(), "corrected.sh", false);
    let (second, second_kind) = boot_and_refresh(&private, corrected).await;
    eprintln!(
        "second boot: phase={:?} outcome={:?} error={:?} observed={} can_send={}",
        second.phase,
        second.outcome,
        second.bounded_error,
        second.observed_records,
        second.can_send
    );
    assert!(
        second.can_send,
        "a corrected direct classification must not block startup"
    );
    assert_eq!(second.observed_records, 1);
    assert_eq!(
        second_kind,
        bloom_domain::ConversationKind::Direct,
        "the same row is relabelled, not duplicated"
    );
}

/// The mirror case stays a conflict: a chat stored as direct that the listing
/// now reports as a group is rejected unchanged. As the only conflict it is
/// scoped: the account opens and just that chat is blocked. The daemon also logs the bounded conflict shape (visible with --nocapture).
#[tokio::test]
async fn stored_direct_then_group_listing_stays_a_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("private");
    fs::create_dir(&private).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();

    let direct = fake_sidecar(dir.path(), "direct.sh", false);
    let (first, first_kind) = boot_and_refresh(&private, direct).await;
    assert!(first.can_send);
    assert_eq!(first_kind, bloom_domain::ConversationKind::Direct);

    let group = fake_sidecar(dir.path(), "group.sh", true);
    let (second, second_kind) = boot_and_refresh(&private, group).await;
    assert!(
        second.can_send,
        "one scoped conflict leaves the account sendable"
    );
    assert_eq!(second.bounded_error, None);
    assert_eq!(
        second.blocked_conversations,
        vec![bloom_domain::ConversationId::new(
            bloom_domain::TransportId::new("openbubbles").unwrap(),
            "iMessage;-;peer@example.invalid",
        )
        .unwrap()],
        "the conflicting chat is the one blocked"
    );
    assert_eq!(
        second_kind,
        bloom_domain::ConversationKind::Direct,
        "the rejected row leaves the stored chat unchanged"
    );
}

/// The live shape: a three-person group listed without our own address was
/// stored as direct by the legacy count rule; the style-based listing now
/// reports it as a group. The same row is relabelled and startup opens.
#[tokio::test]
async fn legacy_direct_row_then_corrected_group_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("private");
    fs::create_dir(&private).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();

    let legacy = fake_sidecar_with(dir.path(), "legacy-group.sh", GROUP_WITHOUT_SELF, false);
    let (first, first_kind) = boot_and_refresh(&private, legacy).await;
    assert!(first.can_send);
    assert_eq!(first_kind, bloom_domain::ConversationKind::Direct);

    let corrected = fake_sidecar_with(dir.path(), "corrected-group.sh", GROUP_WITHOUT_SELF, true);
    let (second, second_kind) = boot_and_refresh(&private, corrected).await;
    assert!(
        second.can_send,
        "a corrected group classification must not block startup: {:?}",
        second.bounded_error
    );
    assert_eq!(second.observed_records, 1);
    assert_eq!(second_kind, bloom_domain::ConversationKind::Group);
}
