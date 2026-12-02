//! Common error types used by udanme core primitives.

use core::fmt;

/// Result type used by udanme core operations.
pub type Result<T> = core::result::Result<T, MediaError>;

/// Errors produced by udanme's format-agnostic core.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MediaError {
    /// A time scale was zero.
    InvalidTimeScale,
    /// A media buffer exceeded its configured maximum size.
    BufferTooLarge {
        /// Requested buffer size in bytes.
        requested: usize,
        /// Configured maximum buffer size in bytes.
        maximum: usize,
    },
    /// A timestamp calculation exceeded the representable range.
    TimeOverflow,
    /// A media duration was negative.
    NegativeDuration,
}

impl fmt::Display for MediaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTimeScale => formatter.write_str("time scale must be greater than zero"),
            Self::BufferTooLarge { requested, maximum } => {
                write!(
                    formatter,
                    "buffer size {requested} bytes exceeds configured maximum of {maximum} bytes"
                )
            }
            Self::TimeOverflow => formatter.write_str("media time calculation overflowed"),
            Self::NegativeDuration => formatter.write_str("media duration cannot be negative"),
        }
    }
}

impl std::error::Error for MediaError {}
