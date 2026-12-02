//! Audio stream format description.

use crate::{PcmError, PcmResult, PcmSampleFormat};

/// Describes the sample rate, channel count, and sample representation of
/// an interleaved PCM stream.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct AudioSpec {
    sample_rate: u32,
    channels: u16,
    sample_format: PcmSampleFormat,
}

impl AudioSpec {
    /// Creates an audio specification.
    ///
    /// # Errors
    /// Returns an error when the sample rate or channel count is zero.
    pub fn new(sample_rate: u32, channels: u16, sample_format: PcmSampleFormat) -> PcmResult<Self> {
        if sample_rate == 0 {
            return Err(PcmError::InvalidSampleRate);
        }
        if channels == 0 {
            return Err(PcmError::InvalidChannelCount);
        }
        Ok(Self { sample_rate, channels, sample_format })
    }

    /// Returns the number of samples per second, per channel.
    #[must_use]
    pub const fn sample_rate(self) -> u32 { self.sample_rate }

    /// Returns the number of interleaved channels.
    #[must_use]
    pub const fn channels(self) -> u16 { self.channels }

    /// Returns the PCM sample representation.
    #[must_use]
    pub const fn sample_format(self) -> PcmSampleFormat { self.sample_format }

    /// Returns the number of bytes in one interleaved audio frame.
    #[must_use]
    pub const fn bytes_per_frame(self) -> usize {
        self.sample_format.bytes_per_sample() * self.channels as usize
    }

    /// Returns the number of samples in one interleaved frame.
    #[must_use]
    pub const fn samples_per_frame(self) -> usize { self.channels as usize }

    /// Returns the byte rate, or None if multiplication overflows.
    #[must_use]
    pub const fn checked_byte_rate(self) -> Option<u64> {
        (self.sample_rate as u64).checked_mul(self.bytes_per_frame() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::AudioSpec;
    use crate::{PcmError, PcmSampleFormat};

    #[test]
    fn rejects_zero_sample_rate() {
        assert_eq!(AudioSpec::new(0, 2, PcmSampleFormat::I16Le), Err(PcmError::InvalidSampleRate));
    }

    #[test]
    fn rejects_zero_channels() {
        assert_eq!(AudioSpec::new(48_000, 0, PcmSampleFormat::I16Le), Err(PcmError::InvalidChannelCount));
    }

    #[test]
    fn calculates_interleaved_frame_and_byte_rates() {
        let spec = AudioSpec::new(48_000, 2, PcmSampleFormat::I24Le).expect("valid spec");
        assert_eq!(spec.bytes_per_frame(), 6);
        assert_eq!(spec.samples_per_frame(), 2);
        assert_eq!(spec.checked_byte_rate(), Some(288_000));
    }
}
