//! FLAC subframe-header parsing. Sample reconstruction is not included.

use crate::FlacChannelAssignment;

/// The coding method declared by a FLAC subframe header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacSubframeType {
    /// A single constant sample is stored for the whole block.
    Constant,
    /// Samples are stored verbatim without prediction.
    Verbatim,
    /// Fixed predictor.
    Fixed {
        /// Prediction order (0 through 4).
        order: u8,
    },
    /// Linear predictor.
    LinearPredictive {
        /// Prediction order (1 through 32).
        order: u8,
    },
}

/// Parsed fields from one FLAC subframe header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlacSubframeHeader {
    kind: FlacSubframeType,
    wasted_bits: u8,
    effective_bits: u8,
    consumed_bits: usize,
}

impl FlacSubframeHeader {
    /// Returns the subframe coding method.
    #[must_use]
    pub const fn subframe_type(self) -> FlacSubframeType { self.kind }
    /// Returns the number of wasted least-significant bits per sample.
    #[must_use]
    pub const fn wasted_bits(self) -> u8 { self.wasted_bits }
    /// Returns the sample width used to read this subframe, including side-channel extension.
    #[must_use]
    pub const fn effective_bits_per_sample(self) -> u8 { self.effective_bits }
    /// Returns the number of bits consumed by this header, including the wasted-bits unary code.
    #[must_use]
    pub const fn consumed_bits(self) -> usize { self.consumed_bits }
}

/// Errors produced while parsing a FLAC subframe header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacSubframeHeaderError {
    /// The bit offset or input does not contain a complete header.
    TruncatedInput,
    /// The mandatory zero padding bit is set.
    NonZeroPadding,
    /// The subframe type code is reserved by the FLAC format.
    ReservedType,
    /// The channel index is outside the channel assignment.
    InvalidChannelIndex,
    /// The stream bit depth is outside the supported FLAC range.
    InvalidBitDepth,
    /// The wasted-bits count leaves no bits for sample data.
    InvalidWastedBits,
}

impl core::fmt::Display for FlacSubframeHeaderError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::TruncatedInput => "truncated FLAC subframe header",
            Self::NonZeroPadding => "non-zero FLAC subframe padding bit",
            Self::ReservedType => "reserved FLAC subframe type",
            Self::InvalidChannelIndex => "channel index is outside the channel assignment",
            Self::InvalidBitDepth => "invalid FLAC sample bit depth",
            Self::InvalidWastedBits => "invalid FLAC wasted-bits count",
        })
    }
}

impl std::error::Error for FlacSubframeHeaderError {}

/// Returns the effective sample width for a channel in a FLAC channel assignment.
///
/// Stereo side channels require one additional bit. The channel index follows
/// the subframe order defined by the frame channel assignment.
///
/// # Errors
/// Returns an error for an invalid channel index or base sample width.
pub fn effective_channel_bits(
    assignment: FlacChannelAssignment,
    channel_index: u8,
    bits_per_sample: u8,
) -> Result<u8, FlacSubframeHeaderError> {
    if !(4..=32).contains(&bits_per_sample) {
        return Err(FlacSubframeHeaderError::InvalidBitDepth);
    }
    let channels = match assignment {
        FlacChannelAssignment::Independent(count) => count,
        FlacChannelAssignment::LeftSide
        | FlacChannelAssignment::RightSide
        | FlacChannelAssignment::MidSide => 2,
    };
    if channel_index >= channels {
        return Err(FlacSubframeHeaderError::InvalidChannelIndex);
    }
    let is_side = match assignment {
        FlacChannelAssignment::Independent(_) => false,
        FlacChannelAssignment::LeftSide => channel_index == 1,
        FlacChannelAssignment::RightSide | FlacChannelAssignment::MidSide => channel_index == 0
            && matches!(assignment, FlacChannelAssignment::RightSide),
    } || matches!(assignment, FlacChannelAssignment::MidSide) && channel_index == 1;
    Ok(bits_per_sample + u8::from(is_side))
}

/// Parses one FLAC subframe header from a bit-addressed frame payload.
///
/// Bits are read most-significant-bit first. `bit_offset` is relative to the
/// first byte in `input`; it allows callers to parse successive subframes
/// without copying or byte-aligning the frame payload.
///
/// # Errors
/// Returns an error for reserved codes, invalid padding, truncated input,
/// invalid channel metadata, or a wasted-bits count that consumes the sample width.
pub fn parse_subframe_header(
    input: &[u8],
    bit_offset: usize,
    assignment: FlacChannelAssignment,
    channel_index: u8,
    bits_per_sample: u8,
) -> Result<FlacSubframeHeader, FlacSubframeHeaderError> {
    let effective_bits = effective_channel_bits(assignment, channel_index, bits_per_sample)?;
    let mut cursor = bit_offset;

    if read_bit(input, &mut cursor)? {
        return Err(FlacSubframeHeaderError::NonZeroPadding);
    }
    let type_code = read_bits(input, &mut cursor, 6)? as u8;
    let kind = match type_code {
        0 => FlacSubframeType::Constant,
        1 => FlacSubframeType::Verbatim,
        8..=12 => FlacSubframeType::Fixed { order: type_code - 8 },
        32..=63 => FlacSubframeType::LinearPredictive { order: type_code - 31 },
        _ => return Err(FlacSubframeHeaderError::ReservedType),
    };

    let has_wasted_bits = read_bit(input, &mut cursor)?;
    let wasted_bits = if has_wasted_bits {
        let mut zero_count = 0u8;
        loop {
            if read_bit(input, &mut cursor)? {
                break;
            }
            zero_count = zero_count.checked_add(1)
                .ok_or(FlacSubframeHeaderError::InvalidWastedBits)?;
            if zero_count >= effective_bits {
                return Err(FlacSubframeHeaderError::InvalidWastedBits);
            }
        }
        zero_count.checked_add(1).ok_or(FlacSubframeHeaderError::InvalidWastedBits)?
    } else {
        0
    };

    if wasted_bits >= effective_bits {
        return Err(FlacSubframeHeaderError::InvalidWastedBits);
    }

    Ok(FlacSubframeHeader {
        kind,
        wasted_bits,
        effective_bits,
        consumed_bits: cursor - bit_offset,
    })
}

fn read_bit(input: &[u8], cursor: &mut usize) -> Result<bool, FlacSubframeHeaderError> {
    let byte_index = *cursor / 8;
    let bit_index = 7 - (*cursor % 8);
    let byte = *input.get(byte_index).ok_or(FlacSubframeHeaderError::TruncatedInput)?;
    *cursor = cursor.checked_add(1).ok_or(FlacSubframeHeaderError::TruncatedInput)?;
    Ok((byte >> bit_index) & 1 != 0)
}

fn read_bits(
    input: &[u8],
    cursor: &mut usize,
    count: usize,
) -> Result<u64, FlacSubframeHeaderError> {
    let mut value = 0u64;
    for _ in 0..count {
        value = (value << 1) | u64::from(read_bit(input, cursor)?);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(bits: &[bool]) -> Vec<u8> {
        let mut bytes = vec![0; bits.len().div_ceil(8)];
        for (index, bit) in bits.iter().copied().enumerate() {
            if bit {
                bytes[index / 8] |= 1 << (7 - index % 8);
            }
        }
        bytes
    }

    fn header(type_code: u8, wasted_unary: Option<u8>) -> Vec<u8> {
        let mut bits = vec![false];
        for shift in (0..6).rev() {
            bits.push((type_code >> shift) & 1 != 0);
        }
        if let Some(wasted) = wasted_unary {
            bits.push(true);
            bits.extend(core::iter::repeat_n(false, usize::from(wasted - 1)));
            bits.push(true);
        } else {
            bits.push(false);
        }
        packed(&bits)
    }

    #[test]
    fn parses_all_subframe_families() {
        for (code, expected) in [
            (0, FlacSubframeType::Constant),
            (1, FlacSubframeType::Verbatim),
            (8, FlacSubframeType::Fixed { order: 0 }),
            (12, FlacSubframeType::Fixed { order: 4 }),
            (32, FlacSubframeType::LinearPredictive { order: 1 }),
            (63, FlacSubframeType::LinearPredictive { order: 32 }),
        ] {
            let parsed = parse_subframe_header(
                &header(code, None), 0, FlacChannelAssignment::Independent(2), 0, 16,
            ).unwrap();
            assert_eq!(parsed.subframe_type(), expected);
            assert_eq!(parsed.consumed_bits(), 8);
        }
    }

    #[test]
    fn parses_wasted_bits_and_non_aligned_offset() {
        // Prefix bit, zero padding, type 0, wasted flag, unary 0,1.
        let bits = vec![true, false, false, false, false, false, false, false, true, false, true];
        let bytes = packed(&bits);
        let parsed = parse_subframe_header(
            &bytes, 1, FlacChannelAssignment::Independent(1), 0, 16,
        ).unwrap();
        assert_eq!(parsed.wasted_bits(), 2);
        assert_eq!(parsed.consumed_bits(), 10);
    }

    #[test]
    fn applies_side_channel_bit_depth_extension() {
        let assignment = FlacChannelAssignment::MidSide;
        assert_eq!(effective_channel_bits(assignment, 0, 16), Ok(16));
        assert_eq!(effective_channel_bits(assignment, 1, 16), Ok(17));
        assert_eq!(effective_channel_bits(FlacChannelAssignment::LeftSide, 1, 24), Ok(25));
        assert_eq!(effective_channel_bits(FlacChannelAssignment::RightSide, 0, 24), Ok(25));
    }

    #[test]
    fn rejects_reserved_codes_padding_and_invalid_wasted_bits() {
        assert_eq!(
            parse_subframe_header(&header(2, None), 0, FlacChannelAssignment::Independent(1), 0, 16).err(),
            Some(FlacSubframeHeaderError::ReservedType),
        );
        assert_eq!(
            parse_subframe_header(&[0x80], 0, FlacChannelAssignment::Independent(1), 0, 16).err(),
            Some(FlacSubframeHeaderError::NonZeroPadding),
        );
        assert_eq!(
            parse_subframe_header(&header(0, Some(16)), 0, FlacChannelAssignment::Independent(1), 0, 16).err(),
            Some(FlacSubframeHeaderError::InvalidWastedBits),
        );
    }

    #[test]
    fn rejects_truncated_input_and_invalid_channels() {
        assert_eq!(
            parse_subframe_header(&[], 0, FlacChannelAssignment::Independent(1), 0, 16).err(),
            Some(FlacSubframeHeaderError::TruncatedInput),
        );
        assert_eq!(
            parse_subframe_header(&[0], 0, FlacChannelAssignment::Independent(1), 1, 16).err(),
            Some(FlacSubframeHeaderError::InvalidChannelIndex),
        );
    }
}


/// Errors produced while decoding constant or verbatim subframe payloads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacSubframeDecodeError {
    /// The requested block size is zero or exceeds the FLAC limit.
    InvalidBlockSize,
    /// The subframe uses a predictor type not handled by this decoder.
    UnsupportedSubframeType,
    /// The input ends before the requested sample payload is complete.
    TruncatedInput,
    /// A decoded or wasted-bit-restored sample exceeds the supported signed range.
    SampleOverflow,
    /// Residual data is malformed or inconsistent with the block geometry.
    InvalidResidualData,
}
impl core::fmt::Display for FlacSubframeDecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::InvalidBlockSize => "invalid FLAC subframe block size",
            Self::UnsupportedSubframeType => "predictor subframe decoding is not implemented",
            Self::TruncatedInput => "truncated FLAC subframe payload",
            Self::SampleOverflow => "FLAC sample overflows signed 64-bit range",
            Self::InvalidResidualData => "invalid FLAC residual data",
        })
    }
}
impl std::error::Error for FlacSubframeDecodeError {}

/// Decoded samples and the number of payload bits consumed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacSubframeSamples { pub(crate) samples: Vec<i64>, pub(crate) consumed_bits: usize }
impl FlacSubframeSamples {
    /// Returns the decoded samples in channel order.
    #[must_use]
    pub fn samples(&self) -> &[i64] { &self.samples }

    /// Returns the number of payload bits consumed, excluding the subframe header.
    #[must_use]
    pub const fn consumed_bits(&self) -> usize { self.consumed_bits }
}

/// Decode Constant or Verbatim payloads, restoring wasted least-significant bits.
pub fn decode_constant_or_verbatim_subframe(
    input: &[u8], bit_offset: usize, header: FlacSubframeHeader, block_size: u32,
) -> Result<FlacSubframeSamples, FlacSubframeDecodeError> {
    if block_size == 0 || block_size > 65_535 {
        return Err(FlacSubframeDecodeError::InvalidBlockSize);
    }
    let count = match header.subframe_type() {
        FlacSubframeType::Constant => 1,
        FlacSubframeType::Verbatim => block_size,
        _ => return Err(FlacSubframeDecodeError::UnsupportedSubframeType),
    };
    let width = header.effective_bits_per_sample() - header.wasted_bits();
    if width == 0 || width > 33 { return Err(FlacSubframeDecodeError::SampleOverflow); }
    let mut cursor = bit_offset;
    let mut samples = Vec::with_capacity(block_size as usize);
    for _ in 0..count {
        let raw = read_payload_bits(input, &mut cursor, usize::from(width))?;
        let sign = 1u64 << (width - 1);
        let signed = if raw & sign == 0 { i128::from(raw) }
            else { i128::from(raw) - (1i128 << width) };
        let restored = signed.checked_mul(1i128 << header.wasted_bits())
            .ok_or(FlacSubframeDecodeError::SampleOverflow)?;
        samples.push(i64::try_from(restored)
            .map_err(|_| FlacSubframeDecodeError::SampleOverflow)?);
    }
    if header.subframe_type() == FlacSubframeType::Constant {
        samples.resize(block_size as usize, samples[0]);
    }
    Ok(FlacSubframeSamples { samples, consumed_bits: cursor - bit_offset })
}

fn read_payload_bits(input: &[u8], cursor: &mut usize, count: usize)
    -> Result<u64, FlacSubframeDecodeError> {
    let mut value = 0u64;
    for _ in 0..count {
        let byte = *input.get(*cursor / 8).ok_or(FlacSubframeDecodeError::TruncatedInput)?;
        let bit = 7 - (*cursor % 8);
        *cursor = cursor.checked_add(1).ok_or(FlacSubframeDecodeError::TruncatedInput)?;
        value = (value << 1) | u64::from((byte >> bit) & 1);
    }
    Ok(value)
}

#[cfg(test)]
mod payload_tests {
    use super::*;
    fn make_header(code: u8, wasted: Option<u8>, bits: u8) -> FlacSubframeHeader {
        let mut bits_vec = vec![false];
        for shift in (0..6).rev() { bits_vec.push((code >> shift) & 1 != 0); }
        if let Some(n) = wasted {
            bits_vec.push(true);
            bits_vec.extend(core::iter::repeat_n(false, usize::from(n - 1)));
            bits_vec.push(true);
        } else { bits_vec.push(false); }
        let mut bytes = vec![0; bits_vec.len().div_ceil(8)];
        for (i, bit) in bits_vec.into_iter().enumerate() {
            if bit { bytes[i / 8] |= 1 << (7 - i % 8); }
        }
        parse_subframe_header(&bytes, 0, FlacChannelAssignment::Independent(1), 0, bits).unwrap()
    }
    #[test]
    fn constant_and_verbatim_decode_signed_samples() {
        let h = make_header(0, None, 8);
        assert_eq!(decode_constant_or_verbatim_subframe(&[0xfe], 0, h, 3).unwrap().samples(), &[-2,-2,-2]);
        let h = make_header(1, None, 8);
        assert_eq!(decode_constant_or_verbatim_subframe(&[0x01,0xff], 0, h, 2).unwrap().samples(), &[1,-1]);
    }
    #[test]
    fn restores_wasted_bits_and_supports_bit_offset() {
        let h = make_header(1, Some(2), 8);
        assert_eq!(decode_constant_or_verbatim_subframe(&[0x01,0xfc], 2, h, 2).unwrap().samples(), &[4,-4]);
    }
    #[test]
    fn rejects_unsupported_truncated_and_invalid() {
        let h = make_header(8, None, 16);
        assert_eq!(decode_constant_or_verbatim_subframe(&[],0,h,1).err(),Some(FlacSubframeDecodeError::UnsupportedSubframeType));
        let h = make_header(1, None, 16);
        assert_eq!(decode_constant_or_verbatim_subframe(&[],0,h,1).err(),Some(FlacSubframeDecodeError::TruncatedInput));
        assert_eq!(decode_constant_or_verbatim_subframe(&[],0,h,0).err(),Some(FlacSubframeDecodeError::InvalidBlockSize));
    }
}


/// Reconstructs a fixed-predictor subframe of order zero through four.
/// bit_offset points to the first warm-up sample, after the parsed header.
/// Returned samples include restored wasted bits; consumed_bits excludes the header.
pub fn decode_fixed_subframe(
    input: &[u8], bit_offset: usize, header: FlacSubframeHeader, block_size: u32,
) -> Result<FlacSubframeSamples, FlacSubframeDecodeError> {
    use crate::{parse_residual_header, parse_residual_partition, FlacResidualHeaderError, FlacResidualPartitionError};
    if block_size == 0 || block_size > 65_535 {
        return Err(FlacSubframeDecodeError::InvalidBlockSize);
    }
    let order = match header.subframe_type() {
        FlacSubframeType::Fixed { order } if order <= 4 => order,
        _ => return Err(FlacSubframeDecodeError::UnsupportedSubframeType),
    };
    if u32::from(order) > block_size { return Err(FlacSubframeDecodeError::InvalidBlockSize); }
    let width = header.effective_bits_per_sample() - header.wasted_bits();
    let mut cursor = bit_offset;
    let mut samples = Vec::with_capacity(block_size as usize);
    for _ in 0..order {
        let raw = read_fixed_payload_bits(input, &mut cursor, usize::from(width))?;
        samples.push(sign_extend_fixed_sample(raw, width));
    }
    let residual_header = parse_residual_header(input, cursor, block_size, order)
        .map_err(|e| match e {
            FlacResidualHeaderError::TruncatedInput => FlacSubframeDecodeError::TruncatedInput,
            _ => FlacSubframeDecodeError::InvalidResidualData,
        })?;
    cursor = cursor.checked_add(residual_header.consumed_bits())
        .ok_or(FlacSubframeDecodeError::SampleOverflow)?;
    for partition in 0..residual_header.partition_count() {
        let count = if partition == 0 { residual_header.first_partition_samples() }
            else { residual_header.samples_per_partition() };
        let decoded = parse_residual_partition(input, cursor, residual_header.coding_method(), count)
            .map_err(|e| match e {
                FlacResidualPartitionError::TruncatedInput => FlacSubframeDecodeError::TruncatedInput,
                _ => FlacSubframeDecodeError::InvalidResidualData,
            })?;
        cursor = cursor.checked_add(decoded.consumed_bits())
            .ok_or(FlacSubframeDecodeError::SampleOverflow)?;
        for residual in decoded.values() {
            let n = samples.len();
            let s = |back: usize| i128::from(samples[n - back]);
            let prediction = match order {
                0 => 0,
                1 => s(1),
                2 => 2 * s(1) - s(2),
                3 => 3 * s(1) - 3 * s(2) + s(3),
                4 => 4 * s(1) - 6 * s(2) + 4 * s(3) - s(4),
                _ => unreachable!(),
            };
            let value = prediction.checked_add(i128::from(*residual))
                .ok_or(FlacSubframeDecodeError::SampleOverflow)?;
            let min = -(1i128 << (width - 1));
            let max = (1i128 << (width - 1)) - 1;
            if value < min || value > max { return Err(FlacSubframeDecodeError::SampleOverflow); }
            samples.push(i64::try_from(value).map_err(|_| FlacSubframeDecodeError::SampleOverflow)?);
        }
    }
    if samples.len() != block_size as usize {
        return Err(FlacSubframeDecodeError::InvalidResidualData);
    }
    let scale = 1i128 << header.wasted_bits();
    for sample in &mut samples {
        *sample = i64::try_from(i128::from(*sample) * scale)
            .map_err(|_| FlacSubframeDecodeError::SampleOverflow)?;
    }
    Ok(FlacSubframeSamples { samples, consumed_bits: cursor - bit_offset })
}

fn read_fixed_payload_bits(input: &[u8], cursor: &mut usize, count: usize)
    -> Result<u64, FlacSubframeDecodeError> {
    let mut value = 0u64;
    for _ in 0..count {
        let byte = *input.get(*cursor / 8).ok_or(FlacSubframeDecodeError::TruncatedInput)?;
        let bit = 7 - (*cursor % 8);
        *cursor = cursor.checked_add(1).ok_or(FlacSubframeDecodeError::TruncatedInput)?;
        value = (value << 1) | u64::from((byte >> bit) & 1);
    }
    Ok(value)
}

fn sign_extend_fixed_sample(value: u64, width: u8) -> i64 {
    let sign = 1u64 << (width - 1);
    if value & sign == 0 { value as i64 } else { (value as i64) - (1i64 << width) }
}

#[cfg(test)]
mod fixed_predictor_tests {
    use super::*;
    fn pack(bits: &[bool]) -> Vec<u8> {
        let mut out = vec![0; bits.len().div_ceil(8)];
        for (i, bit) in bits.iter().copied().enumerate() {
            if bit { out[i / 8] |= 1 << (7 - i % 8); }
        }
        out
    }
    fn push(value: u64, width: usize, out: &mut Vec<bool>) {
        for shift in (0..width).rev() { out.push((value >> shift) & 1 != 0); }
    }
    fn header(order: u8, depth: u8) -> FlacSubframeHeader {
        let mut b = vec![false];
        push(u64::from(8 + order), 6, &mut b);
        b.push(false);
        parse_subframe_header(&pack(&b), 0, FlacChannelAssignment::Independent(1), 0, depth).unwrap()
    }
    fn residual(value: i8) -> Vec<bool> {
        let mut b = vec![true, true, true, true];
        push(8, 5, &mut b);
        push(value as u8 as u64, 8, &mut b);
        b
    }
    #[test]
    fn reconstructs_all_fixed_orders() {
        let expected: [&[i64]; 5] = [&[1], &[1,2], &[1,2,4], &[1,2,3,5], &[1,2,3,4,6]];
        for order in 0..=4 {
            let mut b = Vec::new();
            for v in [1u64,2,3,4].iter().take(order as usize) { push(*v,8,&mut b); }
            push(0,2,&mut b); push(0,4,&mut b); b.extend(residual(1));
            let result = decode_fixed_subframe(&pack(&b),0,header(order,8),u32::from(order)+1).unwrap();
            assert_eq!(result.samples(), expected[order as usize]);
        }
    }
    #[test]
    fn rejects_truncated_warmup_and_sample_overflow() {
        assert_eq!(decode_fixed_subframe(&[],0,header(1,8),2).err(),Some(FlacSubframeDecodeError::TruncatedInput));
        let mut b=Vec::new(); push(127,8,&mut b); push(0,2,&mut b); push(0,4,&mut b); b.extend(residual(1));
        assert_eq!(decode_fixed_subframe(&pack(&b),0,header(1,8),2).err(),Some(FlacSubframeDecodeError::SampleOverflow));
    }
}


/// Reconstructs a linear-predictive (LPC) subframe of order one through 32.
///
/// The bit offset points to the first warm-up sample, immediately after the
/// parsed subframe header. Coefficient precision, signed quantization shift,
/// coefficients, and residual partitions are read MSB-first. Returned samples
/// include restored wasted bits; consumed_bits excludes the subframe header.
///
/// # Errors
/// Returns an error for an unsupported subframe type, invalid block geometry,
/// reserved coefficient precision, truncated data, malformed residual data,
/// or arithmetic/sample-width overflow.
pub fn decode_lpc_subframe(
    input: &[u8],
    bit_offset: usize,
    header: FlacSubframeHeader,
    block_size: u32,
) -> Result<FlacSubframeSamples, FlacSubframeDecodeError> {
    use crate::{
        parse_residual_header, parse_residual_partition, FlacResidualHeaderError,
        FlacResidualPartitionError,
    };

    if block_size == 0 || block_size > 65_535 {
        return Err(FlacSubframeDecodeError::InvalidBlockSize);
    }
    let order = match header.subframe_type() {
        FlacSubframeType::LinearPredictive { order } if (1..=32).contains(&order) => order,
        _ => return Err(FlacSubframeDecodeError::UnsupportedSubframeType),
    };
    if u32::from(order) >= block_size {
        return Err(FlacSubframeDecodeError::InvalidBlockSize);
    }

    let width = header.effective_bits_per_sample() - header.wasted_bits();
    if !(1..=33).contains(&width) {
        return Err(FlacSubframeDecodeError::SampleOverflow);
    }

    let mut cursor = bit_offset;
    let mut samples = Vec::with_capacity(block_size as usize);

    // LPC warm-up samples use the subframe's effective width after wasted bits.
    for _ in 0..order {
        let raw = read_lpc_bits(input, &mut cursor, usize::from(width))?;
        samples.push(sign_extend_lpc(raw, width));
    }

    // The four-bit field stores precision minus one; 0b1111 is reserved.
    let precision_code = read_lpc_bits(input, &mut cursor, 4)? as u8;
    if precision_code == 0x0f {
        return Err(FlacSubframeDecodeError::InvalidResidualData);
    }
    let precision = precision_code + 1;

    // Quantization shift is a signed five-bit two's-complement value.
    let shift_raw = read_lpc_bits(input, &mut cursor, 5)? as u8;
    let quantization_shift = if shift_raw & 0x10 == 0 {
        i8::try_from(shift_raw).map_err(|_| FlacSubframeDecodeError::SampleOverflow)?
    } else {
        i8::try_from(i16::from(shift_raw) - 32)
            .map_err(|_| FlacSubframeDecodeError::SampleOverflow)?
    };

    let mut coefficients = Vec::with_capacity(usize::from(order));
    for _ in 0..order {
        let raw = read_lpc_bits(input, &mut cursor, usize::from(precision))?;
        coefficients.push(sign_extend_lpc(raw, precision));
    }

    let residual_header = parse_residual_header(input, cursor, block_size, order)
        .map_err(|error| match error {
            FlacResidualHeaderError::TruncatedInput => FlacSubframeDecodeError::TruncatedInput,
            _ => FlacSubframeDecodeError::InvalidResidualData,
        })?;
    cursor = cursor.checked_add(residual_header.consumed_bits())
        .ok_or(FlacSubframeDecodeError::SampleOverflow)?;

    for partition in 0..residual_header.partition_count() {
        let count = if partition == 0 {
            residual_header.first_partition_samples()
        } else {
            residual_header.samples_per_partition()
        };
        let decoded = parse_residual_partition(
            input, cursor, residual_header.coding_method(), count,
        ).map_err(|error| match error {
            FlacResidualPartitionError::TruncatedInput => FlacSubframeDecodeError::TruncatedInput,
            _ => FlacSubframeDecodeError::InvalidResidualData,
        })?;
        cursor = cursor.checked_add(decoded.consumed_bits())
            .ok_or(FlacSubframeDecodeError::SampleOverflow)?;

        for residual in decoded.values() {
            let sample_index = samples.len();
            let mut prediction = 0i128;
            for (coefficient_index, coefficient) in coefficients.iter().enumerate() {
                let previous = i128::from(samples[sample_index - coefficient_index - 1]);
                let term = i128::from(*coefficient).checked_mul(previous)
                    .ok_or(FlacSubframeDecodeError::SampleOverflow)?;
                prediction = prediction.checked_add(term)
                    .ok_or(FlacSubframeDecodeError::SampleOverflow)?;
            }

            // Positive shifts are arithmetic right shifts; negative shifts are
            // checked left shifts. The five-bit signed field bounds magnitude to 16.
            prediction = if quantization_shift >= 0 {
                prediction >> u32::try_from(quantization_shift)
                    .map_err(|_| FlacSubframeDecodeError::SampleOverflow)?
            } else {
                let left = u32::try_from(-i16::from(quantization_shift))
                    .map_err(|_| FlacSubframeDecodeError::SampleOverflow)?;
                prediction.checked_mul(1i128 << left)
                    .ok_or(FlacSubframeDecodeError::SampleOverflow)?
            };

            let value = prediction.checked_add(i128::from(*residual))
                .ok_or(FlacSubframeDecodeError::SampleOverflow)?;
            let minimum = -(1i128 << (width - 1));
            let maximum = (1i128 << (width - 1)) - 1;
            if value < minimum || value > maximum {
                return Err(FlacSubframeDecodeError::SampleOverflow);
            }
            samples.push(i64::try_from(value)
                .map_err(|_| FlacSubframeDecodeError::SampleOverflow)?);
        }
    }

    if samples.len() != block_size as usize {
        return Err(FlacSubframeDecodeError::InvalidResidualData);
    }

    let scale = 1i128 << header.wasted_bits();
    for sample in &mut samples {
        let restored = i128::from(*sample).checked_mul(scale)
            .ok_or(FlacSubframeDecodeError::SampleOverflow)?;
        *sample = i64::try_from(restored)
            .map_err(|_| FlacSubframeDecodeError::SampleOverflow)?;
    }

    Ok(FlacSubframeSamples { samples, consumed_bits: cursor - bit_offset })
}

fn read_lpc_bits(
    input: &[u8],
    cursor: &mut usize,
    count: usize,
) -> Result<u64, FlacSubframeDecodeError> {
    let mut value = 0u64;
    for _ in 0..count {
        let byte = *input.get(*cursor / 8)
            .ok_or(FlacSubframeDecodeError::TruncatedInput)?;
        let bit_index = 7 - (*cursor % 8);
        *cursor = cursor.checked_add(1)
            .ok_or(FlacSubframeDecodeError::SampleOverflow)?;
        value = (value << 1) | u64::from((byte >> bit_index) & 1);
    }
    Ok(value)
}

fn sign_extend_lpc(value: u64, width: u8) -> i64 {
    let sign = 1u64 << (width - 1);
    if value & sign == 0 {
        value as i64
    } else {
        (value as i64) - (1i64 << width)
    }
}

#[cfg(test)]
mod lpc_predictor_tests {
    use super::*;

    fn pack(bits: &[bool]) -> Vec<u8> {
        let mut output = vec![0; bits.len().div_ceil(8)];
        for (index, bit) in bits.iter().copied().enumerate() {
            if bit {
                output[index / 8] |= 1 << (7 - index % 8);
            }
        }
        output
    }

    fn push(value: u64, width: usize, bits: &mut Vec<bool>) {
        for shift in (0..width).rev() {
            bits.push((value >> shift) & 1 != 0);
        }
    }

    fn header(order: u8, depth: u8) -> FlacSubframeHeader {
        let mut bits = vec![false];
        push(u64::from(31 + order), 6, &mut bits);
        bits.push(false);
        parse_subframe_header(
            &pack(&bits), 0, FlacChannelAssignment::Independent(1), 0, depth,
        ).unwrap()
    }

    // One Rice4 partition, parameter zero, one residual encoded as signed zero.
    fn zero_residual_header_and_value(bits: &mut Vec<bool>) {
        push(0, 2, bits); // Rice4
        push(0, 4, bits); // partition order zero
        push(0, 4, bits); // Rice parameter zero
        bits.push(true);  // unary quotient zero
    }

    #[test]
    fn reconstructs_order_one_with_positive_and_negative_quantization_shift() {
        // Warm-up 10, precision=3, shift=0, coefficient=2, residual=0 => 20.
        let mut bits = Vec::new();
        push(10, 8, &mut bits);
        push(2, 4, &mut bits);
        push(0, 5, &mut bits);
        push(2, 3, &mut bits);
        zero_residual_header_and_value(&mut bits);
        assert_eq!(
            decode_lpc_subframe(&pack(&bits), 0, header(1, 8), 2).unwrap().samples(),
            &[10, 20],
        );

        // Shift -1: coefficient 2 * sample 3, then left shift once => 12.
        let mut bits = Vec::new();
        push(3, 8, &mut bits);
        push(2, 4, &mut bits);
        push(0b1_1111, 5, &mut bits);
        push(2, 3, &mut bits);
        zero_residual_header_and_value(&mut bits);
        assert_eq!(
            decode_lpc_subframe(&pack(&bits), 0, header(1, 8), 2).unwrap().samples(),
            &[3, 12],
        );
    }

    #[test]
    fn reconstructs_multiple_coefficients_and_non_aligned_offset() {
        // Order 2: [2, 3], coefficients [1, 1], prediction = 3 + 2 = 5.
        let mut bits = vec![true]; // ignored prefix bit; payload begins at offset 1
        push(2, 8, &mut bits);
        push(3, 8, &mut bits);
        push(1, 4, &mut bits); // precision 2
        push(0, 5, &mut bits); // shift 0
        push(1, 2, &mut bits);
        push(1, 2, &mut bits);
        zero_residual_header_and_value(&mut bits);
        assert_eq!(
            decode_lpc_subframe(&pack(&bits), 1, header(2, 8), 3).unwrap().samples(),
            &[2, 3, 5],
        );
    }

    #[test]
    fn rejects_reserved_precision_truncation_and_sample_overflow() {
        let mut reserved = Vec::new();
        push(1, 8, &mut reserved);
        push(15, 4, &mut reserved);
        assert_eq!(
            decode_lpc_subframe(&pack(&reserved), 0, header(1, 8), 2).err(),
            Some(FlacSubframeDecodeError::InvalidResidualData),
        );
        assert_eq!(
            decode_lpc_subframe(&[], 0, header(1, 8), 2).err(),
            Some(FlacSubframeDecodeError::TruncatedInput),
        );

        // 127 * 2 + residual 0 is outside signed 8-bit sample range.
        let mut overflow = Vec::new();
        push(127, 8, &mut overflow);
        push(2, 4, &mut overflow);
        push(0, 5, &mut overflow);
        push(2, 3, &mut overflow);
        zero_residual_header_and_value(&mut overflow);
        assert_eq!(
            decode_lpc_subframe(&pack(&overflow), 0, header(1, 8), 2).err(),
            Some(FlacSubframeDecodeError::SampleOverflow),
        );
    }

    #[test]
    fn rejects_invalid_type_and_block_geometry() {
        assert_eq!(
            decode_lpc_subframe(&[], 0, header(1, 8), 1).err(),
            Some(FlacSubframeDecodeError::InvalidBlockSize),
        );
        assert_eq!(
            decode_lpc_subframe(&[], 0, super::FlacSubframeHeader {
                kind: FlacSubframeType::Verbatim,
                wasted_bits: 0,
                effective_bits: 8,
                consumed_bits: 8,
            }, 2).err(),
            Some(FlacSubframeDecodeError::UnsupportedSubframeType),
        );
    }
}
