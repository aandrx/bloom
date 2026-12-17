# Client core extraction (GPUI step 1)

**Status: step 1 A-C and step 2 D-G have landed; step 3 validation is in progress. Packaging, CI and notice gaps have a verified follow-up; presented-frame, manual IME/selection and preview gaps remain, and the GPUI client is not yet supported. A GPUI new-conversation composition/send follow-up, a scoped preview-parity polish pass and the GPUI 0.3.0 / Rust 1.100.0 Accessibility migration landed with synthetic unit and fake-daemon tests (81 GPUI tests: 38 binary, 32 library, 11 synthetic fake-daemon integration); the migrated real app exposes a verified isolated AccessKit/AT-SPI tree. TUI synthetic and actual-PTY gates and the GPUI workspace gates pass on the current tree.** This is step 1 of the windowed-client route in
[gpui-surface.md](gpui-surface.md). The sections below are written as issues,
ready to post to the tracker; GitHub access was unavailable from the session
that wrote them.

The terminal client stays supported. A windowed client becomes a second client
of the same daemon. Both should share one renderer-neutral core, so recipient
ownership, draft durability, readiness gating and honest failure wording are
implemented once rather than re-derived per client.

---

## Epic: renderer-neutral client core (`bloom-client`)

Create `crates/bloom-client` and move into it the client logic that does not
depend on how a client draws or reads input. `apps/bloom-tui` re-exports the
moved modules under their old paths, so its code and tests keep compiling
unchanged and behaviour does not change.

Scope of step 1:

- [x] A: session and reading core (`daemon`, `startup`, `transcript`)
- [x] B: drafts, preferences and diagnostics (`drafts`, `config`, `diagnostics`)
- [x] C: renderer-neutral input events (`input`), used by `App` behind thin
      crossterm wrappers

Out of scope for step 1: moving `App` itself, extracting send/recovery state
from `App`, the terminal-cell `composer` geometry, `launcher`/`open`, any GPUI
code, and any IPC or behaviour change.

Acceptance for the epic:

- `cargo tree -p bloom-client -e normal` contains no `ratatui`, `crossterm` or
  GUI toolkit.
- Workspace all-target tests, Tokyo-timezone TUI tests, strict Clippy,
  formatting and the source guard pass. Existing tests pass without edits
  beyond import paths.
- Synthetic fixture and actual-PTY suites pass against rebuilt binaries before
  the epic is called done (the PTY suites need an environment with PTY access).

### Result

A, B and C were implemented concurrently in isolated copies and integrated by
hand. `bloom-client` now holds `config`, `daemon`, `diagnostics`, `drafts`,
`input`, `startup` and `transcript`; `apps/bloom-tui` re-exports the moved
modules under their old paths. The moves are byte-for-byte except
`daemon::next_revision` (now `pub`) and four `SendFailure` assertions that moved
from `diagnostics` into `apps/bloom-tui/tests/send_failure_reasons.rs`.
`App::handle_key` and `App::handle_mouse` keep their signatures as one-line
wrappers over `handle_key_input` and `handle_mouse_input`; outside those
wrappers and its tests, `app.rs` no longer names crossterm types. The client
crate has no `ratatui`, `crossterm` or GUI dependency.

Verified with synthetic checks only: workspace all-target tests (928, up from
918 by the converter, input-helper and relocated tests), Tokyo-timezone TUI and
client tests, strict Clippy, formatting, the source guard with the moves staged
as renames, and the stateful fake-daemon fixture suite. The actual-PTY input,
messaging, reading and launcher suites have not run: the session that did the
work could not open PTYs.

---

## A: session and reading core

Move `apps/bloom-tui/src/{daemon,startup,transcript}.rs` to
`crates/bloom-client/src/`. `daemon` and `startup` depend on each other;
`transcript` holds message/row reading anchors that any renderer can measure in
its own row units.

- Declare the modules in `bloom-client/src/lib.rs`; replace their `pub mod`
  lines in `bloom-tui/src/lib.rs` with `pub use bloom_client::{...}` re-exports.
- Items the TUI uses across the crate boundary become `pub`, at least
  `daemon::next_revision`. Do not widen anything else without need.
- Module unit tests move with their modules and keep passing.

Acceptance: no behaviour change; the epic gates pass.

## B: drafts, preferences and diagnostics

Move `apps/bloom-tui/src/{drafts,config,diagnostics}.rs` to
`crates/bloom-client/src/`, with re-exports as in A.

- `config` stores local preferences (nicknames, titles, hidden chats, theme,
  read markers) that a windowed client also needs. Keep the file format,
  location and private permissions identical.
- One `diagnostics` test asserts through `bloom_tui::app::SendFailure`, which
  stays in the TUI. Move that assertion to a TUI integration test rather than
  making the core depend on the app.

Acceptance: no behaviour or file-format change; the epic gates pass.

## C: renderer-neutral input events

Fill `crates/bloom-client/src/input.rs` with key and mouse types that carry
everything `App` reads from crossterm events today (key code, modifiers, event
kind, mouse kind/button and position). Add crossterm-to-neutral conversion in
the TUI. `App::handle_key` and `App::handle_mouse` keep their current
signatures as thin wrappers that convert and call input-neutral entry points,
so existing callers and tests are unchanged.

- Conversion is lossless for every field `App` uses; unknown keys map to an
  explicit `Other`/unsupported variant rather than to a real key.
- Unit tests cover the conversion of every key and mouse kind `App` handles.

Acceptance: `App`'s dispatch logic matches only neutral types outside the
wrappers; no behaviour change; the epic gates pass.

---

## Step 2 issues (in progress)

Order: **D and F can run concurrently; E needs D; G needs E and F.**

- [x] D: send-attempt state machine in the core
- [x] E: wire `App` to the outbox (after D)
- [x] F: GPUI client skeleton (concurrent with D)
- [x] G: GPUI sending and launcher flag (after E and F)

### D: send-attempt state machine in the core

New file `crates/bloom-client/src/outbox.rs` plus one `pub mod outbox;` line.
No `app.rs` edits. A renderer-neutral, generic state machine
(`Outbox<Owner, Origin>`; `Origin` stands in for the TUI's `Focus`, which must
not enter the core): attempt allocation, at most one text send in flight,
begin/finish/receipt correlated by attempt ID (stale results ignored), explicit
uncertainty that is never retried automatically, the recovery record, and
parked bodies kept until acknowledgment. Model it on `App::begin_send`,
`finish_send`, `finish_send_receipt`, `mark_pending_send_uncertain`,
`park_send_draft` and `RecoveryDraft`, `SendFeedback`, `SendFailure`.
Acceptance: unit tests for every invariant above; epic gates pass.

### E: wire `App` to the outbox (after D)

Owns `apps/bloom-tui/src/app.rs`, `main.rs`, and the test lines that read
`pending_send_attempt`, `recoverable_send`, `next_send_attempt`,
`send_feedback` or parked sends (about 28 lines in `interaction.rs`,
`input_safety.rs`, `ui_render.rs`, `daemon_session.rs`). Move `SendFailure`,
`SendFeedback`, `SendPhase` into the core with re-exports. No behaviour change.
Acceptance: epic gates plus all actual-PTY suites, since this is the send path.

### F: GPUI client skeleton (concurrent with D)

New `apps/bloom-gpui`, a **separate Cargo workspace** like `spike/gpui`, not a
root workspace member: GPUI 0.2.2 needs `libc` 0.2.186 or older (its `xattr`
uses `libc::ENOATTR`) while the root lock is on 0.2.189, and root CI must not
need GUI system libraries. Path dependencies on `bloom-client`, `bloom-ipc` and
`bloom-domain`. Read-only first: connect with `bloom_client::daemon` to a
socket given explicitly, show the chat list and the selected transcript, using
the spike's layout. Run tokio on a background thread and bridge to GPUI with
channels. Test only against `scripts/stateful-fake-daemon.py` with an isolated
socket directory; never the real daemon. Needs an environment with
X11/Wayland development headers (the nono sandbox blocks `/usr/include`).

### G: GPUI sending and launcher flag (after E and F)

Sends through the outbox with the same recipient ownership, readiness gating,
blocked-chat refusal and uncertainty wording as the TUI; an opt-in
`bloom --gui` launch path. Then step 3.

### Result (D, E, F and G)

D landed as `crates/bloom-client/src/outbox.rs` with the single `pub mod outbox;`
line in `lib.rs`. It defines renderer-neutral `SendFailure`, `SendFeedback`,
`SendPhase`, generic `Outbox<Owner, Origin>` state and parked/recovery records.
Its 20 unit tests cover attempt allocation, single in-flight refusal, stale
finish/receipt rejection, explicit uncertainty without retry, parked bodies
until acknowledgment, immediate and deferred recovery, and accepted-receipt
navigation. No Cargo or visibility changes were needed; `bloom-client` now has
80 tests.

F landed as `apps/bloom-gpui/`, a separate Cargo workspace pinned to
`gpui = 0.2.2` and `libc = 0.2.186`, not a root workspace member. It requires an
explicit `--socket` path (no default or discovery), connects read-only through
`bloom_client::daemon`, bridges a Tokio worker thread to GPUI over channels, and
renders the conversation list and selected transcript in the spike layout with
a disabled composer. Its 11 tests cover argument parsing, model conversion,
bridge failure, and a synthetic `scripts/stateful-fake-daemon.py` load using an
isolated temporary socket and store; the fixture store is asserted unchanged.

Verified on the integrated tree for D and F: workspace all-target tests,
Tokyo-timezone TUI and client tests, strict workspace Clippy, formatting, source
guard, and `cargo tree -p bloom-client -e normal` (no terminal or GUI
dependencies); plus GPUI workspace check, 11 tests, strict Clippy, formatting
and build.

E wired `App` to `Outbox<DraftOwner, Focus>`, moved `SendFailure`,
`SendFeedback` and `SendPhase` to the core re-exports, kept TUI aliases for the
generic recovery and start-navigation records, and replaced the duplicate
feedback, recovery, parked and deferred-send fields with `App.outbox`. Only
`app.rs`, `main.rs`, the send-state accessors in `composer_feedback` (`ui.rs`)
and the measured send-state test lines changed. `App::handle_key` and the shell
behaviour remain unchanged. Verified on the integrated tree: workspace
all-target tests (946 passed, 2 ignored), Tokyo-timezone TUI (475) and client
(80) tests, strict workspace Clippy, formatting, source guard, dependency tree,
rebuilt `bloom-tui`, and all synthetic/actual-PTY suites: stateful fake daemon
69, input 16, messaging 8, reading 26, launcher 20. No live engine or account
was used.

G extended `apps/bloom-gpui` with existing-conversation text sending through
`Outbox<ConversationId, SendOrigin>`, per-conversation drafts, readiness,
session, read-only and scoped blocked-chat gating with the TUI's refusal and
uncertainty wording, explicit recovery without automatic retry, live message
updates, and an editable composer. It added 21 GPUI tests (32 total: 24 library,
2 binary, 6 synthetic fake-daemon integration tests). The opt-in
`bloom --gui` launcher path starts or reuses the daemon, locates `bloom-gpui`
next to `bloom` or on PATH, passes the explicit `--socket` argument, forwards
termination and stops only an owned daemon; launcher tests grew to 9 Rust
integration tests and 26 actual-binary E2E tests. No live engine or account was
used. The GUI window has build and headless fixture coverage, not manual IME,
selection, presented-frame or accessibility validation, which remain step 3.

Final integrated-tree gates: workspace all-target tests (952 passed, 2
ignored), Tokyo-timezone TUI (481) and client (80) tests, strict workspace
Clippy, formatting, source guard, dependency tree, rebuilt `bloom-tui`, the GPUI
workspace check/test/32 tests/Clippy/formatting/build, and the five
synthetic/actual-PTY suites (69 stateful fake daemon, 16 input, 8 messaging, 26
reading, 26 launcher).

A later GPUI follow-up added actual new-conversation composition and sending:
`DraftOwner::{Conversation, NewChat}` in the shared outbox path, a two-step
recipient-address then body flow with `Esc` cancel/back preserving the selected
chat draft, `BloomClient::start_conversation` IPC, readiness/session/read-only
gating with TUI refusal wording, immediate or deferred recovery, and a bridge
refresh that resolves the created/reused conversation by normalized address and
the returned message id before updating selection/list/transcript. Synthetic
unit and fake-daemon tests cover success, existing-address reuse, empty/refused
input, `--reject-first-start` explicit retry and deferred recovery, and
switched-chat non-retargeting. GPUI workspace gates pass with 68 tests (32
library, 25 binary, 11 fake-daemon integration) at that checkpoint. This is
synthetic/headless evidence only; the GPUI client remains unsupported and the
step 3 blockers above remain open. A later preview-parity polish pass added a
shared background behind a translucent rail, stacked mobile section strips with
selected-section default expansion, hidden mobile thread metadata, a floating
composer overlay with gradient/shadow/focus styling and preview copy, explicit
typography, hover states and a dynamic native window title, covered by focused
pure tests (78 GPUI tests total: 35 binary, 32 library, 11 fake-daemon
integration) without changing send/refusal/recovery behavior; six private
synthetic captures were reviewed against the previews while manual IME,
selection and interactive validation limits remain.

The 2026-12-16 migration moved `apps/bloom-gpui` to `gpui = "=0.3.0"` and
`gpui_platform = "=0.3.0"` on project-pinned Rust 1.100.0, preserving the 78
existing tests and adding AccessKit semantics (roles/names/states/actions,
accessible inputs, virtualized transcript list items, and status/recovery
semantics) plus three helper tests (81 total). An isolated headless run of the
real migrated app against the synthetic fake daemon exposed an AT-SPI tree with
application/frame, navigation controls, conversation list, transcript messages,
message composer entry/Send button and status. The refreshed notice bundle has
641 GPUI packages, 349 notice files and 55 GPUI fallbacks (103 combined Rust
fallbacks). A full local reproduction of `.github/workflows/check.yml` passed
on pushed branch commit `2abb266`: source guard, root workspace (955 tests,
2 ignored), PTY suites (launcher 29/stateful 69/input 16/messaging 8/reading
26), staging smoke (21 run, 1 skipped), Tokyo TUI (484), GPUI (81), Dart 115,
and all formatting/strict Clippy/analyze/build checks. No live
daemon/engine/account was used; manual screen-reader
interaction, manual IME/selection, presented-frame timing, preview owner
decisions and legal review remain open.

## Step 3 (before calling the GPUI client supported)

Presented-frame timing, manual IME and selection validation, accessibility,
comparison against `design/previews/gpui-*.png`, and packaging review. See
[the step 3 validation record](gpui-validation.md) for evidence and blockers.

- [ ] Presented-frame timing: blocked by GPUI 0.2.2 and 0.3.0 lacking a
      presented-frame callback or compositor presentation timestamp; only frame
      pacing and pre-present callbacks exist, and 0.3.0's profiler times
      submission only.
- [ ] Manual IME and selection validation: not run manually; this session has
      no input method service or input-injection tool. Seven `EditorState`
      selection/marked-text/UTF-16 tests now cover the synthetic logic, but
      platform behaviour remains unverified.
- [x] Accessibility: resolved for platform tree semantics by migrating to GPUI
      0.3.0 / Rust 1.100.0 and adding AccessKit semantics. The real migrated app
      under an isolated synthetic headless session exposes an AT-SPI tree with
      application/frame, navigation controls, conversation list, transcript
      list/message items, message composer entry/Send and status; High contrast/
      `NO_COLOR` and WCAG contrast tests remain. Manual screen-reader
      interaction/action conformance remains a validation limit, not a missing
      toolkit API.
- [ ] Comparison against `design/previews/gpui-*.png`: performed with synthetic
      captures; follow-ups now match the desktop/mobile thread structure,
      palette, avatars, centered transcript, floating composer, home/landing
      scene, local conversation search/empty state, collapsible Group/Direct
      rail sections with counts, a New chat control with two-step recipient/body
      composition and actual daemon `start_conversation` creation (synthetic
      tests only), and a custom background picker/drop with reset. Exact
      Friends/Family/Studio folder names, exact artwork, bundled fonts, the
      custom-background preview source image, the attachment `+` flow and a
      default home initial view remain absent or owner decisions, so parity is
      not complete. A later polish pass reduced safe visual/structural gaps with
      synthetic/headless evidence only.
- [x] Packaging review and follow-up: performed; optional GPUI wrapper
      (`scripts/bloom --gui`), `stage-prefix --with-gui`, optional
      `bloom --doctor` check, README/packaging plan updates, a separate CI
      `gpui` job and a regenerated 641-package GPUI notice manifest (349 notice
      files, 55 GPUI fallbacks, 103 combined) are
      implemented and verified synthetically. A synthetic staged-prefix smoke
      with all four real built binaries now passes (manifest/modes/digests,
      staged doctor checks, optional `bloom-gpui` warn, required `bloomd`
      failure, and a staged `bloom-gpui --socket` headless launch against the
      synthetic daemon). Legal/licensing review of the expanded bundle and any
      live engine/registration staged-install smoke remain open before
      distribution.

The step 3 gates are not accepted yet; keep the TUI supported and do not call
the GPUI client supported.

## Orchestrator runbook

- **Base state:** step 1 and the earlier identity, readiness and styling work
  are committed on branch `client-core-step-1` (2026-12-15). Start writer
  worktrees from that branch, not from `main`.
- **Ownership:** one writer per file; integrate `lib.rs`/`Cargo.toml` line
  additions by hand. Review every diff yourself before merging; agent reports
  are not verification.
- **Gates (serialize them):** the AGENTS.md commands, plus
  `TZ=Asia/Tokyo cargo test -p bloom-client` and
  `cargo tree -p bloom-client -e normal` showing no `ratatui`, `crossterm` or
  GUI crate. `scripts/check-sources` reads the git index, so stage file moves
  (`git add -A crates/bloom-client apps/bloom-tui`) before running it.
- **Sandbox limits seen in this environment:** no PTY devices (the Python PTY
  suites cannot run), no `gh` config, no `/usr/include`, no shell heredocs.
- **Safety:** AGENTS.md rules apply to every agent: no live `bloom`/`bloomd`,
  synthetic fixtures and isolated sockets only, no state-changing git commands
  by agents.
