# GPUI step 3 validation

**Status: started, not passed. The GPUI client is not yet a supported client.**
This record covers the step 3 gates from [client-core-plan.md](client-core-plan.md):
presented-frame timing, manual IME and selection validation, accessibility,
comparison against `design/previews/gpui-*.png`, and packaging review. The
packaging/CI/notices gaps found below have a follow-up implementation; see
[Follow-up implementation](#follow-up-implementation-2026-12-15-verified).
On 2026-12-16 the workspace migrated to GPUI 0.3.0 / `gpui_platform` 0.3.0 on
Rust 1.100.0 with AccessKit semantics; see
[GPUI 0.3.0 migration and real-app AT-SPI verification](#gpui-030-migration-and-real-app-at-spi-verification-2026-12-16).

Initial evidence came from the `apps/bloom-gpui` workspace on 2026-12-15 under
then-pinned Rust 1.97.1 and a live niri Wayland session (eDP-1, scale 1.2); the
post-migration AT-SPI check used the migrated workspace on Rust 1.100.0. The
app was run only against `scripts/stateful-fake-daemon.py` on
an isolated temporary socket and a clearly synthetic store in `/var/tmp`; no
live daemon, engine, account, registration or credentials were used. Captures
and build artifacts remain private and uncommitted. The window was run directly
with an explicit `--socket`; the `bloom` launcher was not executed against a
real daemon.

## Result summary

| Gate | Result | Boundary |
| --- | --- | --- |
| Presented-frame timing | Blocked / not measured | GPUI 0.2.2 lacks a presented-frame callback or compositor presentation timestamp; GPUI 0.3.0's profiler still times submission only, so no frame-budget claim is made. |
| Manual IME and selection validation | Not validated manually; synthetic editor tests added | No input method service was available in the original session; seven EditorState selection/marked-text tests cover the logic, and virtual input was validated only on search text, not a real IME or full manual selection matrix. |
| Accessibility | Platform AT-SPI tree exposed on migrated real app with synthetic fixture; manual screen-reader interaction unverified | GPUI 0.2.2 had no AT-SPI/accessibility API. The GPUI 0.3.0 / Rust 1.100.0 migration adds AccessKit semantics; an isolated run of the real migrated app exposed application/frame/sidebar controls/conversation list/transcript list/message composer/status to AT-SPI. Manual screen-reader action/conformance checks remain a validation limit. High contrast and `NO_COLOR` remain covered. |
| Comparison against `design/previews/gpui-*.png` | Performed; thread, home/search, grouping, background and new-conversation follow-ups landed | Desktop/mobile thread, home/landing, local search, collapsible Group/Direct sections, a two-step New chat recipient/body flow with actual daemon `start_conversation` sending (synthetic tests only) and custom background picker/drop now follow the preview structure; exact Friends/Family/Studio folder names, exact artwork, bundled fonts, custom-background source image, attachment `+`, default home view and interactive chooser/manual new-chat validation remain absent or owner decisions. |
| Packaging review | Performed; follow-up and synthetic staged-prefix smoke landed | Install/wrapper/doctor/staging, CI, current third-party notices (641 GPUI packages, 349 notice files, 55 fallbacks) and a temporary real-binary staged-prefix smoke cover GPUI; legal/licensing review of the refreshed bundle and a live engine/registration staged smoke remain open and the client remains unsupported. |

## Actual capture and preview comparison

The synthetic capture used five clearly synthetic conversations and four
messages in the selected "Weekend crew" thread. Two screenshots were taken with
niri's window screenshot action and reviewed without committing them:

- narrow/tiled window, logical 785x954, image 942x1145, sha256
  `86a4b659e41df1d4b1a0a3e8a6761475cc4a1eab0dd56ce937d12c7518cb4849`
- wide/maximized window, logical 1580x954, image 1896x1145, sha256
  `9660e97552ff2e91a532e7654d2be9eaaa87d422e1621eb56e1bcd30c3684947`

The wide capture shows the conversation list, selected transcript, right-hand
details pane, header status line and composer with `Ready to send` and footer
hints. The narrow capture keeps the sidebar and transcript side by side in the
narrow layout.

Compared with the previews:

- **Desktop home** (`gpui-home-preview.png`, `gpui-preview.png`): not
  implemented. The app opens a conversation transcript directly; there is no
  quiet home scene, large search field, search-first copy or background
  artwork.
- **Desktop search** (`gpui-search-preview.png`, `gpui-empty-search-preview.png`):
  not implemented in the GPUI client. There is no search field, result list or
  empty-result state.
- **Custom background** (`gpui-custom-background-preview.png`): not
  implemented. There is no background image layer or background control.
- **Desktop thread** (`gpui-thread-preview.png`): both show a conversation rail,
  header, transcript and composer, but the layouts differ substantially. The
  actual app adds a right-hand details pane at wide widths that the preview does
  not show; its sidebar is a flat list without avatars, folder groups, counts,
  collapse controls, search or home/new-chat controls; the transcript is
  full-width with fixed 176 px rows, large vertical gaps and bubbles on both
  sides, rather than a centered narrow column with compact spacing, plain
  incoming messages and rounded outgoing bubbles; its header shows a connection
  and readiness status line rather than the participant count; its composer is
  a full-width bar with a text `Send` button, status lines and footer hints
  rather than the preview's floating centered field with icon buttons. The
  preview's background landscape, palette, typography and spacing are not
  reproduced.
- **Mobile** (`gpui-mobile-preview.png`, `gpui-mobile-thread-preview.png`): not
  implemented. The narrow layout keeps a left sidebar and transcript columns
  and does not stack a horizontal conversation rail above the thread or
  collapse folder groups.
- **Theme states**: the app has a dark/light toggle and palette; the previews
  show only the illustrated dark state, and there is no high-contrast or
  monochrome mode matching the TUI's colour-independent cues.

The comparison is therefore useful as a gap record, not as a visual parity
sign-off. The previews are illustrative and were not treated as pixel-exact
goldens; the structural differences above are visible without pixel diffing.

### Follow-up: thread-surface parity (2026-12-15, verified with captures)

A preview-parity pass on `apps/bloom-gpui/src/main.rs` now implements the
thread-surface structure:

- The wide right-hand details pane is removed. Desktop widths (>=768 logical
  px) use the preview's 245 px conversation rail plus thread pane; narrower
  widths use the stacked horizontal conversation strip above the thread.
- The preview palette roles are applied for dark (base `#11111b`, rail
  `#181825`, raised `#1e1e2e`, line `#313244`, text `#cdd6f4`, muted `#9399b2`,
  lavender `#b4befe`, blue `#89b4fa`, cyan `#89dceb`) with a coherent light
  variant, plus a subtle abstract background layer using GPUI primitives.
- The rail has a Bloom header, a flat "Your chats" list with deterministic
  initials avatars, title/preview/time rows and the preview's selected-row
  tint and left accent bar.
- The thread uses a centered max-736 px column, compact variable-height message
  rows via `ListState`, plain incoming messages, right-aligned outgoing rounded
  bubbles, and a floating centered composer with compact send/recovery/status
  treatment while preserving all existing send, gating, recovery and editor
  behavior.
- Two further synthetic niri captures (wide and 600 px logical mobile) were
  reviewed after the change. The first capture exposed overlapping metadata
  timestamps in incoming rows; the metadata row was tightened to a non-wrapping
  full-width line and recaptured without overlap. GPUI workspace gates pass with
  33 tests (24 library, 3 binary, 6 synthetic fake-daemon integration), strict
  Clippy, formatting and build.

### Follow-up: home and local search (2026-12-15, verified with captures)

A second preview-parity pass on `apps/bloom-gpui/src/main.rs` adds:

- A home/landing scene with the preview eyebrow, heading, subheading, centered
  search field, local-only supporting copy and the shared abstract background.
- Rail Home and Search controls and a `Ctrl+K`/`Cmd+K` home toggle; the existing
  thread stays the default initial view and per-conversation composer drafts
  and selected conversation survive home toggles.
- Local case-insensitive trimmed conversation filtering over loaded titles and
  previews, result cards with the preview selected-row styling, an honest empty
  result state, Clear search, and wrapped Up/Down result selection. Clicking a
  result or rail conversation, or pressing Enter, selects the conversation and
  returns to its thread; Esc clears a nonempty query or closes home. The
  search field reuses the existing editor/focus/EntityInputHandler path with a
  separate `Search` key context so composer Enter still submits messages.
- Synthetic niri captures of both the empty home scene and the `tide` search
  result were reviewed against `gpui-home-preview.png` and
  `gpui-search-preview.png`. GPUI workspace gates pass with 37 tests (24
  library, 7 binary, 6 synthetic fake-daemon integration), strict Clippy,
  formatting and build.

### Follow-up: rail grouping and editor logic tests (2026-12-15)

Rail grouping and synthetic editor coverage were added without inventing data:

- `ConversationItem` now carries `ConversationCategory` derived from the
  domain's `ConversationKind`. The desktop rail renders collapsible `GROUPS` and
  `DIRECT MESSAGES` sections with counts and chevrons (default expanded, both
  sections present after load even when empty); collapsing only hides rows and
  leaves model order and selection intact. Mobile keeps the horizontal strip
  with compact `Groups`/`Direct` header chips and counts. Search result
  subtitles show `Groups · preview` or `Direct · preview`.
- Seven `EditorState` unit tests cover cursor movement, shift and reversed
  selection, select-all/replace selection, marked-text replacement and unmark,
  UTF-16 conversion for multibyte/astral text, char-boundary clamping and
  whole-scalar backspace/delete. These are synthetic logic tests only; manual
  platform IME validation is still unavailable and remains a step 3 blocker.
- GPUI workspace gates passed at this checkpoint with 47 tests (25 library, 16
  binary, 6 synthetic fake-daemon integration), strict Clippy, formatting and
  build.

### Follow-up: custom background picker and new-chat control (2026-12-15)

- Custom background support renders a chosen image behind the thread/home with
  `img(path)` and `ObjectFit::Cover` plus a theme-aware readability overlay;
  Reset restores the abstract background. The rail exposes `Background` and
  conditional `Reset` controls.
- The Linux chooser uses GPUI's native `prompt_for_paths` XDG portal picker
  asynchronously, with `zenity --file-selection` then `kdialog` only as the
  existing command fallback if the portal picker cannot open; cancel is clean,
  missing choosers point to drag-and-drop, and selection requires an existing
  readable regular file with an `Img::extensions()` format. Dropping one image
  file onto the window via `ExternalPaths`/`on_drop` applies the same
  validation; multiple or unsupported files show a bounded status. Status text
  uses bounded file names, not absolute paths, and app code does not read image
  bytes.
- A compact `+` New chat control now enters the new-conversation flow (the
  earlier home/search opening was superseded by the new-conversation follow-up
  below).
- Synthetic niri captures of the rail controls and an applied synthetic custom
  background were reviewed. Chooser output parsing (selection, cancel, failure),
  zenity-to-kdialog fallback/preference and single-path drop selection now have
  synthetic unit tests; the actual GUI chooser and drag-drop events were not
  launched. GPUI workspace gates passed at this checkpoint with 56 tests (25
  library, 25 binary, 6 synthetic fake-daemon integration), strict Clippy,
  formatting and build.

### Follow-up: new-conversation composition and sending (2026-12-15, synthetic only)

- Selecting `+` New chat enters a two-step composition flow mirroring the TUI:
  the recipient address is trimmed and confirmed without creating a conversation
  or sending anything, then the non-empty body submits through
  `BloomClient::start_conversation(address, OutgoingBody { parts: [Text(body)] })`.
  Empty address or body input does not send or consume the current step. The
  new-chat composer shows `To` / `To: address` labels, step-specific placeholders
  and hints, a `Next`/`Send` button, a Cancel control and an `Esc` cancel/back
  path that restores the selected chat's existing draft without losing it.
- Draft ownership uses an explicit `DraftOwner::{Conversation, NewChat}` enum,
  never aliasing an address to a conversation id. The shared outbox keeps
  monotonic attempts and one in-flight text send across existing and new chats,
  ignores stale results, never auto-retries, marks uncertainty explicitly and
  keeps parked bodies. New-chat sends use the same readiness, engine-ready,
  connected, session and sticky read-only gates with the TUI refusal wording;
  the selected existing chat's blocked flag does not apply. Refusals happen
  before IPC and leave address/body input in place.
- On success the bridge resolves the created or reused conversation without
  inventing an id: it filters the fresh conversation list by normalized address
  and confirms the returned message id in the conversation's latest history,
  then emits a fresh snapshot for selection/list/transcript update. The
  `conversations_changed` event now triggers a conversation-list refresh, and
  `SendFinished`/existing-conversation behavior is unchanged. Failures restore
  the address/body in place only while the same new-chat flow and originating
  chat still match; otherwise recovery is deferred and requires explicit
  recovery in the original context. Switching chats cannot retarget a parked
  new-chat body.
- Focused unit tests in `send.rs` cover owner separation, the two-step state,
  empty/refused input, shared single in-flight, stale results, immediate and
  deferred failure/recovery/uncertainty and switched-chat retargeting. Synthetic
  fake-daemon integration tests cover successful creation plus list/preview/
  transcript/selection update, empty/refused input leaving the store unchanged,
  `--reject-first-start` immediate restore and deferred recovery followed by an
  explicit retry that creates exactly one message, and reusing an existing
  address without a duplicate conversation.
- GPUI workspace gates pass with 68 tests (32 library, 25 binary, 11 synthetic
  fake-daemon integration), strict Clippy, formatting and build. The new-chat
  GUI flow was exercised through the headless synthetic state/bridge path only:
  no live engine/account, manual IME/selection, presented-frame, accessibility
  or compositor capture validation was performed for this follow-up.

### Follow-up: preview-parity polish (synthetic only)

A scoped polish pass on `apps/bloom-gpui/src/main.rs` tightened the safely
fixable visual and structural differences without changing send, refusal,
recovery, readiness, search, keyboard or focus behavior:

- One shared background layer now renders behind both the desktop rail and the
  pane, with a translucent rail, landscape-style sky/moon/halo/arc/ridge layers,
  tuned overlay/border/outgoing alpha tokens, hover states, field/surface
  gradients and shadows, and explicit pixel typography plus a system
  `monospace` family for eyebrow, folder, count and status labels. Light, dark
  and High contrast/`NO_COLOR` palettes and the existing WCAG contrast tests
  remain intact; High contrast keeps an opaque rail and opaque outgoing surface.
- The home scene vertically centers the copy with the preview offset, explicit
  two-line heading, eyebrow, gradient/shadow/focus search field, preview
  placeholder and empty-result copy, and styled result rows while keeping the
  honest local-search disclosure on one desktop line, filtering,
  Up/Down/Enter/Esc navigation and Clear search.
- Mobile rails now stack each section header above its own horizontal card
  strip instead of mixing headers and cards in one row, cap the rail with
  vertical scrolling, and collapse all sections on home. Default mobile
  expansion follows the selected conversation's section otherwise; thread
  header metadata is hidden on mobile as in the preview, and all rail controls
  plus status/safety information remain reachable.
- The composer is a floating centered overlay with dynamic transcript bottom
  padding computed from the actual status/hint text and wrapping width so long
  error/recovery lines cannot cover the last message, plus gradient border,
  shadow/focus styling, preview placeholders, compact rounded send/recover
  controls that retain Next/Send/Sending/Recover labels and wrapped
  status/error/recovery and hint lines. Incoming/outgoing message sizing,
  byline/time typography and outgoing bubble alpha move toward the preview.
- Selected rows keep their selected background on hover, focus rings are
  stronger in dark/light, and dead palette tokens were removed. The native
  window title is derived dynamically as `Bloom · <thread>` or
  `Bloom · New chat` for home/new chat through a pure helper; no custom in-app
  titlebar was added.

Ten focused pure unit tests cover the new color/alpha, shadow, palette token,
window-title, mobile section-default/toggle, mobile metadata/dynamic
composer-reserve, copy/send-label and typography helpers. GPUI workspace gates
pass with 78 tests (35 binary, 32 library, 11 synthetic fake-daemon
integration), strict Clippy, formatting and build. Six private synthetic
captures were reviewed after the gate against the previews: desktop thread,
home, `tide` search, empty search, mobile home and mobile thread (the primary
captures used a temporary isolated headless Sway session; search states used a
verified focused niri window because GPUI 0.2.2 panics on virtual-keyboard
modifier events under headless Sway). No live daemon, engine, account or
credentials were used; the captures remain uncommitted and are not pixel-diff
goldens. Manual IME/selection, presented-frame timing and accessibility remain
unvalidated or blocked as recorded above.

Still absent from the preview comparison: the exact illustrative
Friends/Family/Studio folder names (the daemon exposes only direct/group kinds),
the exact preview artwork/illustration, bundled Geist/Inter or exact system font
matching, the custom-background preview source image, the attachment `+` flow,
any default home initial view, and interactive chooser/drop validation. These
remain owner decisions rather than guessed behavior. The GPUI client remains
unsupported and the existing step 3 blockers above stay open.

## Presented-frame timing

GPUI 0.2.2 does not expose a presented-frame callback or a compositor
presentation timestamp that an application can record:

- The platform trait has `on_request_frame` and a default no-op
  `completed_frame` (`gpui-0.2.2/src/platform.rs` lines 490 and 501). The public
  `Window::on_next_frame` callbacks run inside the `on_request_frame` closure
  before `window.draw`, `window.present` and `window.complete_frame`
  (`gpui-0.2.2/src/window.rs` around lines 1018 to 1065), so they are not
  after-present callbacks.
- On Wayland, `completed_frame` only commits the surface
  (`gpui-0.2.2/src/platform/linux/wayland/window.rs` around lines 1020 to 1028).
  The `wl_callback` `Done` handler discards the event fields and calls
  `window.frame()` to drive the next frame
  (`gpui-0.2.2/src/platform/linux/wayland/client.rs` around lines 954 to 973).
  No `wp_presentation` feedback or presentation timestamp is used.
- The X11 backend does not implement `completed_frame`; the trait default is a
  no-op. `require_presentation` is only an X11 expose-driven render request.
- GPUI 0.3.0's optional profiler (`frame_duration_snapshot`, present timings)
  still times platform frame submission around `platform_window.draw`; it does
  not provide a compositor presentation timestamp either.

An app-level measurement would therefore measure callback pacing or CPU work,
not when the compositor presented the frame. True presented-frame timing is
blocked pending a GPUI API change, an upstream patch, or external
instrumentation that can correlate presentation feedback with the window
surface. No frame-budget claim is made.

## Manual IME and selection validation

`apps/bloom-gpui/src/main.rs` contains the composer editor state and
`EntityInputHandler` implementation, including UTF-16 range conversion, marked
text, selection, mouse placement and the editing key bindings restored in the
last review. That is code-level coverage only.

This session had no input method environment: no `ibus`, `fcitx` or `fcitx5`
binary or process, no `IM_MODULE`/`XMODIFIERS` settings, no
`ydotool`/`dotool`/`wtype`/`xdotool`, and `/dev/uinput` is root-only with no
passwordless sudo. Manual IME composition, marked-text commits/cancellation
and interactive selection behaviour were therefore not exercised. Seven
`EditorState` unit tests now verify the in-memory selection, marked-text and
UTF-16 range logic, but they do not establish platform IME behaviour. A human
Wayland session with a configured input method and keyboard/mouse input is
required before this gate can pass.

## Accessibility

GPUI 0.2.2 has no accessibility implementation to bind to:

- Neither `gpui-0.2.2/Cargo.toml` nor the crate source uses `accesskit`,
  `atspi`, `org.a11y`, accessible roles, accessible labels or an accessibility
  tree API. The only matches are unrelated prose comments. The `PlatformWindow`
  trait has no accessibility hooks.
- The AT-SPI session bus was active (`org.a11y.Bus` at
  `unix:path=/run/user/1000/at-spi/bus_0`). While the GPUI app ran with the
  synthetic fixture, `org.a11y.atspi.Registry` listed the same nine pre-existing
  application children as the baseline; no Bloom application appeared.

The GPUI client exposes no screen-reader semantics, roles, names, states or
actions. This gate is blocked on upstream toolkit support (or a different
toolkit); local application code cannot make the current GPUI 0.2.2 window
accessible. App-level visual accessibility was improved without claiming
platform support: the theme toggle now cycles Dark -> Light -> High contrast,
nonempty `NO_COLOR` starts in High contrast, and WCAG relative-luminance tests
require at least 4.5:1 primary/error contrast and 3:1 muted contrast (High
contrast primary text reaches 21:1; dark 12.97:1, light 15.06:1). A synthetic
niri capture of `NO_COLOR=1` confirmed the high-contrast surface and overlays.
GPUI 0.3.0 adds AccessKit/AccessKit-Unix support on the Linux
Wayland/X11 backends, but a local compatibility probe showed
`gpui-macros 0.3.0` fails to compile on the pinned Rust 1.97.1 toolchain
(`trim_prefix_suffix` is still unstable, E0658), and 0.3.0 also splits the Linux
backend into `gpui_platform`/`gpui_platform_linux` with a much larger
dependency set. Upgrading to unblock accessibility therefore needs an
explicit Rust toolchain bump and GPUI migration review, not just an app change.

### Isolated GPUI 0.3 accessibility probe (2026-12-16)

An isolated probe in `/var/tmp/gpui030-probe` and the detached
`/var/tmp/bloom-a11y-probe` worktree (no production or global toolchain changes)
confirmed:

- Installed toolchains are `stable` and `1.97.1`, both Rust 1.97.1.
  `cargo check --offline` on GPUI 0.3.0 fails in `gpui-macros 0.3.0` for
  `trim_prefix_suffix` (E0658). `RUSTC_BOOTSTRAP=1` does not bypass the missing
  feature gate, and a diagnostic local macro patch then hits a second E0658
  blocker for `core::mem::DropGuard` in unmodified `gpui 0.3.0/src/app.rs`.
  Those APIs stabilize in Rust 1.100.0, so GPUI 0.3.x needs at least 1.100.0;
  no global toolchain was installed; the owner-approved isolated 1.100.0
  follow-up below then built the minimal probe.
- GPUI 0.3.0 supplies AccessKit roots and element APIs (`.role(...)`,
  `.aria_label(...)`, `.aria_selected/...`, `.on_a11y_action(...)`), Linux
  X11/Wayland adapters and `gpui_platform::application()`. Migration requires
  updating `apps/bloom-gpui/Cargo.toml`/`Cargo.lock` and `main.rs` window
  setup, adding roles/names/actions for controls/messages, giving the custom
  `TextElement` and virtualized list accessible semantics, and moving the GPUI
  CI job to Rust 1.100.0 (root workspace compatibility with 1.100.0 is
  unverified).
- **Follow-up with owner-approved Rust 1.100.0:** an isolated toolchain was
  installed under `RUSTUP_HOME=/var/tmp/bloom-rustup` (no global toolchain or
  repository Cargo/toolchain config changed). The minimal standalone
  `bloom-atspi-probe` in `/var/tmp/bloom-atspi-probe` built against
  `gpui = "=0.3.0"` and `gpui_platform = "=0.3.0"` with Rust 1.100.0 and ran
  under an isolated headless Sway session with a private `dbus-run-session`
  AT-SPI bus and manually started `at-spi2-registryd`. After enabling
  `org.a11y.Status.IsEnabled`, the isolated AT-SPI tree exposed:
  `desktop children: 2`; `APP 1: 'bloom-atspi-probe'`; `application
  name='bloom-atspi-probe' ... toolkit='AccessKit'`; `frame name='Bloom A11y
  Probe'`; `embedded name='Bloom A11y Probe'`; and `button name='Probe
  Button' ... toolkit='AccessKit'`. This confirms the GPUI 0.3
  AccessKit/AT-SPI path works for an accessible role/name probe; the
  accessibility gate remains open until Bloom itself is migrated and its
  controls, text inputs, lists and actions are verified in the tree. No live
  Bloom daemon/engine/account was used and the probe remains uncommitted.
- The GPUI 0.3 dependency set changed the generated notice bundle from the
  pre-migration 712 GPUI packages to 641 external packages, 349 unique notice
  files and 55 fallbacks (combined Rust fallbacks 103 with root 48); the bundle
  was regenerated. The current packet is
  [gpui-legal-review-packet.md](gpui-legal-review-packet.md).
- Owner approved the GPUI 0.3.0 + Rust 1.100.0 migration; the implemented
  migration, real-app AT-SPI tree and refreshed notice verification are below.

### GPUI 0.3.0 migration and real-app AT-SPI verification (2026-12-16)

- `apps/bloom-gpui` now pins `gpui = "=0.3.0"` and
  `gpui_platform = "=0.3.0"` with Wayland/X11 features; the obsolete libc pin
  was removed and `Cargo.lock` regenerated. `rust-toolchain.toml` and both CI
  Rust/GPUI jobs now pin Rust 1.100.0; `Application::new` became
  `gpui_platform::application()`, and window/input/element APIs were adapted
  while preserving layout, themes, send/new-chat/outbox behavior and the
  existing 78 tests. Three accessibility-helper unit tests were added.
- AccessKit semantics were added across the real UI: root application/rail and
  pane landmarks, stable accessibility IDs, button/toggle/list/list-item/status
  roles, labels/descriptions, selected/expanded/toggled/disabled/busy/uncertain
  state, accessible click and focus actions wired to the same handlers as
  pointer clicks, input roles/labels/values/placeholders, and virtualized
  transcript rows with accessible message summaries and position/size in set.
  Custom `TextElement` keeps its `EntityInputHandler` path and exposes a stable
  element ID/label child only when content exists.
- A real migrated `bloom-gpui --socket` run against the synthetic fake daemon
  in an isolated headless Sway session with a private `dbus-run-session` AT-SPI
  bus exposed this tree (roles/names excerpt):
  `application name='bloom-gpui' ... toolkit='AccessKit'`, `frame name='Bloom ·
  Weekend crew'`, `embedded name='Bloom'`, `landmark name='Conversation
  sidebar'` containing Home/New chat/theme/Search/Background buttons/status,
  `list name='Conversation list'` with section toggle buttons and 5 conversation
  list items, `landmark name='Conversation: Weekend crew'` with
  `list name='Transcript, 4 messages'` and 4 message list items carrying
  sender/time/body text, `panel name='Message composer'` with
  `entry name='Message'` and `button name='Send'`, and `status bar name='Ready
  to send'`. The 1600x1000 synthetic screenshot was non-black (16,050 colors)
  and the window title/app id were correct. No live daemon, engine, account or
  credential was used.
- Verification: GPUI gate passed with 81 tests (32 library, 38 binary, 11
  synthetic fake-daemon integration), `cargo fmt --check`, strict Clippy and
  build on Rust 1.100.0. A full local reproduction of
  `.github/workflows/check.yml` on pushed branch commit `2abb266` passed:
  source-guard checks (sources, notices 485/641/52, refresh-bindings,
  live-recovery preflight 3); root workspace tests (955 passed, 2 ignored),
  transport boundary, formatting, build, PTY suites (launcher 29, stateful fake
  daemon 69, input 16, messaging 8, reading 26), staging smoke (21 run, 1
  opt-in real-binary smoke skipped), Tokyo-timezone TUI tests (484), strict
  workspace Clippy; GPUI check/format/tests (81)/strict Clippy/build; and
  engine-sidecar Dart 3.13.4 `pub get`, format (22 files, 0 changed), analyze
  (no issues), tests (115 passed) and no-engine-artifact check. Hosted CI
  provisioning steps were approximated from the already-provisioned local
  environment; no live daemon, engine, account or credentials were used.
- Remaining limits: this proves AccessKit/AT-SPI tree exposure and named
  application/control/content semantics on the synthetic fixture, not manual
  screen-reader conformance or activation of every assistive action; those
  remain manual validation. Presented-frame timing and manual IME/selection
  remain open, as do preview owner decisions and legal review of the refreshed
  641-package/55-fallback GPUI bundle.

## Packaging review

The initial review found the GPUI track was absent from the installation and
release paths. Those specific gaps have since been implemented; the original
findings are retained here as the evidence that drove the follow-up:

- **Install shape**: `apps/bloom-gpui` has its own `[workspace]` table and
  `Cargo.lock`, with path dependencies into the root workspace and pinned
  `gpui = "=0.2.2"` and `libc = "=0.2.186"`. Root `cargo install` does not
  build or install `bloom-gpui`. `bloom --gui` discovers a sibling or PATH
  `bloom-gpui` binary (`apps/bloom-tui/src/launcher.rs` around lines 142 to
  218), so an installation must place that fourth binary beside the existing
  three. `bloom --doctor` only checks `bloom-tui` and `bloomd`
  (`apps/bloom-tui/src/launcher.rs` around line 1187).
- **Checkout wrapper**: `scripts/bloom` accepts only `--release`, `--debug` and
  `--demo`, builds only `bloomd` and `bloom-tui`, and executes `bloom` with no
  arguments. There is no `./scripts/bloom --gui` path.
- **CI**: `.github/workflows/check.yml` runs the root workspace tests, TUI PTY
  suites, formatting and Clippy, plus Dart checks. It does not check, test,
  lint, format or build `apps/bloom-gpui`. The GPUI workspace can regress
  without CI noticing.
- **Third-party notices**: `scripts/generate-third-party-notices` reads
  `cargo metadata` for the root workspace only. `apps/bloom-gpui/Cargo.lock`
  contains 716 package entries, including GPUI, Blade, cosmic-text, image and
  video decoding dependencies, none of which are in the current notice
  manifest. Packaging GPUI requires extending the notice generator and the
  licensing review; the GPUI dependency itself declares Apache-2.0.
- **Build and runtime shape**: the debug binary is 83,355,600 bytes; a release
  build succeeded on this machine (26,608,040 bytes, not stripped) and links
  dynamically against libxcb, libxkbcommon, libxkbcommon-x11, libXau, libXdmcp
  and libxcb-xkb. Building needs X11/Wayland development headers. The staging
  layout and documentation still describe only `bloom`, `bloom-tui` and
  `bloomd`. GPUI 0.2.2 is pre-1.0 and Linux-focused; no platform matrix,
  desktop entry, notification integration or distribution approval exists.

### Follow-up implementation (2026-12-15, verified)

- `scripts/bloom --gui` supports the opt-in checkout path, combinable with
  `--release`/`--debug`; it builds `apps/bloom-gpui` in the same profile and
  places `bloom-gpui` beside the launcher under `target/<profile>/` before
  running `bloom --gui`. Incompatible, duplicate and extra arguments exit 2.
- `scripts/stage-prefix --with-gui` stages `bloom-gpui` as an optional fourth
  binary at `<prefix>/bin/bloom-gpui` (mode 0755, manifest digest); the default
  three-binary layout and manifest are unchanged.
- `bloom --doctor` now reports an optional `companion bloom-gpui` check as `ok`
  when present and as a non-required `warn` when absent, without changing exit
  status or emitting a required `FAIL`. Required `bloom-tui`/`bloomd` failures
  remain unchanged.
- `README.md`, `apps/bloom-gpui/README.md` and `docs/packaging-plan.md` document
  the optional install/build/run path, X11/Wayland headers, doctor behavior and
  the staged fourth binary, while keeping the GPUI client explicitly
  unsupported pending step 3.
- `.github/workflows/check.yml` has a separate `gpui` job on ubuntu-24.04 that
  installs the GUI build headers and runs formatting, check, headless tests,
  strict Clippy and build for `apps/bloom-gpui/Cargo.toml`; the root `rust` job
  still needs no GUI system libraries.
- `scripts/generate-third-party-notices` now reads
  `cargo metadata --manifest-path apps/bloom-gpui/Cargo.toml --locked`; at this
  pre-migration checkpoint it emitted `third-party-notices/gpui-manifest.md`
  with 712 external packages and 390 copied notice files (56 fallbacks,
  including `hexf-parse` CC0-1.0). The current post-migration bundle is recorded
  above and in
  [gpui-legal-review-packet.md](gpui-legal-review-packet.md). The root Rust (485)
  and Dart (52) manifests are unchanged.

Verified at that checkpoint: workspace all-target tests (955 passed, 2
ignored), Tokyo-timezone TUI (484) and client (80) tests, strict workspace
Clippy, formatting, source guard, dependency tree, `sh -n scripts/bloom`, YAML
parsing of the workflow, `scripts/test-third-party-notices.py` (485 Rust, 712
GPUI, 52 Dart at that pre-migration bundle), `scripts/test-staging.py` (21
tests; 2 opt-in smokes skipped
without their environment), `scripts/test-launcher-e2e.py` (29 tests), and the
GPUI workspace format/check/test (32)/Clippy/build gates at that checkpoint. No live daemon,
engine, account, registration or real GPUI launch against a live socket was
used; the wrapper flows are covered with synthetic stub cargo/target processes.
Legal/licensing review of the expanded notice bundle and an actual
distribution smoke remain open. The other step 3 blockers above are unchanged,
so the GPUI client stays unsupported.

### Follow-up: synthetic staged-prefix smoke (2026-12-15, verified)

- `scripts/test-staging.py` gained an opt-in `BLOOM_STAGING_BIN_DIR` smoke that
  stages all four real build outputs with `--with-gui --with-sidecar` into a
  fresh temporary prefix. It verifies the fourth-binary path, mode `0755`,
  SHA-256 against build outputs, installed sidecar script/attribution, notice
  bundle presence, absence of `.dart_tool`/`build` artifacts and absolute
  manifest paths. It runs the real staged `bloom --doctor` twice with private
  synthetic engine/Dart fixtures: all companion checks including `bloom-gpui`
  pass, `bloom-gpui` absence remains a non-required `warn`, `bloomd` absence
  fails, and no companion, Dart fixture, store or socket is created/executed.
- A separate staged `bloom-gpui --socket` launch against
  `scripts/stateful-fake-daemon.py` in an isolated headless Sway session mapped
  the window title `Bloom · Weekend crew`, rendered a non-black 1600x1000
  frame, exited on SIGTERM, and left the synthetic store byte-identical. No
  staged daemon, engine, registration or live socket was started.
- Gates: `python3 scripts/test-staging.py` (21 tests; 2 skipped without opt-in
  environment), and with `TMPDIR=/var/tmp BLOOM_STAGING_BIN_DIR=<dir with all
  four real binaries> BLOOM_STAGING_LAUNCHER=<debug bloom>` all 21 pass. This
  closes the synthetic staged-prefix verification portion only; legal/licensing
  review, live engine/registration smoke and remaining step 3 blockers stay
  open, so the GPUI client remains unsupported.

## Exit condition for calling the GPUI client supported

The current client does not meet the step 3 gate. Before claiming support,
resolve or explicitly accept each blocker:

1. Choose an approach for presented-frame timing (upstream API, patch, or
   external instrumentation) and record real measurements under focus/visibility
   changes.
2. Run manual IME, marked-text and selection validation in a configured
   desktop session and record the result.
3. Accessibility platform tree: **resolved by the GPUI 0.3.0 migration and
   AccessKit semantics**; the isolated real-app AT-SPI tree exposes the
   application/frame, navigation and conversation controls, lists, message
   rows and composer input/button. Manual screen-reader interaction/conformance
   remains a validation limit rather than a missing toolkit API.
4. Finish preview parity for the remaining gaps (exact folder names/artwork and
   interactive chooser/drop, plus manual validation of the new-chat flow) or
   revise the accepted design scope; the desktop/mobile thread surface, home,
   search, background controls, grouping and two-step new-chat flow are now
   implemented synthetically.
5. Finish the legal/licensing review of the refreshed GPUI notice bundle
   (currently 641 packages/349 notice files/55 GPUI fallbacks, 103 combined);
   the synthetic staged-prefix smoke with all four real binaries passes, while
   any live engine/registration staged-install smoke remains an explicit owner
   decision (packaging, CI and notice generation code is implemented).

The terminal client remains the supported client while these remain open.
