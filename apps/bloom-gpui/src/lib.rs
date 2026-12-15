//! Read-only GPUI client skeleton for Bloom.
//!
//! This crate is deliberately separate from the root workspace because GPUI
//! pins its own Linux dependency versions. State conversion, argument parsing
//! and the tokio-to-GPUI bridge stay headless so they can be tested without a
//! window or display server.

pub mod args;
pub mod bridge;
pub mod model;
