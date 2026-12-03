//! FLAC stereo interchannel decorrelation reconstruction.
use crate::{FlacChannelAssignment, FlacSubframeSamples};

/// Reconstructed left and right PCM channels.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacStereoSamples { left: Vec<i64>, right: Vec<i64> }
impl FlacStereoSamples {
    /// Returns the reconstructed left-channel samples.
    #[must_use] pub fn left(&self) -> &[i64] { &self.left }
    /// Returns the reconstructed right-channel samples.
    #[must_use] pub fn right(&self) -> &[i64] { &self.right }
    /// Returns the number of samples in each channel.
    #[must_use] pub fn len(&self) -> usize { self.left.len() }
    /// Returns whether both channels contain no samples.
    #[must_use] pub fn is_empty(&self) -> bool { self.left.is_empty() }
}

/// Errors produced while reconstructing FLAC stereo decorrelation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacStereoDecodeError {
    /// The channel assignment is independent rather than a stereo decorrelation mode.
    UnsupportedAssignment,
    /// The stream bit depth is outside the FLAC range.
    InvalidBitDepth,
    /// The two decoded subframes contain different numbers of samples.
    MismatchedBlockSize,
    /// A coded subframe sample exceeds the bit width required by its channel role.
    InputSampleOutOfRange,
    /// A reconstructed left or right sample exceeds the stream bit depth.
    OutputSampleOutOfRange,
}
impl core::fmt::Display for FlacStereoDecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::UnsupportedAssignment => "unsupported FLAC stereo channel assignment",
            Self::InvalidBitDepth => "invalid FLAC stereo sample bit depth",
            Self::MismatchedBlockSize => "FLAC stereo subframes have different block sizes",
            Self::InputSampleOutOfRange => "FLAC coded stereo sample exceeds its channel width",
            Self::OutputSampleOutOfRange => "reconstructed FLAC sample exceeds stream bit depth",
        })
    }
}
impl std::error::Error for FlacStereoDecodeError {}

/// Reconstructs a stereo block from its two decorrelated subframes.
///
/// The arguments are in the subframe order defined by the frame assignment:
/// left/side, side/right, or mid/side. The side channel uses one more bit than
/// the stream bit depth. Mid-side reconstruction restores the discarded
/// mid-channel least-significant bit from side parity.
///
/// # Errors
/// Returns an error for independent-channel assignment, invalid bit depth,
/// unequal block lengths, coded samples outside their specified widths, or
/// reconstructed samples outside the stream's signed PCM range.
pub fn reconstruct_stereo(
    assignment: FlacChannelAssignment,
    bits_per_sample: u8,
    first: &FlacSubframeSamples,
    second: &FlacSubframeSamples,
) -> Result<FlacStereoSamples, FlacStereoDecodeError> {
    if !(4..=32).contains(&bits_per_sample) {
        return Err(FlacStereoDecodeError::InvalidBitDepth);
    }
    if first.samples().len() != second.samples().len() {
        return Err(FlacStereoDecodeError::MismatchedBlockSize);
    }
    let base_min = -(1i128 << (bits_per_sample - 1));
    let base_max = (1i128 << (bits_per_sample - 1)) - 1;
    let side_min = -(1i128 << bits_per_sample);
    let side_max = (1i128 << bits_per_sample) - 1;
    let mut left = Vec::with_capacity(first.samples().len());
    let mut right = Vec::with_capacity(first.samples().len());

    for (&a, &b) in first.samples().iter().zip(second.samples()) {
        let (l, r) = match assignment {
            FlacChannelAssignment::LeftSide => {
                let side = i128::from(b);
                if !(base_min..=base_max).contains(&i128::from(a))
                    || !(side_min..=side_max).contains(&side) {
                    return Err(FlacStereoDecodeError::InputSampleOutOfRange);
                }
                (i128::from(a), i128::from(a) - side)
            }
            FlacChannelAssignment::RightSide => {
                let side = i128::from(a);
                if !(side_min..=side_max).contains(&side)
                    || !(base_min..=base_max).contains(&i128::from(b)) {
                    return Err(FlacStereoDecodeError::InputSampleOutOfRange);
                }
                (side + i128::from(b), i128::from(b))
            }
            FlacChannelAssignment::MidSide => {
                let mid = i128::from(a);
                let side = i128::from(b);
                if !(base_min..=base_max).contains(&mid)
                    || !(side_min..=side_max).contains(&side) {
                    return Err(FlacStereoDecodeError::InputSampleOutOfRange);
                }
                // Recover the lost mid low bit from the parity of the side sample.
                let restored_mid = mid * 2 + (side & 1);
                ((restored_mid + side) / 2, (restored_mid - side) / 2)
            }
            FlacChannelAssignment::Independent(_) =>
                return Err(FlacStereoDecodeError::UnsupportedAssignment),
        };
        if !(base_min..=base_max).contains(&l) || !(base_min..=base_max).contains(&r) {
            return Err(FlacStereoDecodeError::OutputSampleOutOfRange);
        }
        left.push(i64::try_from(l).map_err(|_| FlacStereoDecodeError::OutputSampleOutOfRange)?);
        right.push(i64::try_from(r).map_err(|_| FlacStereoDecodeError::OutputSampleOutOfRange)?);
    }
    Ok(FlacStereoSamples { left, right })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn samples(values: &[i64]) -> FlacSubframeSamples {
        FlacSubframeSamples { samples: values.to_vec(), consumed_bits: 0 }
    }
    #[test]
    fn reconstructs_left_side_assignment() {
        let decoded = reconstruct_stereo(FlacChannelAssignment::LeftSide, 16,
            &samples(&[100, -100]), &samples(&[20, -30])).unwrap();
        assert_eq!(decoded.left(), &[100, -100]);
        assert_eq!(decoded.right(), &[80, -70]);
    }
    #[test]
    fn reconstructs_right_side_assignment() {
        let decoded = reconstruct_stereo(FlacChannelAssignment::RightSide, 16,
            &samples(&[20, -30]), &samples(&[80, -70])).unwrap();
        assert_eq!(decoded.left(), &[100, -100]);
        assert_eq!(decoded.right(), &[80, -70]);
    }
    #[test]
    fn reconstructs_mid_side_with_odd_positive_and_negative_side() {
        let decoded = reconstruct_stereo(FlacChannelAssignment::MidSide, 16,
            &samples(&[1, 1, -2, -2]), &samples(&[1, -1, -1, 1])).unwrap();
        assert_eq!(decoded.left(), &[2, 1, -2, -1]);
        assert_eq!(decoded.right(), &[1, 2, -1, -2]);
    }
    #[test]
    fn rejects_invalid_assignment_lengths_widths_and_output_overflow() {
        assert_eq!(reconstruct_stereo(FlacChannelAssignment::Independent(2), 16,
            &samples(&[1]), &samples(&[1])).err(),
            Some(FlacStereoDecodeError::UnsupportedAssignment));
        assert_eq!(reconstruct_stereo(FlacChannelAssignment::LeftSide, 16,
            &samples(&[1]), &samples(&[])).err(),
            Some(FlacStereoDecodeError::MismatchedBlockSize));
        assert_eq!(reconstruct_stereo(FlacChannelAssignment::LeftSide, 3,
            &samples(&[1]), &samples(&[0])).err(),
            Some(FlacStereoDecodeError::InvalidBitDepth));
        assert_eq!(reconstruct_stereo(FlacChannelAssignment::LeftSide, 8,
            &samples(&[127]), &samples(&[-1])).err(),
            Some(FlacStereoDecodeError::OutputSampleOutOfRange));
        assert_eq!(reconstruct_stereo(FlacChannelAssignment::MidSide, 8,
            &samples(&[0]), &samples(&[256])).err(),
            Some(FlacStereoDecodeError::InputSampleOutOfRange));
    }
}
