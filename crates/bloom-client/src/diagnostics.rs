use bloom_ipc::client::ClientError;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};

const MAX_BYTES: u64 = 256 * 1024;
const FILE: &str = "tui.log";

/// An explicitly pinned state directory. Demo mode sets this before any task
/// starts so the log never resolves through `HOME` or `XDG_STATE_HOME`.
static STATE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Pin diagnostics to an explicit state directory.
///
/// Demo mode calls this with the session's own state directory, which keeps the
/// macOS `HOME`-based branch from writing into the real user log directory.
/// The first call wins; later calls are ignored.
pub fn use_state_dir(dir: PathBuf) {
    let _ = STATE_DIR.set(dir);
}

/// The diagnostics log inside an explicit state directory.
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join("bloom").join(FILE)
}

/// Resolve the diagnostics log from an explicit state directory, or from the
/// platform's normal state directory when none is given.
pub fn resolve_path(state_dir: Option<&Path>) -> Option<PathBuf> {
    match state_dir {
        Some(dir) => Some(path_in(dir)),
        None => platform_base().map(|base| path_in(&base)),
    }
}

pub fn path() -> Option<PathBuf> {
    resolve_path(STATE_DIR.get().map(PathBuf::as_path))
}

fn platform_base() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        Some(
            std::env::var_os("HOME")
                .map(PathBuf::from)?
                .join("Library/Logs"),
        )
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            })
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Stage {
    Send,
    StartConversation,
}
impl Stage {
    fn name(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::StartConversation => "start_conversation",
        }
    }
}

pub fn is_uncertain(error: &ClientError) -> bool {
    matches!(
        error,
        ClientError::Io
            | ClientError::Timeout
            | ClientError::Codec(_)
            | ClientError::WrongRequestId
            | ClientError::UnexpectedResponse
            | ClientError::Server(bloom_ipc::ProtocolError::Protocol)
            | ClientError::Server(bloom_ipc::ProtocolError::Internal)
    )
}

pub fn safe_reason(error: &ClientError) -> &'static str {
    match error {
        ClientError::Connect => "Could not connect to Bloom. The message was not sent.",
        ClientError::Io | ClientError::Codec(_) | ClientError::WrongRequestId | ClientError::UnexpectedResponse | ClientError::Server(bloom_ipc::ProtocolError::Protocol | bloom_ipc::ProtocolError::Internal) => "Bloom communication failed. Delivery is uncertain; check the conversation before retrying.",
        ClientError::Timeout => "Bloom did not respond in time. Delivery is uncertain; check the conversation before retrying.",
        ClientError::WrongPeer => "Bloom rejected the daemon connection. The message was not sent.",
        ClientError::Server(bloom_ipc::ProtocolError::AccountThrottled) => "Bloom is rate limited. The message was not sent.",
        ClientError::Server(bloom_ipc::ProtocolError::RecipientUnreachable) => "Recipient is unreachable. The message was not sent.",
        ClientError::Server(bloom_ipc::ProtocolError::NotRegistered) => "Bloom account is not registered. The message was not sent.",
        ClientError::Server(bloom_ipc::ProtocolError::SessionExpired) => "Bloom session expired. The message was not sent.",
        ClientError::Server(bloom_ipc::ProtocolError::NotReady) => "Bloom is still preparing. The message was not sent.",
        ClientError::Server(bloom_ipc::ProtocolError::ConversationBlocked) => "Sending to this chat is blocked by an identity conflict. The message was not sent.",
        ClientError::Server(_) => "Bloom rejected the request. The message was not sent.",
    }
}

pub fn category(error: &ClientError) -> &'static str {
    match error {
        ClientError::Connect => "connect",
        ClientError::Io => "io",
        ClientError::Timeout => "timeout",
        ClientError::WrongPeer => "wrong_peer",
        ClientError::Codec(_) => "codec",
        ClientError::WrongRequestId => "wrong_request_id",
        ClientError::UnexpectedResponse => "unexpected_response",
        ClientError::Server(bloom_ipc::ProtocolError::AccountThrottled) => "account_throttled",
        ClientError::Server(bloom_ipc::ProtocolError::RecipientUnreachable) => {
            "recipient_unreachable"
        }
        ClientError::Server(bloom_ipc::ProtocolError::NotRegistered) => "not_registered",
        ClientError::Server(bloom_ipc::ProtocolError::SessionExpired) => "session_expired",
        ClientError::Server(bloom_ipc::ProtocolError::InvalidRequest) => "invalid_request",
        ClientError::Server(bloom_ipc::ProtocolError::NotFound) => "not_found",
        ClientError::Server(bloom_ipc::ProtocolError::TransportUnavailable) => {
            "transport_unavailable"
        }
        ClientError::Server(bloom_ipc::ProtocolError::Unsupported) => "unsupported",
        ClientError::Server(bloom_ipc::ProtocolError::Protocol) => "protocol",
        ClientError::Server(bloom_ipc::ProtocolError::Internal) => "internal",
        ClientError::Server(bloom_ipc::ProtocolError::NotReady) => "not_ready",
        ClientError::Server(bloom_ipc::ProtocolError::ConversationBlocked) => {
            "conversation_blocked"
        }
    }
}

pub fn record(line: &str) {
    let Some(path) = path() else { return };
    let _ = append(&path, line);
}

pub fn inbound_timing(stage: &'static str, sequence: u64, elapsed: Duration) {
    if std::env::var("BLOOM_TIMING_DIAGNOSTICS").as_deref() == Ok("1") {
        record(&format!(
            "bloom timing tui stage={stage} elapsed_us={} sequence={sequence}",
            elapsed.as_micros()
        ));
    }
}

fn append(path: &PathBuf, line: &str) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::symlink_metadata(dir)?.file_type().is_symlink() {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        let metadata = fs::symlink_metadata(dir)?;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
    }
    if fs::metadata(path)
        .map(|m| m.len() >= MAX_BYTES)
        .unwrap_or(false)
    {
        let rotated = path.with_extension("log.1");
        let _ = fs::remove_file(&rotated);
        fs::rename(path, rotated)?;
    }
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    writeln!(file, "{}", line.chars().take(512).collect::<String>())
}

pub fn request_result(stage: Stage, attempt: u64, elapsed: Duration, error: Option<&ClientError>) {
    match error {
        Some(error) => record(&format!(
            "request result attempt={attempt} stage={} elapsed_ms={} result=error category={}",
            stage.name(),
            elapsed.as_millis(),
            category(error)
        )),
        None => record(&format!(
            "request result attempt={attempt} stage={} elapsed_ms={} result=ok",
            stage.name(),
            elapsed.as_millis()
        )),
    }
}

/// Outbound attachment sends have no draft attempt id. Log bounded timing and
/// category only; never the path or file name.
pub fn attachment_send_result(elapsed: Duration, error: Option<&ClientError>) {
    match error {
        Some(error) => record(&format!(
            "request result stage=send_attachment elapsed_ms={} result=error category={}",
            elapsed.as_millis(),
            category(error)
        )),
        None => record(&format!(
            "request result stage=send_attachment elapsed_ms={} result=ok",
            elapsed.as_millis()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uncertainty_is_classified_from_client_error_variants() {
        use bloom_ipc::ProtocolError;
        for error in [
            ClientError::Io,
            ClientError::Timeout,
            ClientError::Codec(bloom_ipc::CodecError::InvalidJson),
            ClientError::WrongRequestId,
            ClientError::UnexpectedResponse,
            ClientError::Server(ProtocolError::Protocol),
            ClientError::Server(ProtocolError::Internal),
        ] {
            assert!(is_uncertain(&error));
        }
        for error in [
            ClientError::Connect,
            ClientError::WrongPeer,
            ClientError::Server(ProtocolError::RecipientUnreachable),
        ] {
            assert!(!is_uncertain(&error));
        }
    }

    #[test]
    fn typed_reasons_do_not_expose_error_payload() {
        let err = ClientError::Server(bloom_ipc::ProtocolError::RecipientUnreachable);
        let reason = safe_reason(&err);
        assert_eq!(
            reason,
            "Recipient is unreachable. The message was not sent."
        );
        assert!(!reason.contains("payload"));
    }
    #[test]
    fn writes_private_file_and_rotates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tui.log");
        append(&path, "safe event").unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("safe event"));
        // `append` truncates each line to 512 chars, so grow the file directly
        // instead of relying on one oversized line to reach the rotation cap.
        fs::write(&path, "x".repeat(MAX_BYTES as usize)).unwrap();
        append(&path, "rotate now").unwrap();
        assert!(path.with_extension("log.1").exists());
        assert!(fs::read_to_string(&path).unwrap().contains("rotate now"));
        assert!(!fs::read_to_string(&path).unwrap().contains("safe event"));
    }
    #[test]
    fn logging_failure_is_nonfatal() {
        record("safe");
    }
    #[test]
    fn pinned_state_dir_bypasses_the_platform_environment() {
        // Process-global by design: demo mode pins this once before any task
        // starts. A nonexistent parent keeps a later `record` from writing.
        use_state_dir(PathBuf::from("/nonexistent/bloom-demo/state"));
        assert_eq!(
            path(),
            Some(PathBuf::from("/nonexistent/bloom-demo/state/bloom/tui.log"))
        );
    }
}
