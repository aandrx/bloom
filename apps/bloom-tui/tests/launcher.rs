//! Integration tests for the installed `bloom` launcher.
//!
//! Stub `bloomd`/`bloom-tui`/`bloom-gpui` scripts stand in for the real binaries
//! so the process lifecycle (start, wait, reuse, stop) is exercised without an
//! engine.
#![cfg(unix)]

use bloom_tui::launcher::{
    doctor_checks, doctor_exit_code, doctor_report, run_app, run_gui_app, DoctorInput,
};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Serialize stub writes/spawns in this test binary. Forking while another test
/// thread holds a writable descriptor to a stub inode can make the kernel
/// reject the following exec with `ETXTBSY` ("Text file busy").
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write_script(path: &Path, body: &str) {
    // Write beside the final path and rename it into place, so a parallel test
    // can never exec a script through a still-open writable descriptor
    // (`ETXTBSY` / "Text file busy").
    static NEXT_SCRIPT: AtomicU64 = AtomicU64::new(1);
    let name = path
        .file_name()
        .expect("script path has a file name")
        .to_string_lossy();
    let temporary = path.with_file_name(format!(
        ".{name}.{}.tmp",
        NEXT_SCRIPT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&temporary, body).unwrap();
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755)).unwrap();
    fs::rename(&temporary, path).unwrap();
}

/// A daemon stub that binds the requested socket and then sleeps until killed.
fn daemon_stub(directory: &Path, pid_file: &Path) -> PathBuf {
    let path = directory.join("bloomd");
    write_script(
        &path,
        &format!(
            "#!/usr/bin/env python3\n\
             import os, socket, time\n\
             open({pid:?}, 'w').write(str(os.getpid()))\n\
             target = os.environ['BLOOM_SOCKET_PATH']\n\
             try:\n    os.unlink(target)\nexcept FileNotFoundError:\n    pass\n\
             server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)\n\
             server.bind(target)\n\
             server.listen(5)\n\
             time.sleep(60)\n",
            pid = pid_file.to_string_lossy(),
        ),
    );
    path
}

/// A TUI stub that records the socket it was handed and exits successfully.
fn tui_stub(directory: &Path, probe: &Path) -> PathBuf {
    let path = directory.join("bloom-tui");
    write_script(
        &path,
        &format!(
            "#!/usr/bin/env python3\n\
             import os\n\
             open({probe:?}, 'w').write(os.environ.get('BLOOM_SOCKET_PATH', ''))\n\
             raise SystemExit(0)\n",
            probe = probe.to_string_lossy(),
        ),
    );
    path
}

/// A GUI stub that records its arguments and exits with the given status.
fn gui_stub(directory: &Path, probe: &Path, exit_code: i32) -> PathBuf {
    let path = directory.join("bloom-gpui");
    write_script(
        &path,
        &format!(
            "#!/usr/bin/env python3\n\
             import sys\n\
             open({probe:?}, 'w').write('\\n'.join(sys.argv[1:]))\n\
             raise SystemExit({exit_code})\n",
            probe = probe.to_string_lossy(),
        ),
    );
    path
}

fn process_is_alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

#[test]
fn starts_a_daemon_runs_the_tui_and_stops_its_own_daemon() {
    let _serial = serial();
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("bloomd.sock");
    let log = directory.path().join("private/bloomd.log");
    let pid_file = directory.path().join("daemon.pid");
    let probe = directory.path().join("tui.probe");
    let daemon = daemon_stub(directory.path(), &pid_file);
    let tui = tui_stub(directory.path(), &probe);

    let code = run_app(Some(&daemon), &tui, &socket, &log);
    assert_eq!(code, ExitCode::SUCCESS);

    assert_eq!(
        fs::read_to_string(&probe).unwrap(),
        socket.to_string_lossy(),
        "the TUI must receive the shared socket path"
    );
    let pid: i32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        !process_is_alive(pid),
        "the launcher must stop the daemon it started"
    );
}

#[test]
fn reuses_an_already_listening_daemon_instead_of_starting_one() {
    let _serial = serial();
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("bloomd.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let probe = directory.path().join("tui.probe");
    let tui = tui_stub(directory.path(), &probe);

    // A daemon is already answering, so the (nonexistent) bloomd is never used.
    let code = run_app(
        Some(Path::new("/nonexistent/bloomd")),
        &tui,
        &socket,
        &directory.path().join("bloomd.log"),
    );
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(
        probe.exists(),
        "the TUI still runs against the existing daemon"
    );

    // The pre-existing listener is untouched: dropping it must succeed cleanly.
    drop(listener);
}

#[test]
fn a_daemon_that_exits_during_startup_is_reported_without_running_the_tui() {
    let _serial = serial();
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("bloomd.sock");
    let probe = directory.path().join("tui.probe");
    let daemon = directory.path().join("bloomd");
    write_script(&daemon, "#!/bin/sh\nexit 7\n");
    let tui = tui_stub(directory.path(), &probe);

    let code = run_app(
        Some(&daemon),
        &tui,
        &socket,
        &directory.path().join("bloomd.log"),
    );
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(
        !probe.exists(),
        "the TUI must not open when the daemon never came up"
    );
}

#[test]
fn gui_starts_a_daemon_passes_the_explicit_socket_and_stops_its_own_daemon() {
    let _serial = serial();
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("bloomd.sock");
    let log = directory.path().join("private/bloomd.log");
    let pid_file = directory.path().join("daemon.pid");
    let probe = directory.path().join("gui.probe");
    let daemon = daemon_stub(directory.path(), &pid_file);
    let gui = gui_stub(directory.path(), &probe, 0);

    let code = run_gui_app(Some(&daemon), Some(&gui), &socket, &log);
    assert_eq!(code, ExitCode::SUCCESS);

    assert_eq!(
        fs::read_to_string(&probe).unwrap(),
        format!("--socket\n{}", socket.to_string_lossy()),
        "the GUI must receive only the explicit socket argument"
    );
    let pid: i32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        !process_is_alive(pid),
        "the launcher must stop the daemon it started"
    );
}

#[test]
fn gui_exit_status_is_returned_after_stopping_its_own_daemon() {
    let _serial = serial();
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("bloomd.sock");
    let pid_file = directory.path().join("daemon.pid");
    let probe = directory.path().join("gui.probe");
    let daemon = daemon_stub(directory.path(), &pid_file);
    let gui = gui_stub(directory.path(), &probe, 7);

    let code = run_gui_app(
        Some(&daemon),
        Some(&gui),
        &socket,
        &directory.path().join("private/bloomd.log"),
    );
    assert_eq!(code, ExitCode::from(7));
    let pid: i32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        !process_is_alive(pid),
        "the launcher must stop the daemon it started"
    );
}

#[test]
fn gui_reuses_an_already_listening_daemon_without_owning_it() {
    let _serial = serial();
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("bloomd.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let probe = directory.path().join("gui.probe");
    let gui = gui_stub(directory.path(), &probe, 0);

    let code = run_gui_app(
        Some(Path::new("/nonexistent/bloomd")),
        Some(&gui),
        &socket,
        &directory.path().join("private/bloomd.log"),
    );
    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(
        fs::read_to_string(&probe).unwrap(),
        format!("--socket\n{}", socket.to_string_lossy())
    );

    // The pre-existing listener is untouched: dropping it must succeed cleanly.
    drop(listener);
}

#[test]
fn missing_gui_binary_fails_without_starting_a_daemon_or_running_the_tui() {
    let _serial = serial();
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("bloomd.sock");
    let pid_file = directory.path().join("daemon.pid");
    let tui_probe = directory.path().join("tui.probe");
    let daemon = daemon_stub(directory.path(), &pid_file);
    let _tui = tui_stub(directory.path(), &tui_probe);

    let code = run_gui_app(
        Some(&daemon),
        None,
        &socket,
        &directory.path().join("private/bloomd.log"),
    );
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(!pid_file.exists(), "a missing GUI must not start a daemon");
    assert!(!tui_probe.exists(), "a missing GUI must not run the TUI");
}

#[test]
fn gui_is_not_launched_when_the_daemon_fails_to_start() {
    let _serial = serial();
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("bloomd.sock");
    let probe = directory.path().join("gui.probe");
    let daemon = directory.path().join("bloomd");
    write_script(&daemon, "#!/bin/sh\nexit 7\n");
    let gui = gui_stub(directory.path(), &probe, 0);

    let code = run_gui_app(
        Some(&daemon),
        Some(&gui),
        &socket,
        &directory.path().join("private/bloomd.log"),
    );
    assert_ne!(code, ExitCode::SUCCESS);
    assert!(
        !probe.exists(),
        "the GUI must not launch when the daemon never came up"
    );
}

#[test]
fn gui_exec_failure_cleans_up_the_owned_daemon() {
    let _serial = serial();
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("bloomd.sock");
    let pid_file = directory.path().join("daemon.pid");
    let daemon = daemon_stub(directory.path(), &pid_file);

    let code = run_gui_app(
        Some(&daemon),
        Some(Path::new("/nonexistent/bloom-gpui")),
        &socket,
        &directory.path().join("private/bloomd.log"),
    );
    assert_eq!(code, ExitCode::from(1));
    assert!(
        pid_file.exists(),
        "the owned daemon started before the exec"
    );
    let pid: i32 = fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        !process_is_alive(pid),
        "the launcher must stop the daemon it started after a GUI exec failure"
    );
}

#[test]
fn doctor_reports_the_optional_gui_companion_without_executing_it() {
    let _serial = serial();
    let directory = tempfile::tempdir().unwrap();
    let prefix = directory.path();
    let marker = prefix.join("executed.marker");
    let script = format!("#!/bin/sh\necho ran >> {:?}\n", marker.to_string_lossy());
    for name in ["bloom", "bloom-tui", "bloomd", "bloom-gpui"] {
        write_script(&prefix.join(name), &script);
    }
    let sidecar = prefix.join("bloom-engine/bloom_engine.dart");
    fs::create_dir_all(sidecar.parent().unwrap()).unwrap();
    fs::write(&sidecar, "// sidecar\n").unwrap();
    let library = prefix.join("librust_lib_bluebubbles.so");
    fs::write(&library, "engine library").unwrap();
    let state = prefix.join("state");
    fs::create_dir(&state).unwrap();
    let dart = prefix.join("dart");
    write_script(&dart, &script);
    let input = DoctorInput {
        executable: prefix.join("bloom"),
        path_env: None,
        engine_script: None,
        engine_library: Some(library.into_os_string()),
        engine_state: Some(state.into_os_string()),
        dart: Some(dart.into_os_string()),
        socket: prefix.join("absent.sock"),
        socket_source: bloom_ipc::SocketSource::Default,
        store_env: None,
        data_home: None,
        home: Some(prefix.to_path_buf()),
        checkout: None,
        repo_script: prefix.join("repo/bloom_engine.dart"),
        flatpak_library: None,
    };

    let present = doctor_checks(&input);
    let gui = present
        .iter()
        .find(|check| check.name == "companion bloom-gpui")
        .unwrap();
    assert!(gui.ok);
    assert!(!gui.required);
    assert_eq!(doctor_exit_code(&present), 0);

    fs::remove_file(prefix.join("bloom-gpui")).unwrap();
    let absent = doctor_checks(&input);
    let gui = absent
        .iter()
        .find(|check| check.name == "companion bloom-gpui")
        .unwrap();
    assert!(!gui.ok);
    assert!(!gui.required);
    let report = doctor_report(&absent);
    assert!(report.contains("warn companion bloom-gpui: not found"));
    assert!(!report.contains("FAIL"));
    assert_eq!(doctor_exit_code(&absent), 0);
    assert!(
        !marker.exists(),
        "doctor must not execute companions or Dart"
    );

    fs::remove_file(prefix.join("bloomd")).unwrap();
    let failed = doctor_checks(&input);
    let report = doctor_report(&failed);
    assert!(report.contains("FAIL companion bloomd: not found"));
    assert_eq!(doctor_exit_code(&failed), 1);
    assert!(
        !marker.exists(),
        "doctor must not execute companions or Dart"
    );
}
