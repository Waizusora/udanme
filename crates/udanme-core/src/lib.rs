//! Shared, format-agnostic primitives for the udanme multimedia framework.
//!
//! This crate intentionally has no third-party dependencies. It provides
//! bounded immutable buffers, rational media timestamps, and common errors.
//! Codec, container, transport, and device-specific implementations belong
//! in separate crates.

mod buffer;
mod error;
mod time;

pub use buffer::{BufferLimits, BufferMetadata, MediaBuffer, DEFAULT_MAX_BUFFER_SIZE};
pub use error::{MediaError, Result};
pub use time::MediaTime;
