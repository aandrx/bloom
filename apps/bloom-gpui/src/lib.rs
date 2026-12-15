//! GPUI client for Bloom with existing-conversation text sending.
//!
//! This crate is deliberately separate from the root workspace because GPUI
//! pins its own Linux dependency versions. State conversion, send ownership,
//! argument parsing and the tokio-to-GPUI bridge stay headless so they can be
//! tested without a window or display server.

pub mod args;
pub mod bridge;
pub mod model;
pub mod send;
pub mod state;
