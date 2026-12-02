//! Bounded immutable media buffers.

use std::sync::Arc;

use crate::{MediaError, MediaTime, Result};

/// Default maximum size for one media buffer: 256 MiB.
pub const DEFAULT_MAX_BUFFER_SIZE: usize = 256 * 1024 * 1024;

/// Allocation limits applied when creating a MediaBuffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BufferLimits {
    max_buffer_size: usize,
}

impl BufferLimits {
    /// Creates limits with the supplied maximum buffer size in bytes.
    #[must_use]
    pub const fn new(max_buffer_size: usize) -> Self {
        Self { max_buffer_size }
    }

    /// Returns the maximum permitted buffer size in bytes.
    #[must_use]
    pub const fn max_buffer_size(self) -> usize {
        self.max_buffer_size
    }
}

impl Default for BufferLimits {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_BUFFER_SIZE)
    }
}

/// Timing metadata associated with a media buffer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BufferMetadata {
    presentation_time: Option<MediaTime>,
    decode_time: Option<MediaTime>,
    duration: Option<MediaTime>,
}

impl BufferMetadata {
    /// Creates buffer metadata and rejects negative durations.
    ///
    /// # Errors
    ///
    /// Returns NegativeDuration when the supplied duration is negative.
    #[must_use]
    pub fn new(
        presentation_time: Option<MediaTime>,
        decode_time: Option<MediaTime>,
        duration: Option<MediaTime>,
    ) -> Result<Self> {
        if duration.is_some_and(|time| time.value() < 0) {
            return Err(MediaError::NegativeDuration);
        }

        Ok(Self {
            presentation_time,
            decode_time,
            duration,
        })
    }

    /// Returns the presentation timestamp, if present.
    #[must_use]
    pub const fn presentation_time(self) -> Option<MediaTime> {
        self.presentation_time
    }

    /// Returns the decode timestamp, if present.
    #[must_use]
    pub const fn decode_time(self) -> Option<MediaTime> {
        self.decode_time
    }

    /// Returns the buffer duration, if present.
    #[must_use]
    pub const fn duration(self) -> Option<MediaTime> {
        self.duration
    }
}

/// An immutable, reference-counted byte buffer.
///
/// Cloning a buffer shares its allocation. The byte contents cannot be
/// mutated through this type, making it suitable for passing between
/// processing stages and threads without copying the payload.
#[derive(Clone, Debug)]
pub struct MediaBuffer {
    data: Arc<[u8]>,
    metadata: BufferMetadata,
}

impl MediaBuffer {
    /// Creates a buffer from a vector using the default allocation limit.
    ///
    /// # Errors
    ///
    /// Returns BufferTooLarge if the vector exceeds the default size limit.
    #[must_use]
    pub fn try_from_vec(data: Vec<u8>) -> Result<Self> {
        Self::try_from_vec_with_limits(data, BufferMetadata::default(), BufferLimits::default())
    }

    /// Creates a buffer from a vector using explicit metadata and limits.
    ///
    /// # Errors
    ///
    /// Returns BufferTooLarge if the vector exceeds the configured size limit.
    #[must_use]
    pub fn try_from_vec_with_limits(
        data: Vec<u8>,
        metadata: BufferMetadata,
        limits: BufferLimits,
    ) -> Result<Self> {
        Self::check_size(data.len(), limits)?;
        Ok(Self {
            data: Arc::from(data),
            metadata,
        })
    }

    /// Copies a byte slice into a buffer using the default allocation limit.
    ///
    /// # Errors
    ///
    /// Returns BufferTooLarge if the slice exceeds the default size limit.
    #[must_use]
    pub fn try_copy_from_slice(data: &[u8]) -> Result<Self> {
        Self::try_copy_from_slice_with_limits(
            data,
            BufferMetadata::default(),
            BufferLimits::default(),
        )
    }

    /// Copies a byte slice into a buffer using explicit metadata and limits.
    ///
    /// # Errors
    ///
    /// Returns BufferTooLarge if the slice exceeds the configured size limit.
    #[must_use]
    pub fn try_copy_from_slice_with_limits(
        data: &[u8],
        metadata: BufferMetadata,
        limits: BufferLimits,
    ) -> Result<Self> {
        Self::check_size(data.len(), limits)?;
        Self::try_from_vec_with_limits(data.to_vec(), metadata, limits)
    }

    /// Returns the buffer contents.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// Returns the buffer length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Returns whether the buffer contains no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Returns the timing metadata associated with this buffer.
    #[must_use]
    pub const fn metadata(&self) -> BufferMetadata {
        self.metadata
    }

    fn check_size(size: usize, limits: BufferLimits) -> Result<()> {
        if size > limits.max_buffer_size {
            return Err(MediaError::BufferTooLarge {
                requested: size,
                maximum: limits.max_buffer_size,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{BufferLimits, BufferMetadata, MediaBuffer};
    use crate::{MediaError, MediaTime};

    #[test]
    fn creates_and_shares_immutable_buffer() {
        let buffer = MediaBuffer::try_from_vec(vec![1, 2, 3]).expect("valid buffer");
        let clone = buffer.clone();

        assert_eq!(buffer.as_bytes(), &[1, 2, 3]);
        assert_eq!(clone.as_bytes(), &[1, 2, 3]);
    }

    #[test]
    fn rejects_buffer_over_limit() {
        let result = MediaBuffer::try_from_vec_with_limits(
            vec![1, 2, 3],
            BufferMetadata::default(),
            BufferLimits::new(2),
        );

        assert_eq!(
            result.err(),
            Some(MediaError::BufferTooLarge {
                requested: 3,
                maximum: 2,
            })
        );
    }

    #[test]
    fn accepts_empty_buffer_when_limit_is_zero() {
        let buffer = MediaBuffer::try_from_vec_with_limits(
            Vec::new(),
            BufferMetadata::default(),
            BufferLimits::new(0),
        )
        .expect("empty buffer is within limit");

        assert!(buffer.is_empty());
    }

    #[test]
    fn validates_non_negative_duration() {
        let negative = MediaTime::new(-1, 10).expect("valid timestamp");
        assert_eq!(
            BufferMetadata::new(None, None, Some(negative)),
            Err(MediaError::NegativeDuration)
        );
    }

    #[test]
    fn stores_timing_metadata() {
        let pts = MediaTime::new(12, 48_000).expect("valid timestamp");
        let duration = MediaTime::new(1, 48_000).expect("valid duration");
        let metadata = BufferMetadata::new(Some(pts), None, Some(duration))
            .expect("valid metadata");
        let buffer = MediaBuffer::try_from_vec_with_limits(
            vec![0; 4],
            metadata,
            BufferLimits::default(),
        )
        .expect("valid buffer");

        assert_eq!(buffer.metadata().presentation_time(), Some(pts));
        assert_eq!(buffer.metadata().duration(), Some(duration));
    }
}
