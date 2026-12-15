# Bloom GPUI client

GPUI client for Bloom with existing-conversation text sending. It is a
**separate Cargo workspace**, like `spike/gpui`, and is not a root workspace
member.

## What it does

- Connects to the daemon Unix socket named explicitly with `--socket PATH`.
  There is no default path, environment lookup, or daemon discovery; running
  without `--socket` prints usage and exits.
- Reads the conversation list and selected transcript through
  `bloom_client::daemon` and `BloomClient`.
- Shows the conversation list and virtualized transcript in the spike layout,
  with responsive sidebar/details breakpoints and a working composer for an
  existing conversation.
- Sends text through the shared `bloom_client::outbox` state machine: one text
  send in flight, attempt-correlated results, stale results ignored, parked
  bodies kept until acknowledgment, and explicit uncertainty never auto-retried.
- Keeps composer drafts bound to the selected conversation. Switching chats
  preserves each draft and never sends or restores a draft to another recipient.
- Refuses sends before IPC when readiness is missing or not sendable, the engine
  is not ready, the session is Blocked/Failed/Disconnected, the session is
  read-only, or the selected chat is in `blocked_conversations`. Refusal,
  uncertainty and recovery wording match the terminal client.
- Fetches daemon readiness and subscribes for Session, Readiness and Message
  events so the send gate and transcript reflect current daemon state.
- Runs Tokio on a background thread and bridges model updates to GPUI over
  channels.

It has no daemon draft persistence, attachments, reactions, new-chat flow,
notifications, packaging, or production visual/accessibility work. Drafts are
local to the running window; the default safety posture remains synthetic
fixtures only with an explicit socket, never a live account or default daemon
path.

## Build and test

From the Bloom repository root:

```sh
cargo check --manifest-path apps/bloom-gpui/Cargo.toml --all-targets
cargo test --manifest-path apps/bloom-gpui/Cargo.toml
cargo clippy --manifest-path apps/bloom-gpui/Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path apps/bloom-gpui/Cargo.toml -- --check
cargo build --manifest-path apps/bloom-gpui/Cargo.toml
```

The workspace pins `gpui = "=0.2.2"` and `libc = "=0.2.186"` because GPUI's
transitive `xattr 0.2.3` still references `libc::ENOATTR`. Its own
`Cargo.lock` is tracked. Linux builds need the normal X11/Wayland development
headers.

## Run against a synthetic fixture

Never point this client at a live Bloom daemon. Start the synthetic fixture
with a temporary socket and store, then pass that socket explicitly:

```sh
TMP=$(mktemp -d)
python3 scripts/stateful-fake-daemon.py \
  --socket "$TMP/ipc.sock" --store "$TMP/store.json" &
apps/bloom-gpui/target/debug/bloom-gpui --socket "$TMP/ipc.sock"
```

The fixture starts with synthetic Alice and Bob conversations and empty
transcripts until its store is seeded. Tests use `tempfile` directories for
both socket and store, preseed synthetic fixtures, and terminate the child.

## Tests

- `args` unit tests cover required explicit socket parsing and reject missing,
  duplicate, empty or unknown arguments.
- `model` unit tests cover snapshot conversion, message display labels, live
  message updates, selection clearing and stale-revision rejection.
- `send` unit tests cover attempt allocation, single in-flight refusal, stale
  results, per-conversation draft ownership, parked bodies until success,
  immediate versus deferred recovery, explicit uncertainty without auto-retry,
  readiness/session/read-only/blocked gates, exact wording and blocked
  conversations injected through synthetic `ReadinessSnapshot` values.
- `bridge` unit tests cover channel failure reporting without a daemon.
- `tests/fake_daemon.rs` starts `scripts/stateful-fake-daemon.py` on an
  isolated temporary socket and store for each test. It covers read-only
  loading, successful exact-body sending with parked/draft cleanup and Sent
  feedback, refusal of a second send while in flight, `--reject-first-send`
  restoring the draft without automatic retry followed by one explicit retry,
  `--startup-identity-conflict` refusing before IPC with the store unchanged,
  and a blocked session event gating a ready daemon. Each test kills and reaps
  its fixture child.
