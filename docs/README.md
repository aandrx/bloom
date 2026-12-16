# Documentation map

Start with [fresh-session handoff](handoff.md). The root [AGENTS.md](../AGENTS.md) is the automatic safety/continuation entry point for coding agents. Source/tests and Git status remain authoritative; no historical note grants permission to access live registration or messages.

## Current documents

| Document | Purpose |
| --- | --- |
| [Project README](../README.md) | Product intent, prerequisites, installation and limitations |
| [Security policy](../SECURITY.md) | Private reporting precautions, reporting-route status, and security support limits |
| [Contributing and support](../CONTRIBUTING.md) | Synthetic verification, private local development, and safe bug reports |
| [Handoff](handoff.md) | Fresh-session context, implementation map, safe tests and next decisions |
| [Status](status.md) | Implemented/partial/missing features and evidence boundaries |
| [System design](system-design.md) | Current Rust daemon/TUI, Dart child, store, identity and lifecycle architecture |
| [Implementation roadmap](implementation-plan.md) | Active ordered work and acceptance gates, not completed features |
| [Next iteration plan](next-iteration-plan.md) | Proposed sequence for live recovery, packaging diagnostics, remaining rich messaging, GPUI and multi-service |
| [Sidebar scrolling plan](sidebar-scroll-plan.md) | Implemented current-chat UI follow-up: viewport wheel scrolling, scrollbar, click reliability and new-chat click handling |
| [TUI user guide](tui.md) | Controls, preferences, screen behavior, setup and troubleshooting |
| [TUI internals](tui-internals.md) | Redraw, state/ownership, geometry, palettes, terminal lifecycle and test tooling |
| [Local filename search](filename-search.md) | Body-first filename search, display rules, v6 compatibility, verification status, and limits |
| [Attachment metadata](attachment-metadata.md) | Allowlisted ingestion and local metadata tokens, not file content or download identity |
| [Reading/navigation UI iteration](ux-polish-review.md) | Accepted current-chat interaction/design scope, reproductions and evidence; integrations deferred |
| [Switching latency follow-up](tui-switching-performance.md) | Measured local switching lag, bounded rendering correction and repeatable synthetic PTY probe |
| [Previous completed iteration](iteration-review.md) | Accepted reliability/UI fixes, synthetic verification, parent critique and remaining limits |
| [Sidecar package guide](../ext/bloom-engine-sidecar/README.md) | Runtime prerequisites, version/licensing boundary and current child protocol |

## Research, history and deferred work

| Document | Status / how to use |
| --- | --- |
| [Reaction application](reaction-application-plan.md) | Accepted inbound reaction mapping, persistence, fixture parity and TUI display; outbound reactions intentionally unsupported |
| [Inbound edit and unsend](edit-unsend-plan.md) | Accepted inbound part-targeted text edits and whole-body unsends: evidence, phases, display and limits |
| [Outbound edit/unsend gate](outbound-mutation-gate.md) | Structural engine gate pass; part-scoped unsend, outbound part-map prerequisite; not implemented |
| [Demo mode](demo.md) | Implemented `--demo`: synthetic curated chats, fresh isolated root, ephemeral storage, and evidence boundaries |
| [Demo mode plan](demo-mode-plan.md) | Design record for the `--demo` flag, isolation contract, and acceptance gate |
| [Remaining plans](remaining-plans.md) | Packaging tail, launcher profile spike, and gated rich-messaging phases |
| [Durable drafts plan](durable-drafts-plan.md) | Encrypted daemon-owned drafts, revision guard, retention; design only |
| [Packaging plan](packaging-plan.md) | Standalone install layout, doctor diagnostics, phases 1-3 accepted; phase 4 and 4c distribution blocked |
| [B-4c release paperwork](packaging-4c-release-paperwork.md) | MIT, Apache-2.0/NOTICE and a third-party notice bundle added; distribution still blocked by legal and engine review |
| [Public-release gate](public-release-gate.md) | Public source-only publication record, accepted retained-metadata risk, and separate packaging obligations |
| [Public-release scan](public-release-scan.md) | Final technical secret, PII, file-hygiene, license, notice, link, and CI scan at `650752c` |
| [Source license inventory](source-publication-licenses.md) | Checked MIT and Apache source evidence, notice scope, and remaining owner/legal decisions |
| [Design preview review](design-preview-review.md) | All 12 PNGs inspected for visible private content and metadata, with inventory hashes and provenance limits |
| [Historical ingestion plan](historical-ingestion-plan.md) | Design-only gate for importing past messages; blocked at the engine boundary |
| [Engine recovery plan](engine-recovery-plan.md) | Implemented generation-scoped engine restart, synthetic runtime evidence, invariants and live-verification limit |
| [Startup readiness plan](startup-readiness-plan.md) | Accepted and implemented four-unit startup readiness: authoritative send gate, startup checklist, truthful per-chat activity and passive transcript rail; verified with synthetic daemon/fake-sidecar and PTY gates, no live engine run, live validation separately authorized |
| [Attachment filename baseline](attachment-search-gap.md) | Historical ingestion gap, accepted prerequisites, and limits of old unsupported records |
| [Attachment opening evidence](attachment-opening-evidence.md) | Bridge/API evidence for inbound attachment download, safety design, and live-verification limits |
| [Multi-service research and proposed plan](multi-service-research.md) | Deferred Slack/Discord feasibility, policy/access limits, service-native navigation and staged acceptance gates; not implemented connectors |
| [Engine-sidecar evidence](engine-sidecar.md) | Historical research/authorized live experiments plus updated integration boundaries; not current-checkout live proof |
| [IDS validation gate](ids-validation-gate.md) | Independent registration remains blocked; existing-engine reuse does not open this gate |
| [GPUI bookmark](gpui-surface.md) | Windowed-surface decision record and spike results; opt-in GPUI skeleton, not yet supported |
| [Client core plan](client-core-plan.md) | Renderer-neutral `bloom-client` core and GPUI step 1-2 implementation record; step 3 validation in progress |
| [GPUI validation](gpui-validation.md) | Step 3 gate record: preview comparison, presented-frame/IME/accessibility blockers, packaging review and the implemented packaging/CI/notices follow-up |
| [GPUI legal/licensing review packet](gpui-legal-review-packet.md) | Step 3 inventory at `1fa3013`: GPUI 712-package bundle, root Rust 485 and Dart 52 counts, fallbacks, non-baseline license terms, qualified-review questions and reproduction commands; not legal clearance |
| [Earlier product audit](product-audit.md) | Earlier completed iteration; baseline findings/counts/scores are historical |
| [Earlier UX upgrade](tui-ux-upgrade.md) | Codex references and past design decisions; do not redispatch its phases |
| [Earlier reliability follow-up](tui-reliability-next.md) | Historical investigation and durable-send design constraints; not an active task queue |
| [Matrix proof](../spike/matrix/README.md) | Excluded synthetic research stack, not the product's messaging route |

`design/mockup/index.html` and `design/previews/` are static illustrative references. Current Mermaid sources cover [architecture](diagrams/architecture.mmd), [runtime ordering](diagrams/runtime-flow.mmd), [roadmap](diagrams/waves.mmd), [maintainer process](diagrams/process.mmd) and [session lifecycle versus reported labels](diagrams/session-states.mmd). They replace obsolete direct-transport/relay wave diagrams and are not executable features. Generated bindings and dependency metadata have their own attribution/update tooling; they are not manually maintained product documentation.

## Updating documentation

When behavior changes, update the user guide, status, current design/internals, handoff and active roadmap as appropriate. Record acceptance evidence/limits in the iteration review. Preserve historical records with status labels rather than making old experiments sound like new production guarantees. Link to reusable commands and files, not transient agent handles or machine-specific session memory. Test counts are dated checkpoints; rerun the suites instead of relying on them.
