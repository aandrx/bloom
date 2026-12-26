//! SIGTERM shutdown probe against a synthetic engine sidecar.
//!
//! The parent test starts this test executable as a daemon worker, waits for the
//! worker's real IPC readiness, sends SIGTERM to that process, and inspects the
//! isolated store and fake child afterwards. No keychain, live account, network,
//! or inherited home/environment is involved.

use super::*;
use bloom_ipc::{client::BloomClient, ReadinessPhase};
use bloom_secrets::{SecretStore, SecretStoreError};
use bloomd::{
    engine::EngineConfig,
    signals::TerminationSignals,
    store::{self, EncryptedStore},
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::process::Command;

const CHILD_ENV: &str = "BLOOMD_SIGTERM_CHILD";
const ROOT_ENV: &str = "BLOOMD_SIGTERM_ROOT";
const SOCKET_ENV: &str = "BLOOMD_SIGTERM_SOCKET";
const STORE_ENV: &str = "BLOOMD_SIGTERM_STORE";
const FAKE_ENV: &str = "BLOOMD_SIGTERM_FAKE";
const FAKE_PID_ENV: &str = "BLOOMD_SIGTERM_FAKE_PID";
const PAUSE_KEY_LOOKUP_ENV: &str = "BLOOMD_SIGTERM_PAUSE_KEY_LOOKUP";
const FIXTURE_KEY: [u8; 32] = [0x5a; 32];

const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
const EXIT_TIMEOUT: Duration = Duration::from_secs(25);

/// Deterministic key, with an optional barrier in the worker's startup lookup.
#[derive(Default)]
struct FixtureSecrets {
    pause_key_lookup: Option<PathBuf>,
}

impl SecretStore for FixtureSecrets {
    fn get(&self, _key: &str) -> Result<Option<Vec<u8>>, SecretStoreError> {
        if let Some(root) = &self.pause_key_lookup {
            fs::write(root.join("key-lookup-started"), [])
                .map_err(|_| SecretStoreError::BackendUnavailable)?;
            let deadline = Instant::now() + STARTUP_TIMEOUT;
            while !root.join("resume-key-lookup").exists() {
                if Instant::now() >= deadline {
                    return Err(SecretStoreError::BackendUnavailable);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(Some(FIXTURE_KEY.to_vec()))
    }

    fn set(&self, _key: &str, _value: &[u8]) -> Result<(), SecretStoreError> {
        Ok(())
    }
}

fn child_path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is required")))
}

/// Child-process body. The parent sets [`CHILD_ENV`], so a normal test run skips it.
#[tokio::test]
async fn sigterm_child_worker() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let root = child_path(ROOT_ENV);
    let config = DaemonConfig {
        socket_path: child_path(SOCKET_ENV),
        store_path: child_path(STORE_ENV),
        engine: EngineConfig {
            sync_chats: false,
            dart_executable: child_path(FAKE_ENV),
            script: PathBuf::new(),
            state_dir: root.join("engine-state"),
            library: PathBuf::new(),
        },
    };
    // This is the same normal-run body as production, including its real signal
    // handling; only the configuration and secret source are synthetic.
    let secrets = FixtureSecrets {
        pause_key_lookup: std::env::var_os(PAUSE_KEY_LOOKUP_ENV).map(PathBuf::from),
    };
    let code = run_daemon(config, &secrets).await;
    assert_eq!(
        code,
        ExitCode::SUCCESS,
        "daemon must shut down cleanly after SIGTERM"
    );
}

fn write_fake_sidecar(path: &Path) -> std::io::Result<()> {
    let script = r#"#!/bin/sh
# Synthetic sidecar fixture: speaks the stdio protocol and nothing else.
printf '%s\n' "$$" > "$BLOOMD_SIGTERM_FAKE_PID"
printf '%s\n' '{"version":1,"type":"ready","engine_version":"synthetic-fixture","handles":["mailto:me@example.invalid"],"capabilities":{"send":true,"history":false,"recipient_lists":true}}'
printf '%s\n' '{"version":1,"type":"session_state","state":"active"}'
while IFS= read -r line; do
  case "$line" in
    *'"type":"sync_conversations"'*)
      id=$(printf '%s' "$line" | sed -n 's/.*"request_id":\([0-9]*\).*/\1/p')
      printf '{"version":1,"type":"sync_result","request_id":%s,"status":"complete","conversations":0}\n' "$id"
      ;;
    *'"type":"shutdown"'*)
      id=$(printf '%s' "$line" | sed -n 's/.*"request_id":\([0-9]*\).*/\1/p')
      printf '%s\n' '{"version":1,"type":"inbound_message","sequence":1,"payload":{"variant":"iMessage","complete":true,"inst":{"id":"shutdown-synthetic-final","sender":"tel:+15550000001","conversation":{"participants":["tel:+15550000001","mailto:me@example.invalid"],"cv_name":null,"sender_guid":"iMessage;-;+15550000001","after_guid":null},"message":{"type":"normal","complete":true,"value":{"parts":[{"idx":0,"part":{"type":"text","text":"synthetic shutdown final"}}],"service":{"type":"iMessage","complete":true}}},"sent_timestamp_ms":1700000000000,"send_delivered":false,"verification_failed":false}}}'
      printf '{"version":1,"type":"shutdown_ack","request_id":%s}\n' "$id"
      exit 0
      ;;
  esac
done
"#;
    fs::write(path, script)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
}

fn process_exists(pid: u32) -> bool {
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

/// A termination signal delivered while another select branch wins must stay
/// queued for the reused receiver.
///
/// This is the serve-loop shape: the signal wait is dropped when a successful
/// accept is handled. Recreating the signal streams per iteration loses the
/// notification, and the daemon would never observe the SIGTERM it was sent.
#[cfg(unix)]
#[tokio::test]
async fn queued_termination_signal_survives_a_losing_select_branch() {
    let mut signals = TerminationSignals::install().expect("install termination signals");
    for (number, expected) in [(libc::SIGTERM, "SIGTERM"), (libc::SIGINT, "SIGINT")] {
        use tokio::signal::unix::{signal, SignalKind};
        let mut witness = signal(SignalKind::from_raw(number)).expect("install witness");
        // The ready branch stands in for a completed accept, dropping the wait
        // future. The witness proves dispatch before the next iteration polls.
        tokio::select! {
            _ = std::future::ready(()) => {
                if unsafe { libc::kill(libc::getpid(), number) } != 0 {
                    panic!("sending signal {number} to the test process failed");
                }
                tokio::time::timeout(Duration::from_secs(5), witness.recv())
                    .await
                    .expect("runtime must dispatch the signal")
                    .expect("witness stream must remain open");
            }
            signal = signals.recv() => panic!("received {signal} before it was sent"),
        }
        let signal = tokio::time::timeout(Duration::from_secs(5), signals.recv())
            .await
            .unwrap_or_else(|_| panic!("queued {expected} was lost"));
        assert_eq!(signal, expected);
    }
}

/// A termination signal during startup stays pending for the normal drain.
///
/// The parent sends SIGTERM while the fixture secret lookup is blocked, before
/// listener bind and engine startup. Releasing the lookup lets the daemon finish
/// startup, drain, and exit without needing another signal.
#[tokio::test]
async fn sigterm_during_startup_is_pending_for_the_normal_drain() {
    let dir = tempfile::tempdir().expect("temporary root");
    let root = dir.path().to_path_buf();
    let socket_path = root.join("run/bloomd.sock");
    let store_path = root.join("data/store.db");
    let fake_path = root.join("fake_engine.sh");
    let fake_pid_path = root.join("fake_engine.pid");
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .mode(0o700)
            .create(root.join("data"))
            .expect("private store directory");
    }
    write_fake_sidecar(&fake_path).expect("fake sidecar");

    let exe = std::env::current_exe().expect("test executable path");
    let mut child = Command::new(exe)
        .args([
            "--exact",
            "shutdown_tests::sigterm_child_worker",
            "--nocapture",
        ])
        .env_clear()
        .env(CHILD_ENV, "1")
        .env(ROOT_ENV, &root)
        .env(SOCKET_ENV, &socket_path)
        .env(STORE_ENV, &store_path)
        .env(FAKE_ENV, &fake_path)
        .env(FAKE_PID_ENV, &fake_pid_path)
        .env(PAUSE_KEY_LOOKUP_ENV, &root)
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn daemon worker");
    let daemon_pid = child.id().expect("daemon worker pid");

    let probe = async {
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        while !root.join("key-lookup-started").exists() {
            if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                return Err(format!("daemon exited before SIGTERM: {status}"));
            }
            if Instant::now() >= deadline {
                return Err("daemon did not reach the blocked key lookup".to_owned());
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if socket_path.exists() || fake_pid_path.exists() {
            return Err("daemon passed the startup barrier prematurely".to_owned());
        }
        if unsafe { libc::kill(daemon_pid as libc::pid_t, libc::SIGTERM) } != 0 {
            return Err("sending SIGTERM to the daemon failed".to_owned());
        }
        if let Ok(status) = tokio::time::timeout(Duration::from_millis(100), child.wait()).await {
            return Err(format!(
                "daemon exited before releasing startup: {status:?}"
            ));
        }
        fs::write(root.join("resume-key-lookup"), []).map_err(|error| error.to_string())?;

        let status = match tokio::time::timeout(EXIT_TIMEOUT, child.wait()).await {
            Ok(Ok(status)) => status,
            Ok(Err(error)) => return Err(format!("waiting for the daemon failed: {error}")),
            Err(_) => return Err("daemon did not exit after early SIGTERM".to_owned()),
        };
        if !status.success() {
            return Err(format!("daemon exited with {status} after early SIGTERM"));
        }
        if socket_path.exists() {
            return Err("daemon left its socket behind".to_owned());
        }
        let sidecar_pid = fs::read_to_string(&fake_pid_path)
            .map_err(|error| error.to_string())?
            .trim()
            .parse()
            .map_err(|_| "fake sidecar pid file is invalid".to_owned())?;
        if process_exists(sidecar_pid) {
            return Err(format!(
                "fake sidecar pid {sidecar_pid} still exists after daemon exit"
            ));
        }
        if !find_persisted_final_message(&store_path)? {
            return Err("final synthetic message was not persisted".to_owned());
        }
        Ok(())
    }
    .await;

    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.start_kill();
        let _ = child.wait().await;
    }
    if let Err(message) = probe {
        panic!("{message}");
    }
}

async fn wait_for_ready(
    child: &mut tokio::process::Child,
    socket: &Path,
    pid_path: &Path,
    deadline: Instant,
) -> Result<u32, String> {
    let client = BloomClient::new(socket);
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Err(format!("daemon exited before SIGTERM: {status}"));
        }
        if let Ok(snapshot) = client.readiness().await {
            if snapshot.phase == ReadinessPhase::Ready && snapshot.engine_ready {
                if let Ok(raw) = fs::read_to_string(pid_path) {
                    let pid = raw
                        .trim()
                        .parse()
                        .map_err(|_| "fake sidecar pid file is invalid".to_owned())?;
                    return Ok(pid);
                }
            }
        }
        if Instant::now() >= deadline {
            return Err("daemon did not reach IPC readiness before the deadline".to_owned());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn find_persisted_final_message(path: &Path) -> Result<bool, String> {
    let store = EncryptedStore::open(path, &FixtureSecrets::default())
        .map_err(|error| format!("{error:?}"))?;
    let conversations = store::list_conversations(&store).map_err(|error| format!("{error:?}"))?;
    for conversation in conversations {
        let history =
            store::history(&store, &conversation.id, 20).map_err(|error| format!("{error:?}"))?;
        if history.iter().any(|message| {
            message
                .parts()
                .iter()
                .any(|part| matches!(part, bloom_domain::MessagePart::Text(text) if text == "synthetic shutdown final"))
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[tokio::test]
async fn sigterm_shutdown_persists_final_message_and_reaps_sidecar() {
    let dir = tempfile::tempdir().expect("temporary root");
    let root = dir.path().to_path_buf();
    let socket_path = root.join("run/bloomd.sock");
    let store_path = root.join("data/store.db");
    let fake_path = root.join("fake_engine.sh");
    let fake_pid_path = root.join("fake_engine.pid");
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .mode(0o700)
            .create(root.join("data"))
            .expect("private store directory");
    }
    write_fake_sidecar(&fake_path).expect("fake sidecar");

    let exe = std::env::current_exe().expect("test executable path");
    let mut child = Command::new(exe)
        .args([
            "--exact",
            "shutdown_tests::sigterm_child_worker",
            "--nocapture",
        ])
        .env_clear()
        .env(CHILD_ENV, "1")
        .env(ROOT_ENV, &root)
        .env(SOCKET_ENV, &socket_path)
        .env(STORE_ENV, &store_path)
        .env(FAKE_ENV, &fake_path)
        .env(FAKE_PID_ENV, &fake_pid_path)
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn daemon worker");
    let daemon_pid = child.id().expect("daemon worker pid");

    let probe = async {
        let sidecar_pid = wait_for_ready(
            &mut child,
            &socket_path,
            &fake_pid_path,
            Instant::now() + STARTUP_TIMEOUT,
        )
        .await?;

        if unsafe { libc::kill(daemon_pid as libc::pid_t, libc::SIGTERM) } != 0 {
            return Err("sending SIGTERM to the daemon failed".to_owned());
        }

        let status = match tokio::time::timeout(EXIT_TIMEOUT, child.wait()).await {
            Ok(Ok(status)) => status,
            Ok(Err(error)) => return Err(format!("waiting for the daemon failed: {error}")),
            Err(_) => return Err("daemon did not exit after SIGTERM".to_owned()),
        };
        if !status.success() {
            return Err(format!("daemon exited with {status} after SIGTERM"));
        }
        if process_exists(sidecar_pid) {
            return Err(format!(
                "fake sidecar pid {sidecar_pid} still exists after daemon exit"
            ));
        }
        if socket_path.exists() {
            return Err("daemon left its socket behind".to_owned());
        }
        if !find_persisted_final_message(&store_path)? {
            return Err("final synthetic message was not persisted".to_owned());
        }
        Ok(())
    }
    .await;

    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.start_kill();
        let _ = child.wait().await;
    }
    if let Err(message) = probe {
        panic!("{message}");
    }
}
