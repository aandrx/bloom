# Bloom system design

**Status: current implementation summary with explicitly labeled future work.** This replaces the early direct-transport architecture proposal. See [handoff](handoff.md), [status](status.md), and the [roadmap](implementation-plan.md).

## Purpose

A trustworthy keyboard-first Linux messenger with a Bloom-owned terminal UI, restrained visual hierarchy and local encrypted storage. The current transport reuses the user-installed OpenBubbles engine and registration. No Bloom-hosted relay is required. Independent registration remains blocked; no one-time-Mac bootstrap or renewal guarantee is established for that independent route.

Safety priorities: exact recipient identity, preserved drafts, persistence before inbound fanout, no automatic uncertain-send retries, explicit capability boundaries, and fail-closed key handling. Static desktop/mobile mockups are references, not implemented clients.

## Current architecture

```text
bloom launcher
  starts bloomd if needed and runs bloom-tui

bloom-tui (Rust/ratatui)
  App + composer + renderer + hitboxes + diagnostics
       |
       | authenticated local Unix socket, versioned bounded frames
       v
bloomd (Rust)
  IPC dispatch + Service + session/supervisor
  encrypted SQLite store + keychain-backed key
       |
       | child stdio: version-1 newline-delimited JSON
       v
headless Dart sidecar
  pinned generated Flutter Rust Bridge bindings
       |
       | runtime-loaded library, exclusive existing registration
       v
user-installed OpenBubbles engine
```

The TUI does not open the database, engine or credentials. The engine library stays external and is not linked into MIT Rust crates. CI requires the normal daemon dependency graph to remain free of `rustpush`; generated public bindings are pinned and attributed separately. A process boundary does not by itself settle redistribution rights for external dependencies.

## Workspace

- `bloom-domain`: transport-scoped IDs, handles, conversations, messages/parts, delivery/session states and capabilities.
- `bloom-ipc`: wire types, bounded framing, client and subscription APIs.
- `bloom-transport`: transport abstraction and synthetic transport/conformance support.
- `bloom-secrets`: secret-store abstraction and OS keyring integration.
- `bloomd`: engine adapter, encrypted store, IPC server, service, supervisor and daemon executable.
- `bloom-tui`: UI/client library plus `bloom-tui` and installed `bloom` executables.
- `bloom-core`: retained legacy foundation; current TUI uses Bloom IPC, not Matrix.
- `spike/matrix`: excluded synthetic research proof, not product architecture.

An opt-in, unsupported GPUI client lives in the separate `apps/bloom-gpui` Cargo workspace (not a root workspace member), built on the shared `bloom-client` core and launched with explicit `--socket` or `bloom --gui`; step 3 validation is not passed. It targets GPUI 0.3.0 / `gpui_platform` 0.3.0 on Rust 1.100.0 with AccessKit semantics and an isolated synthetic AT-SPI tree, while manual IME, presented-frame timing, preview decisions and legal review remain open. There is no Mac bridge or distributed independent direct adapter in this layout. Historical proposals must not be mistaken for existing crates.

## Identity and sends

IDs are scoped by transport. Display titles/nicknames do not change routing identity. Direct-chat reconciliation requires exact, justified normalized participant identity; groups or ambiguous identities are not guessed into a merge. A scheme-less phone-shaped handle has the same identity key as its exact `tel:` form; a missing `+` or country code is never supplied. Aliases preserve stable local identity/history and preferences; tests exercise selection and draft migration.

Starting a conversation reuses a validated matching direct conversation, never a group that happens to contain the recipient. Engine handles are normalized idempotently (`mailto:`/`tel:`) and passed without double prefixes. Group text targets all recipients only when the sidecar advertises recipient-list support; generic capability declarations are conservative. Non-text outbound content is rejected rather than silently stripped.

Transport/IPC acceptance is not delivery. Delivery labels come from events. TUI attempt IDs and accepted-message-ID correlation prevent late results from overwriting new composition or navigating to a guessed new chat. Failure snapshots remain in memory and recovery is explicit; ambiguous timeouts/disconnects require checking the conversation before retrying. Durable encrypted send intents and restart-safe late confirmation reconciliation remain future work.

## Persistence and event flow

The real schema is versioned and stores serialized conversation/message domain data in encrypted SQLite tables with ordering indexes; `apps/bloomd/src/store/mod.rs` defines it. Do not implement migrations from an obsolete normalized-table proposal. Domain attachment/reaction fields do not establish attachment storage or rich-message workflows.

The database key comes from the secret store. Provision a key only for a new database. An existing database with a missing key returns `ExistingDatabaseKeyMissing`; never replace its key, fall back to plaintext, or delete the database as recovery.

Engine events enter the daemon's bounded event path, are persisted, and then fan out to IPC subscribers. Duplicate messages upsert by message ID. After IPC reconnect the client subscribes/resnapshots and preserves revision ordering; visible history reconciles every five seconds. The TUI opens the latest 200 stored messages and asks for the previous keyset page when the reader reaches the oldest loaded row. Paged history is kept in the session up to a bounded budget and survives reconciliation for that chat; a chat the user never paged still replaces wholesale. Remote historical import is absent.

Outbound sends first await engine acceptance, then persist the outgoing message as Sent and publish it before returning the accepted ID. There is no durable pre-send intent. A local persistence failure after remote acceptance cannot undo that send and must not justify automatic retry.

Conversation metadata refresh is a separate operation with a correlated result. A successful remote listing whose only row persistence errors are identity conflicts produces limited readiness with a bounded identity-conflict reason. Conflicting rows are rejected; the local TUI view may open in read-only mode after explicit confirmation, without opening the daemon send gate. `/sync` cannot recover a message absent from the local store. The UI's two-second event-quiet activity indicator is not a daemon-defined archive completion signal.

## Lifecycle and concurrency

The daemon claims its private IPC socket before starting the engine child. Peer identity, private socket parent, and bounded protocol framing are enforced. The socket does not own the registration. Before loading the engine, the Dart sidecar takes a nonblocking exclusive OS lock on the canonical registration directory. The sidecar process holds the lock through shutdown until it exits, even if the daemon has already removed its socket. Other Bloom sidecars using this lock cannot open the same directory through a different socket or a symlink. Keep OpenBubbles and older sidecars closed: they do not participate in the lock.

IPC carries an explicit protocol version byte. It is currently 12. Version 11 adds bounded readiness and manual-sync outcomes for identity conflicts. Version 12 scopes a conflict-only listing whose rejected chats resolve to at most 64 conversation IDs: readiness opens normally, lists those IDs, and text sends, attachment sends and new chats resolving to them fail with `ConversationBlocked` before preparation, upload or the engine, listing-time identity linking stays off as it does for the closed gate, and manual sync reports only persisted rows; more or unresolvable conflicts keep the version 11 closed gate. Version 2 added a keyset `before` cursor, version 3 added local message-content search, version 4 added exact message context capped at 200 rows, version 5 added optional exact participant scope, and version 6 guaranteed search over stored text and explicitly reported attachment filenames without changing the hit DTO. Version 7 adds typed durable-draft save/load/delete operations; the daemon owns timestamps, stale revisions are explicit outcomes, and draft bodies remain inside bounded authenticated frames. Version 8 adds an opaque attachment fetch request and typed cached-path result; the sidecar chooses the cache path, the daemon rejects relative or parent-traversal results, and no MMCS key, signature, URL, object ID or content enters IPC or logs. Version 9 adds typed outbound attachment send; the daemon validates one local file, the sidecar uploads it, and the result reuses the typed send response. It prevents a new UI from silently relying on an older body-only daemon. Version 10 adds a revisioned readiness request and matching event, with a monotonic revision so a client can discard an older snapshot, plus a daemon-enforced send gate that rejects text sends, new chats and attachment sends with `NotReady` before any upload or store mutation while the required startup refresh is not sendable. Readiness describes local startup state only; it is not delivery, archive or remote-account proof. Matching text takes priority within each message; otherwise the first matching filename yields an escaped `Filename: ` excerpt. Names are metadata, not file paths or transfer references. Search never reads file contents or queries the engine or phone; Ctrl+F or `/search` opens it, and opening an unloaded hit uses the exact context lookup rather than accumulating intermediate history. Participant scope is transport plus an exact stored handle, not a label or sender constraint. Canonical conversation membership is checked before the hit limit, within the same global newest-20,000-row scan bound. The TUI captures scope with each search action and invalidates old results when scope changes. Exact-context target membership is checked against the canonical conversation and its aliases; results include the target and bounded older/newer neighbors under the store ordering. Oversized responses return a bounded Internal error without writing a partial frame. A peer that disagrees on the version is rejected when the frame is read rather than having fields silently ignored; the launcher and the documented `cargo install` steps build the launcher, daemon and TUI executables from the same tree, though the TUI and daemon version bytes must still match at run time. Because the launcher reuses a daemon that is already listening, an upgraded TUI talking to a daemon left over from an earlier build fails closed until that daemon is restarted; a request may surface as unavailable or uncertain because the older daemon rejects the frame before parsing it. Version 9 is required for `/attach`. The transcript sends that cursor when the reader reaches the oldest loaded row.

The engine adapter rejects malformed/oversized output, fails pending waiters on stream failure and reaps the old child. Clean shutdown drains forwarding and persistence within bounds; it does not simply abort the store consumer. The launcher grants a 30-second daemon stop budget to cover drain stages, then forces termination/reaps if necessary. Signals during startup and active TUI operation clean up owned children. Pre-existing daemons are not terminated by a reusing launcher. Original terminal modes are restored on launcher exit.

Automatic engine-generation recovery is implemented after a successfully started child fails. The daemon drains and joins the old generation, reaps its child, waits under a bounded retry policy, constructs a fresh generation, and swaps the service's engine slot only after the replacement starts. A generation must remain stable for 60 seconds before the retry budget resets, so crash loops eventually give up. Initial start failure remains fatal, shutdown cancels recovery, and uncertain sends are never replayed. A synthetic real-child test proves replacement, and one authorized live probe replaced the real Dart sidecar child with a new active session after 0.42 s. A separate [live daemon restart check](status.md#live-daemon-restart) verified clean shutdown and startup on the same isolated encrypted store. Delivery after recovery, repeated deaths, renewal and ABI remain unverified.

## UI architecture

`App` owns interaction state, draft ownership and recovery. Drafts preserve text, cursor, paste provenance and uncertainty; new-chat keys include exact recipient context. A pure 300 ms coordinator saves and deletes through daemon IPC v7, one operation at a time, with save-before-delete alias safety; a submitted body stays parked until acknowledgment and is cleared only after success. Transient panels suspend composition and restore only the correct owner. Preferences store display settings/labels, not plaintext drafts. Local read positions also store conversation and message IDs plus timestamps in the private but unencrypted TUI config. They advance after a latest transcript is successfully drawn, not on snapshot receipt, and merge monotonically across identity aliases. Badges count loaded incoming messages only; no marker means unknown unread state. This metadata has no automatic expiry and is never sent as a read receipt.

`composer.rs` wraps extended graphemes and maps cursor geometry. `ui.rs` returns hitboxes from the same frame it draws. The terminal loop owns a bounded session-only transcript layout cache; unchanged layouts reuse exact ratatui geometry and paint only visible logical lines, without mutating App. `main.rs` routes input and asynchronous events/results through a coalescing `RedrawScheduler` capped at 120 FPS; animation ticks are 33 ms. See [rendering internals](tui-internals.md). Deep search results use a separate session-only context buffer with a request generation and target identity. The formatter, layout-cache key, and viewport share the active-message accessor. Normal snapshots and events still update normal history; End or Latest drops the context and ignores late replies. Context frames do not advance local read markers. See [deep-search design and acceptance](deep-search-navigation.md).

## Security and capability boundaries

- Never log message bodies, recipient IDs, raw protocol payloads or secrets in TUI diagnostics. Those logs are private, bounded and allowlisted.
- Launcher daemon logs are private, but external engine stderr is not governed by the TUI allowlist; review it before sharing.
- Engine startup reads/writes registration and consumes pushes. Only synthetic fixtures run by default. Live tests require fresh explicit authorization and safe durable capture.
- No engine binary vendoring or generated-binding hand edits. Matching engine version/content hash is required.
- No Bloom-owned authentication, registration or account recovery. Current state labels do not prove renewal support.
- Inbound built-in reactions are mapped, persisted, and rendered as aggregate counts. Inbound text edits and whole-body unsends are also mapped and applied transactionally, using engine part identities persisted in the encrypted store; ambiguous legacy rows and partial multipart unsends are skipped. The transport advertises no outbound reaction, edit, or unsend capability and has no send operation for them. There is no attachment transfer UI, authoritative unread total for all conversations, remote read-state authority, or complete archive support.

## Future surfaces and transports

The GPUI client is another daemon client and uses the extracted renderer-neutral core/outbox rather than copying ratatui-specific App state. It remains unsupported pending step 3 validation ([GPUI validation](gpui-validation.md)); its platform accessibility tree is verified on synthetic data, while manual assistive-technology use, IME, presented-frame and legal gates remain open. Mac relay and independent transport remain separate proposals. [IDS validation gate](ids-validation-gate.md) defines what would unlock independent registration; installed-engine success does not unlock it.

## Verification

[Handoff](handoff.md) supplies repeatable commands; [iteration review](iteration-review.md) records completed fixes and the parent critique. Unit/render tests, fake-sidecar daemon tests, actual PTY flows and actual launcher subprocess tests cover different boundaries. None substitute for current authorized live send/receive/restart/renewal evidence. Historical live runs remain in [engine sidecar evidence](engine-sidecar.md).
