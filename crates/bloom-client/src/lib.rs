//! Renderer-neutral client core shared by Bloom's clients.
//!
//! The terminal client (`apps/bloom-tui`) and a future windowed client talk to
//! the same daemon. Everything here is independent of how a client draws or
//! reads input: daemon session handling, startup readiness, durable drafts,
//! local preferences, user-facing diagnostics, reading anchors and input
//! events. This crate must never depend on a terminal or GUI toolkit; see
//! `docs/client-core-plan.md`.

pub mod config;
pub mod daemon;
pub mod diagnostics;
pub mod drafts;
pub mod input;
pub mod outbox;
pub mod startup;
pub mod transcript;
