# Bloom GPUI client

GPUI client for Bloom with existing- and new-conversation text sending. It is a
**separate Cargo workspace**, like `spike/gpui`, and is not a root workspace
member.

## What it does

- Connects to the daemon Unix socket named explicitly with `--socket PATH`.
  There is no default path, environment lookup, or daemon discovery; running
  without `--socket` prints usage and exits.
- Reads the conversation list and selected transcript through
  `bloom_client::daemon` and `BloomClient`.
- Shows the conversation list and virtualized transcript in the preview-style
  desktop/mobile layout with one shared background, a translucent desktop rail,
  stacked mobile section strips, a floating centered composer and a dynamic
  native `Bloom · ...` window title, plus a working composer for an existing
  conversation and a two-step New chat flow that creates or reuses a conversation
  through `start_conversation`.
- Sends text through the shared `bloom_client::outbox` state machine: one text
  send in flight, attempt-correlated results, stale results ignored, parked
  bodies kept until acknowledgment, and explicit uncertainty never auto-retried.
- Keeps composer drafts bound to the selected conversation. Switching chats
  preserves each draft and never sends or restores a draft to another recipient.
- Refuses sends before IPC when readiness is missing or not sendable, the engine
  is not ready, the session is Blocked/Failed/Disconnected, the session is
  read-only, or an existing selected chat is in `blocked_conversations`.
  Refusal, uncertainty and recovery wording match the terminal client. New-chat
  sends skip the existing-chat blocked check and create nothing until the body
  step is submitted.
- Fetches daemon readiness and subscribes for Session, Readiness, Message and
  conversation-change events so the send gate, list and transcript reflect
  current daemon state.
- Runs Tokio on a background thread and bridges model updates to GPUI over
  channels.

It has no daemon draft persistence, attachments, reactions, notifications,
completed distribution packaging, or production visual/accessibility work. Drafts are local to the running window; the default
safety posture remains synthetic fixtures only with an explicit socket, never a
live account or default daemon path.

## Packaging and run path

The GPUI client remains opt-in and is not a supported client pending step 3
validation in [docs/gpui-validation.md](../../docs/gpui-validation.md). Root
`cargo install` and the default `scripts/bloom` path still build and install only
the terminal client and daemon; they do not build this separate workspace.

- From a checkout, `./scripts/bloom --gui` (or `--debug --gui`) builds both
  workspaces in the same profile, places `bloom-gpui` beside the launcher under
  `target/<profile>/`, and runs `bloom --gui`.
- For an installed path, build
  `cargo build --manifest-path apps/bloom-gpui/Cargo.toml --release` and place
  `apps/bloom-gpui/target/release/bloom-gpui` beside the installed `bloom`
  launcher (normally `$CARGO_HOME/bin`, such as `~/.cargo/bin/bloom-gpui`), then
  run `bloom --gui`. `bloom --gui` also accepts a `bloom-gpui` binary on `PATH`.
- `bloom --doctor` reports an optional `companion bloom-gpui` check as `ok` when
  present and as a non-required `warn` when absent; required TUI and daemon
  failures are unchanged.
- `scripts/stage-prefix --with-gui` stages the fourth binary at
  `<prefix>/bin/bloom-gpui` and records it in the manifest; without the flag the
  existing three-binary layout is unchanged.

Linux builds require X11/Wayland development headers (`libxcb`,
`libxkbcommon`, `libxkbcommon-x11` and related xcb libraries); the corresponding
libraries are required at runtime. The separate CI `gpui` job and the generated
`gpui-manifest.md` notice bundle now cover this workspace; legal/licensing review
of the expanded notice bundle and the remaining presented-frame, manual IME,
selection, accessibility and preview validation remain open. The latest
synthetic/headless preview-parity polish pass is recorded in
[docs/gpui-validation.md](../../docs/gpui-validation.md); exact preview folder
names, artwork, bundled fonts, the custom-background preview source image,
attachment `+` flow and a default home initial view remain owner decisions.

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
  results, per-conversation and new-chat draft ownership, parked bodies until
  success, immediate versus deferred recovery, explicit uncertainty without
  auto-retry, readiness/session/read-only/blocked gates, exact wording, blocked
  conversations injected through synthetic `ReadinessSnapshot` values, and the
  two-step recipient-then-body new-chat flow.
- `bridge` unit tests cover channel failure reporting without a daemon.
- `tests/fake_daemon.rs` starts `scripts/stateful-fake-daemon.py` on an
  isolated temporary socket and store for each test. It covers read-only
  loading, successful exact-body sending with parked/draft cleanup and Sent
  feedback, refusal of a second send while in flight, `--reject-first-send`
  restoring the draft without automatic retry followed by one explicit retry,
  `--startup-identity-conflict` refusing before IPC with the store unchanged,
  a blocked session event gating a ready daemon, and new-conversation creation,
  address reuse, empty/refused input, and `--reject-first-start` recovery with
  explicit retry. Each test kills and reaps its fixture child.
