# Standalone packaging plan

Status: design with phase 1 implemented. `bloom --doctor` is accepted; phases 2 to 4 remain unimplemented. Optional GPUI packaging additions are implemented while the GPUI client remains unsupported pending step 3 validation. Nothing here bundles the engine or claims Cargo alone is sufficient.

## What an install must provide today

- Three Rust binaries: `bloom`, `bloom-tui`, `bloomd` (`README.md:62-68`).
- An optional fourth binary, `bloom-gpui`, only when the operator opts in with
  `scripts/stage-prefix --with-gui` or installs it explicitly. It is not required
  and the GPUI client is not a supported client.
- A Dart runtime and an owned sidecar script that has run `dart pub get` (`README.md:23-35`, `ext/bloom-engine-sidecar/README.md:30-34`).
- An existing OpenBubbles registration and its engine library, plus the state directory (`apps/bloomd/src/config.rs:55-77`).
- Environment or discovery for `BLOOM_ENGINE_STATE`, `BLOOM_ENGINE_LIBRARY`, and `BLOOM_ENGINE_SCRIPT`; `BLOOM_DART_EXECUTABLE` is optional with fallbacks (`config.rs:93-170`).

The launcher finds companion binaries next to itself and then on `PATH` (`apps/bloom-tui/src/launcher.rs:50-84`). The daemon finds the sidecar next to `bin/` as `bloom-engine/bloom_engine.dart`, otherwise at the repository path compiled from `CARGO_MANIFEST_DIR` (`config.rs:79-91`). The engine library is located through `flatpak info --show-location` (`config.rs:64-77`). The installed launcher does not read `.env`; only the repository script does (`README.md:66`, `scripts/bloom:13-19`).

Licensing boundary: the engine is loaded at runtime and must not be bundled or vendored; SSPL and closed components stay process-separated; no MIT crate may depend on `rustpush`. Generated bindings are Apache-2.0 OpenBubbles output, regenerated only by the refresh tool (`ATTRIBUTION:1-3`, `ext/bloom-engine-sidecar/README.md:6-16`).

Existing launcher tests use stub children only. Nothing tests a hidden checkout, a missing Dart runtime, or a real daemon (`scripts/test-launcher-e2e.py:95-226`).

## Design

### Layout

One canonical prefix layout, resolved from the running executable:

```
<prefix>/bin/bloom
<prefix>/bin/bloom-tui
<prefix>/bin/bloomd
<prefix>/bin/bloom-gpui                         (optional opt-in, unsupported)
<prefix>/share/bloom/engine/bloom_engine.dart   (optional owned payload)
```

Resolution order stays: explicit environment, then `<prefix>` layout, then the legacy sibling `bloom-engine/` directory, then the compiled repository path. Environment always wins, so an operator can point at a sidecar elsewhere.

### Diagnostics first

`bloom --doctor` reports, without starting the daemon or engine:

- companion binaries present and executable;
- sidecar script resolved and readable;
- engine library and state directory resolved;
- Dart executable resolved, with its version when it can be read;
- socket path, store path, and whether a daemon is already listening.

Each check prints one allowlisted line with pass, fail, and the resolution source. Exit status is non-zero when a required check fails. It prints no message bodies, handles, or account data. This is the first unit because it turns today's silent discovery rules into something testable.

### Remaining phases

1. Doctor command: accepted. `bloom --doctor` prints one line per check and exits non-zero only when a required check fails. It starts no daemon or engine, runs only a read-only `flatpak info` lookup, and probes the socket with a connect and no request bytes. Extra arguments after `--doctor` are rejected with exit 2 instead of falling through to a client start. Verified with 126 library, 9 binary, and 120 render tests, strict Clippy, formatting, source guard, build, and a real run on this machine that reported nine passing checks. Review found no defects in the first pass and two low issues in a second pass. Fixed: a missing executable parent no longer skips the repository fallback and produces a false failure. The doctor socket mismatch was fixed next: the daemon, launcher, TUI, and doctor now share `bloom_ipc` resolution, and the doctor prints which source won. A live run with only `BLOOM_SOCKET` set reports that alias path. No packaged install was exercised.
2. Compiled-in layout fallback in daemon configuration, with fake prefixes and a hidden checkout: accepted. The shared resolver lives in `bloom_ipc`, the daemon and doctor both use it, the doctor canonicalises the discovered `bloomd` path so a symlinked install derives the same prefix as the daemon's `/proc/self/exe`, and unusable env values follow the daemon's trimmed UTF-8 rule. Verified with 33 bloom-ipc tests, the bloomd and bloom-tui suites, workspace Clippy, formatting, source guard, diff check, builds, and a doctor run that still resolves the checkout here. Review found no defect after the symlink fix. Design, corrected by review: the pure resolver lives in `bloom_ipc`, not `bloomd`, because `bloom-tui` does not depend on `bloomd` and adding that edge is unnecessary. It takes the resolved `bloomd` executable path, the env value, and the checkout path, and returns the sidecar script in this order: a usable `BLOOM_ENGINE_SCRIPT`, then `<bloomd>/../share/bloom/engine/bloom_engine.dart`, then the legacy `<bloomd>/bloom-engine/bloom_engine.dart`, then the checkout path. The prefix derives from the resolved daemon binary, so launcher and daemon agree even if the launcher lives elsewhere. "Usable" means what the daemon already enforces: trimmed non-empty and valid UTF-8; the doctor adopts that same rule instead of its current `var_os` plus empty-only check. Engine library and state discovery stay Flatpak-based, and the layout adds no bundling. Tests use fake prefixes and a fake executable path, with no real install, sidecar, or engine.
3. Staging script: accepted. `scripts/stage-prefix` and `scripts/test-staging.py` implement the design. Review found and fixed versioned shared-library detection (`.so.1` was slipping through), added refusal tests for a shared library and an engine library inside the prefix, made a file-at-the-prefix path a clean refusal, sanitised attribution values, and stopped the test harness from inheriting `BLOOM_ENGINE_LIBRARY`. 13 tests pass, plus source and diff checks. Staging is not atomic: a mid-copy failure leaves a partial prefix with no manifest, and no rollback claim is made. No real install, engine, or distribution claim was exercised. Original design: `scripts/stage-prefix` takes `--bin-dir`, `--prefix`, optional `--with-sidecar`, and `--dry-run`. It copies `bloom`, `bloom-tui`, and `bloomd` into `<prefix>/bin`, and with `--with-sidecar` copies the owned Dart sidecar sources (`bin/`, `lib/`, `pubspec.*`, `ATTRIBUTION`) into `<prefix>/share/bloom/engine`, never the engine library and never a `.dart_tool` cache, because a build-machine package config is not portable. It refuses a non-empty prefix unless `--force`, and always refuses a prefix inside the source tree, a prefix that already holds state or registration data, and any target where the engine library would land inside the prefix, because that would look like bundling. It writes a manifest of copied paths, SHA-256 digests, and the sidecar `ATTRIBUTION` engine tag or commit, never state, registration, or absolute personal paths. It sets `0755` on binaries and sidecar sources and prints the environment the operator must export. It performs no network access, no `dart pub get`, and starts nothing. The post-install step `dart pub get` stays explicit and documented. A Python test drives the script into temporary prefixes with fake binaries and a fake sidecar tree, covering the layout, the manifest, permission bits, refusal without `--force`, dry-run, and the no-engine rule. Not implemented yet; licensing review comes before any distribution claim.

   Staged-prefix doctor smoke: `scripts/test-staging.py` still runs its synthetic unit suite without a build, and it gains an opt-in smoke gated on `BLOOM_STAGING_LAUNCHER`, which CI sets to the freshly built `target/debug/bloom`. The smoke stages that real launcher with marker-writing fake `bloom-tui` and `bloomd` companions into a fresh synthetic prefix, then runs the staged `bloom --doctor` twice from an unrelated working directory with a private `HOME`, XDG directories, socket, store, engine library, engine state, and Dart fixture, an empty `PATH`, and `BLOOM_ENGINE_SCRIPT` unset. It requires exit 0, sibling companion checks, an installed-prefix sidecar with its exact staged path, and no store or socket creation and no companion or Dart execution. It then removes the staged `bloomd` and requires exit 1 with the named `companion bloomd` failure. This runs only `--doctor`: no daemon, engine, or sidecar starts, no registration or keychain is touched, and it makes no install, ABI, or licensing claim.
4. Authorized real-install check: attempted and NOT passed. The gate found a real integration bug: the resolver looked for `share/bloom/engine/bloom_engine.dart` while staging writes `share/bloom/engine/bin/bloom_engine.dart`, because the sidecar's relative imports require the `bin` and `lib` layout. The resolver and launcher test were corrected. With that fix, doctor passed, the staged sidecar was used, `dart pub get --offline` succeeded in the staged tree, and one daemon started, but no engine child appeared, so the TUI never became ready and the run ended in cleanup. No engine log survived because the temporary `XDG_DATA_HOME` was removed. No send, sync, history, registration change, or renewal occurred, and no Bloom process remained afterwards. Next attempt must preserve the daemon log and engine stderr in the temporary root before cleanup. Second attempt with log preservation: the daemon log is under `XDG_STATE_HOME/bloom/bloomd.log`, not the data home. The engine child did start, and the daemon recorded `engine sent an unparsable frame; closing engine connection`, so the staged sidecar produced stdout the daemon rejected; no engine stayed up and the TUI never became ready. The temporary store and its log were deleted after extracting only allowlisted daemon lines, because the live start can persist real pushes. Next step is to run the staged sidecar directly and capture its first stdout line, without a daemon, to identify the rejected output. That probe ran twice. Both times the staged sidecar emitted a valid `ready` JSON frame; one run also emitted several valid `inbound_message` frames, and no invalid line appeared. The daemon's unparsable-frame failure is therefore event-dependent and was not reproduced by short direct runs. Next diagnostic must be a long bounded capture that stores raw stdout only in a private temporary file and records structural metadata for the first invalid line, correlated with the daemon log, without printing payloads. The gate remains not passed.

Controlled retry: after forcing every temporary XDG directory to `0700`, which the launcher requires for its daemon log, a staged-prefix launch ran for 20 seconds with the daemon and an engine child both up, then shut down cleanly on SIGTERM. The earlier `exit 3` startup failure and the unparsable-frame line did not reproduce. That run did not wait for TUI readiness or assert socket creation, so it is evidence that the staged install can start and stop, not a passed gate. Both earlier faults are now treated as intermittent and environment-sensitive until reproduced. No process remained afterwards and the temporary store, which could contain real pushes, was deleted.

Long direct capture: 300 seconds of staged sidecar stdout produced 267 lines, every one valid UTF-8 JSON, with one `ready` and 266 `inbound_message` frames and no invalid line. Stderr stayed empty. Separately, closing stdin makes the sidecar emit `ready` and exit 0 within seconds, so a capture or launcher must keep stdin open. The unparsable-frame fault therefore needs a specific event or environment to appear and was not reproduced in steady state. A further direct capture with `--sync-chats` produced 602 valid lines (`ready`, 600 `conversation`, one `sync_result`) and no invalid line. All temporary roots were removed and no Bloom process remained.

Full gate attempt: the doctor passed, the socket appeared, and exactly one daemon ran, but no engine stayed up, and the daemon log again contained `engine sent an unparsable frame`. The fault therefore reproduces only when the daemon owns the child, not in direct captures, with or without chat sync. The temporary store was deleted and no process remained. Next unit: log a redacted structural summary of an unparsable line in `engine.rs` (byte length, first byte, printable ratio, whether it resembles a frame type, presence of NUL) and rerun. That diagnostic is implemented, with a unit test proving it prints no payload text. Rerun result: the daemon again rejected a frame and logged `len=768 first=0x38 printable=100% nul=false brace=false`. The line is 768 bytes of printable ASCII starting with `8`, so it is neither JSON nor a binary fragment and does not resemble any frame type. That pattern is consistent with a line split out of some other output rather than a malformed frame the sidecar intended to send. The gate remains not passed; the next step is to identify which writer emits a 768-byte printable line beginning with `8` and why it reaches stdout, without printing its content. The summary now also records digit, letter, and space counts plus an all-digits flag. A 90-second rerun did not reproduce the bad frame, so the character split is still unknown and will be recorded at the next occurrence. No process or temporary root remained. A bounded loop then ran eight full staged-prefix attempts, 644 seconds total, each with a fresh prefix, offline `pub get`, and a 60-second daemon window: the unparsable line never appeared, every temporary store was deleted, and no Bloom process remained. The trigger is therefore rarer than this launch path produces. The redacted summary stays in place for the next occurrence; the gate remains open. Containment implemented: the installed engine library contains `flexi_logger`, `env_logger` and `pretty_env_logger` writer paths, supporting the hypothesis that a linked logger emitted the 768-byte printable line rather than the sidecar's frame writer. The sidecar now prefixes every protocol line with the ASCII record separator, and the daemon treats unmarked non-JSON stdout as foreign output: it logs only its structure, skips up to 16 such lines, and still fails closed on a malformed marked frame. Unmarked JSON remains accepted for older sidecars and existing fixtures. Synthetic coverage emits a foreign line before valid frames and a marked malformed line afterward; 13 engine-sidecar tests, 59 Dart tests, workspace tests, strict Clippy, formatting and staging tests pass. This bounds the fault class. An authorized live staged-prefix rerun then passed both halves: the doctor reported nine checks with the sidecar resolved from the installed prefix; the first launch had one daemon, one engine and one TUI; a second launcher reused the daemon and added only a second TUI; cleanup left no socket or process. With the checkout hidden, a missing prefix sidecar, Dart and library each made doctor exit 1. At that time the original unparsable frame did not recur and the containment path was not exercised live, so the fault remained intermittent and ABI/licensing review remained open. The temporary store and logs were deleted; only structural evidence was kept.

Design: Preconditions: phases 1 to 3 accepted, both binaries and the sidecar staged into a fresh prefix, and explicit user approval for a live start. Before starting, verify one owner with `pgrep -af 'bloomd|bloom_engine'` returning nothing, OpenBubbles closed, and no socket at the chosen path; repeat the process check after exit and abort if any appears mid-run. A live start consumes real pushes, so the temporary Bloom store will contain real messages: delete it with the temporary data directory after the run and never copy, inspect, or share its contents. The prefix and bloom data are isolated through a temporary `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_DATA_HOME`, and socket path, but the engine registration itself is the real one and is never relocated, copied, or reset.

Run from an unrelated working directory with `PATH` and the environment pointing only at the staged prefix. Steps: run `bloom --doctor` and require every required check to pass with sources naming the prefix; start the staged `bloom` and confirm it reused the staged sidecar, not the checkout; start it a second time and confirm the listener is reused with one owner; exit and confirm terminal restoration, no surviving `bloomd` or TUI, no stale socket, and that the engine child stopped.

Then break one dependency at a time in a copy of the prefix and require a clean named failure without a partial start: sidecar missing, Dart missing, engine library missing. A version or ABI mismatch cannot be induced safely with the real engine, so it is recorded as unverified unless it occurs.

Evidence: command lines, doctor output, exit codes, process lists before and after, timings, and the reported engine/library version. Record compatibility as unverified rather than passing it. Include no message bodies, handles, account identifiers, credentials, or raw engine logs; engine logs sit outside the TUI allowlist and must be reviewed before any sharing. Forbidden here: sending, syncing, importing history, renewing, registration changes, copying the engine into the prefix, or leaving the daemon running. If any ownership check is ambiguous, abort and report rather than proceed.

4b rerun after the license, bundle, preflight and release-launcher changes (2026-10-27): the doctor reported nine checks with the sidecar resolved from the installed prefix; hidden-checkout missing sidecar, Dart and library each exited 1. The first launch had one daemon, one engine and one TUI at readiness; a second launcher reused the daemon and added one TUI, though that TUI still showed `Connecting` after 60 seconds; quitting the second left one daemon/engine/TUI, quitting the first left zero and removed the socket; the temporary root was deleted. The 768-byte unmarked line recurred and containment skipped it. Second-TUI follow-up (2026-10-27): the `Connecting` label is held until the initial snapshot and subscription complete. `list_conversations` re-read and decoded every conversation once per duplicate identity group, making that snapshot quadratic. A synthetic release benchmark with 1,000 duplicate direct groups (two rows each) spent 2.9 s per reconciliation and 8.8 s for the test's two reconciles, list and preview reads. The bulk path now reuses one loaded row set: reconciliation fell to 0.3 s and that benchmark to 3.9 s, with a 25-group idempotence regression and 212 daemon library tests passing. Per-conversation preview work remains. Fix commit `e11374b`. Authorized live rerun after the fix (2026-10-27, checkout release with temporary XDG/socket/store and the real registration): the first TUI reached `Chats`/`Active` in 3.47 s and the second in 0.43 s; the second launcher reused the daemon (daemon count stayed one) with two TUIs. Process snapshots briefly counted a second engine and one engine after the first TUI exited; after settling, no daemon, engine, TUI or socket remained, and the temporary root was deleted. No message was sent, no history was imported and no registration was changed. The second-client readiness caveat is closed. Follow-up isolated live launches found exactly one Dart engine process at readiness and after +2 s, and none after quit; the earlier extra count appeared only in rapid back-to-back harness runs and is attributed to a prior generation's teardown, not a duplicate sidecar. It remains a measurement limitation, not a reproduced duplicate. ABI remains unverified. ABI and licensing remain open.

4a root cause (2026-10-27): the 768-byte line is the upstream `rustpush` MMCS Ford branch's bare `println!("{}", encode_hex(&data));` at `src/icloud/mmcs.rs:1114`. It prints 384 bytes of decrypted Ford data as 768 hex characters, with no prefix or spaces; the observed 474 digit/294 letter split matches hex. The branch runs when an MMCS `AuthorizeGetResponse` contains a `ford_reference`; the line predates the installed app build in `5363f4f` (2025-12-25), and the installed library contains the `src/icloud/mmcs.rs` and `FordChunk` strings. Bloom's containment skips it and logs only structure; the fake-sidecar regression now exercises an exact 768-character line. Upstream PR [#41](https://github.com/OpenBubbles/rustpush/pull/41) (commit `f8f44fb`) removes both raw Ford prints; its local Linux release build passes, GitGuardian passes, and the GitHub Build workflow is `action_required` awaiting maintainer approval. The installed engine is unchanged until release and installation; containment remains.

### Socket environment alignment (implemented)

Observed mismatch: the TUI client and launcher resolved `BLOOM_SOCKET_PATH`, then `BLOOM_SOCKET`, then the runtime default, while the daemon read only `BLOOM_SOCKET_PATH`. Setting only `BLOOM_SOCKET` pointed the client at a socket the daemon never binds.

Decision: one resolver in `bloom_ipc`, used by the daemon, launcher, and TUI. Precedence is `BLOOM_SOCKET_PATH`, then `BLOOM_SOCKET`, then `default_socket_path()`. Blank or whitespace-only values are treated as unset, which matches how the daemon already behaved. The daemon gaining the alias is the only intended behaviour change. The doctor now uses a source-aware form of the same resolver: `bloom_ipc` returns the path plus which input won (`BLOOM_SOCKET_PATH`, the legacy `BLOOM_SOCKET`, or the runtime default), and the doctor prints that source. Duplicate parsing in the launcher is removed, so a doctor socket line can no longer describe a path the daemon would not bind.

### Optional GPUI packaging additions (implemented, client unsupported)

`apps/bloom-gpui` remains a separate Cargo workspace. The opt-in packaging path
now covers it without changing the default three-binary terminal installation:

- `scripts/bloom` accepts `--gui` combined with the default `--release` or with
  `--debug`. It builds `apps/bloom-gpui` in the same profile, copies its binary
  to `target/<profile>/bloom-gpui` beside the launcher, and execs
  `target/<profile>/bloom --gui` with the existing environment, `.env`, Dart and
  socket behavior. Duplicate, incompatible (including `--demo --gui`) and extra
  arguments are rejected with usage and exit 2.
- `scripts/stage-prefix` accepts `--with-gui`. With it, `bloom-gpui` must be
  present in `--bin-dir` and is staged to `<prefix>/bin/bloom-gpui` with mode
  `0755` and a manifest digest. Without the flag the layout, manifest and refusal
  rules are unchanged, and dry-run output and usage errors cover the option.
- `bloom --doctor` adds an optional `companion bloom-gpui` check through the
  existing sibling-then-`PATH` companion lookup. Present reports `ok`; absent
  reports a non-required `warn` and leaves exit status 0 with no `FAIL` line.
  Required `bloom-tui` and `bloomd` failures remain unchanged.
- `README.md` and `apps/bloom-gpui/README.md` document the checkout wrapper,
  installed build/place path, X11/Wayland build and runtime requirements, and
  that the client remains unsupported pending `docs/gpui-validation.md`.

Verified work record: synthetic tests only, with stub cargo, target binaries,
companions and daemon sockets; no live daemon, engine, registration, real
account or GPUI window was used. `cargo test -p bloom-tui --test launcher` passed
10 tests; `cargo test -p bloom-tui` passed 484 tests; workspace strict Clippy,
formatting and `cargo build -p bloom-tui` passed; `sh -n scripts/bloom` passed;
`scripts/test-staging.py` passed 20 tests including the staged-prefix doctor
smoke with `--with-gui` present, absent-optional warning, and required `bloomd`
removal failure; `scripts/test-launcher-e2e.py` passed 29 tests including the
wrapper `--gui` release/debug stub flows and option refusals. CI coverage (the
separate `gpui` workflow job) and third-party notice generation (712 GPUI
packages, 390 notice files, 56 fallbacks including CC0-1.0) are now implemented
and tested; legal/licensing review of the expanded bundle and a real
staged-install smoke remain open, and the GPUI client stays unsupported until
step 3 validation closes.

## B-4c release paperwork

[The 4c review](packaging-4c-release-paperwork.md) added the Bloom MIT LICENSE and the Apache-2.0 LICENSE/NOTICE for the vendored bindings. The Rust/Dart third-party notice bundle is generated and staged; distribution remains blocked by legal review of its fallbacks and compound notices, unresolved SSPL/closed-engine obligations, and an exact-tag-only engine range. The sidecar preflight now fails closed with bounded `engine_incompatible` diagnostics; no distribution claim is made.

## Explicit unknowns and forbiddens

Unknown: distribution licensing obligations for a packaged sidecar payload, how the Dart runtime is provisioned, and which engine ABI range is supported. The sidecar reports `engine_version` at runtime, but no compatibility matrix exists.

Forbidden: bundling the engine, implying Cargo installs Dart or the sidecar, hand-editing generated bindings, writing credentials to packaged files, starting an engine during packaging checks, and claiming a live install gate from synthetic tests.
