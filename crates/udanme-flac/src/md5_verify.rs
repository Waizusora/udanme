//! STREAMINFO MD5 verification for decoded FLAC PCM.
use md5::{Digest, Md5};
use crate::{FlacDecodedFrame, FlacStreamInfo};
#[cfg(test)]
use crate::parse_metadata;

/// Result of checking the STREAMINFO MD5 signature.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacMd5Status {
    /// The decoded PCM matches the non-zero STREAMINFO signature.
    Verified,
    /// STREAMINFO contains an all-zero signature, so no check was possible.
    NotPresent,
}

/// Errors produced while verifying the decoded PCM signature.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacMd5Error {
    /// A decoded frame has a channel count that differs from STREAMINFO.
    ChannelCountMismatch,
    /// A decoded frame has a sample width that differs from STREAMINFO.
    BitDepthMismatch,
    /// Decoded channels do not contain the same number of samples.
    BlockSizeMismatch,
    /// A decoded sample is outside the signed PCM range for STREAMINFO.
    SampleOutOfRange,
    /// The accumulated sample count overflows or differs from STREAMINFO.
    SampleCountMismatch,
    /// The calculated MD5 differs from the STREAMINFO signature.
    Mismatch {
        /// MD5 signature stored in STREAMINFO.
        expected: [u8; 16],
        /// MD5 signature calculated from decoded PCM.
        calculated: [u8; 16],
    },
}
impl core::fmt::Display for FlacMd5Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ChannelCountMismatch => f.write_str("decoded FLAC channel count differs from STREAMINFO"),
            Self::BitDepthMismatch => f.write_str("decoded FLAC bit depth differs from STREAMINFO"),
            Self::BlockSizeMismatch => f.write_str("decoded FLAC channels have different block sizes"),
            Self::SampleOutOfRange => f.write_str("decoded FLAC sample is outside its signed PCM range"),
            Self::SampleCountMismatch => f.write_str("decoded FLAC sample count differs from STREAMINFO"),
            Self::Mismatch { .. } => f.write_str("decoded FLAC PCM MD5 does not match STREAMINFO"),
        }
    }
}
impl std::error::Error for FlacMd5Error {}

/// Incremental verifier for the decoded PCM represented by FLAC frames.
///
/// Samples are fed to MD5 in sample-major channel order, signed little-endian,
/// with sign extension to the next whole-byte width as required by RFC 9639.
/// The verifier retains only the MD5 state and accumulated sample count.
pub struct FlacMd5Verifier {
    stream_info: FlacStreamInfo,
    digest: Md5,
    samples_per_channel: u64,
}
impl FlacMd5Verifier {
    /// Creates a verifier for a stream's STREAMINFO metadata.
    #[must_use]
    pub fn new(stream_info: FlacStreamInfo) -> Self {
        Self { stream_info, digest: Md5::new(), samples_per_channel: 0 }
    }

    /// Adds one fully decoded frame to the checksum.
    ///
    /// # Errors
    /// Returns an error for inconsistent channel geometry, invalid sample
    /// values, or sample-count overflow.
    pub fn update_frame(&mut self, frame: &FlacDecodedFrame) -> Result<(), FlacMd5Error> {
        if frame.channel_count() != usize::from(self.stream_info.channels()) {
            return Err(FlacMd5Error::ChannelCountMismatch);
        }
        if frame.header().bits_per_sample() != self.stream_info.bits_per_sample() {
            return Err(FlacMd5Error::BitDepthMismatch);
        }
        let block_size = frame.block_size();
        if frame.channels().iter().any(|channel| channel.len() != block_size) {
            return Err(FlacMd5Error::BlockSizeMismatch);
        }
        let next_count = self.samples_per_channel
            .checked_add(u64::try_from(block_size).map_err(|_| FlacMd5Error::SampleCountMismatch)?)
            .ok_or(FlacMd5Error::SampleCountMismatch)?;
        let bits = self.stream_info.bits_per_sample();
        let min = -(1i128 << (bits - 1));
        let max = (1i128 << (bits - 1)) - 1;
        if frame.channels().iter().flatten()
            .any(|sample| !(min..=max).contains(&i128::from(*sample))) {
            return Err(FlacMd5Error::SampleOutOfRange);
        }
        let sample_bytes = usize::from(bits.div_ceil(8));
        for sample_index in 0..block_size {
            for channel in frame.channels() {
                let encoded = channel[sample_index].to_le_bytes();
                self.digest.update(&encoded[..sample_bytes]);
            }
        }
        self.samples_per_channel = next_count;
        Ok(())
    }

    /// Returns the accumulated number of samples per channel.
    #[must_use]
    pub const fn samples_per_channel(&self) -> u64 { self.samples_per_channel }

    /// Finalizes verification against STREAMINFO.
    ///
    /// An all-zero STREAMINFO MD5 field is treated as unavailable and returns
    /// NotPresent, after still checking a declared non-zero sample count.
    ///
    /// # Errors
    /// Returns an error if the decoded sample count differs from a non-zero
    /// STREAMINFO total or if the calculated signature does not match.
    pub fn finish(self) -> Result<FlacMd5Status, FlacMd5Error> {
        if self.stream_info.total_samples() != 0
            && self.samples_per_channel != self.stream_info.total_samples() {
            return Err(FlacMd5Error::SampleCountMismatch);
        }
        let expected = self.stream_info.md5();
        if expected == [0; 16] { return Ok(FlacMd5Status::NotPresent); }
        let calculated: [u8; 16] = self.digest.finalize().into();
        if calculated != expected {
            return Err(FlacMd5Error::Mismatch { expected, calculated });
        }
        Ok(FlacMd5Status::Verified)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlacBlockingStrategy, FlacChannelAssignment, FlacFrameHeader};

    fn info(bits: u8, channels: u8, total: u64, md5: [u8; 16]) -> FlacStreamInfo {
        let mut bytes = b"fLaC".to_vec();
        bytes.extend_from_slice(&[0x80, 0, 0, 34]);
        let mut data = [0u8; 34];
        data[..2].copy_from_slice(&16u16.to_be_bytes());
        data[2..4].copy_from_slice(&4096u16.to_be_bytes());
        let packed = (48_000u64 << 44)
            | (u64::from(channels - 1) << 41)
            | (u64::from(bits - 1) << 36)
            | total;
        data[10..18].copy_from_slice(&packed.to_be_bytes());
        data[18..34].copy_from_slice(&md5);
        bytes.extend_from_slice(&data);
        parse_metadata(&bytes).unwrap().0.stream_info()
    }
    fn decoded(bits: u8, channels: Vec<Vec<i64>>) -> FlacDecodedFrame {
        let block = channels.first().map_or(0, Vec::len) as u32;
        FlacDecodedFrame {
            header: FlacFrameHeader {
                strategy: FlacBlockingStrategy::Fixed, number: 0, block,
                rate: 48_000,
                assignment: FlacChannelAssignment::Independent(channels.len() as u8),
                channels: channels.len() as u8, bits, size: 8,
            },
            channels,
        }
    }
    fn hex16(value: &str) -> [u8; 16] {
        let mut result = [0; 16];
        for (index, byte) in result.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).unwrap();
        }
        result
    }

    #[test]
    fn verifies_rfc_9639_interleaved_stereo_example() {
        let expected = hex16("3e84b41807dc690307586a3dad1a2e0f");
        let mut verifier = FlacMd5Verifier::new(info(16, 2, 1, expected));
        verifier.update_frame(&decoded(16, vec![vec![25_588], vec![10_416]])).unwrap();
        assert_eq!(verifier.finish(), Ok(FlacMd5Status::Verified));
    }

    #[test]
    fn sign_extends_non_byte_aligned_samples_to_three_bytes() {
        let expected = hex16("723fa6fcd0e4a5552e226e3600e5053d");
        let mut verifier = FlacMd5Verifier::new(info(20, 2, 2, expected));
        verifier.update_frame(&decoded(20, vec![vec![-1, 1], vec![2, -2]])).unwrap();
        assert_eq!(verifier.finish(), Ok(FlacMd5Status::Verified));
    }

    #[test]
    fn handles_multiple_frames_and_missing_signature() {
        let mut verifier = FlacMd5Verifier::new(info(16, 1, 2, [0; 16]));
        verifier.update_frame(&decoded(16, vec![vec![1]])).unwrap();
        verifier.update_frame(&decoded(16, vec![vec![-1]])).unwrap();
        assert_eq!(verifier.samples_per_channel(), 2);
        assert_eq!(verifier.finish(), Ok(FlacMd5Status::NotPresent));
    }

    #[test]
    fn rejects_mismatch_geometry_and_sample_count() {
        let wrong = hex16("00000000000000000000000000000001");
        let mut verifier = FlacMd5Verifier::new(info(16, 1, 1, wrong));
        verifier.update_frame(&decoded(16, vec![vec![1]])).unwrap();
        assert!(matches!(verifier.finish(), Err(FlacMd5Error::Mismatch { .. })));

        let mut verifier = FlacMd5Verifier::new(info(16, 2, 1, [0; 16]));
        assert_eq!(verifier.update_frame(&decoded(16, vec![vec![1]])).err(),
            Some(FlacMd5Error::ChannelCountMismatch));

        let mut verifier = FlacMd5Verifier::new(info(16, 1, 2, [0; 16]));
        verifier.update_frame(&decoded(16, vec![vec![1]])).unwrap();
        assert_eq!(verifier.finish().err(), Some(FlacMd5Error::SampleCountMismatch));
    }

    #[test]
    fn rejects_out_of_range_samples_and_bit_depth_mismatch() {
        let mut verifier = FlacMd5Verifier::new(info(8, 1, 0, [0; 16]));
        assert_eq!(verifier.update_frame(&decoded(8, vec![vec![128]])).err(),
            Some(FlacMd5Error::SampleOutOfRange));
        assert_eq!(verifier.update_frame(&decoded(16, vec![vec![0]])).err(),
            Some(FlacMd5Error::BitDepthMismatch));
    }
}
