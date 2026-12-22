//! FLAC frame-header parsing and CRC-8 validation.

use super::metadata::FlacStreamInfo;

/// The numbering convention used by FLAC frame headers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacBlockingStrategy {
    /// Frame-number based blocking; the coded number identifies a frame.
    Fixed,
    /// Sample-number based blocking; the coded number identifies a sample.
    Variable,
}

/// The channel coding mode declared by a FLAC frame header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacChannelAssignment {
    /// Independent channel coding; the contained value is the channel count.
    Independent(u8),
    /// Stereo decorrelation with the left channel stored as the first subframe.
    LeftSide,
    /// Stereo decorrelation with the right channel stored as the first subframe.
    RightSide,
    /// Stereo decorrelation with the mid channel stored as the first subframe.
    MidSide,
}

/// Validated fields extracted from a FLAC frame header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlacFrameHeader {
    pub(crate) strategy: FlacBlockingStrategy,
    pub(crate) number: u64,
    pub(crate) block: u32,
    pub(crate) rate: u32,
    pub(crate) assignment: FlacChannelAssignment,
    pub(crate) channels: u8,
    pub(crate) bits: u8,
    pub(crate) size: usize,
}

impl FlacFrameHeader {
    /// Returns the frame blocking strategy.
    #[must_use]
    pub const fn blocking_strategy(self) -> FlacBlockingStrategy { self.strategy }
    /// Returns the coded frame number or sample number.
    #[must_use]
    pub const fn coded_number(self) -> u64 { self.number }
    /// Returns the block size in samples per channel.
    #[must_use]
    pub const fn block_size(self) -> u32 { self.block }
    /// Returns the sample rate in hertz.
    #[must_use]
    pub const fn sample_rate(self) -> u32 { self.rate }
    /// Returns the channel coding assignment, preserving stereo decorrelation mode.
    #[must_use]
    pub const fn channel_assignment(self) -> FlacChannelAssignment { self.assignment }
    /// Returns the number of channels represented by the channel assignment.
    #[must_use]
    pub const fn channels(self) -> u8 { self.channels }
    /// Returns the number of bits per sample.
    #[must_use]
    pub const fn bits_per_sample(self) -> u8 { self.bits }
    /// Returns the header length in bytes, including its CRC-8 byte.
    #[must_use]
    pub const fn header_size(self) -> usize { self.size }
}

/// Errors produced while parsing a FLAC frame header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacFrameHeaderError {
    /// The frame sync code is invalid.
    InvalidSync,
    /// A reserved header bit is set.
    ReservedField,
    /// The UTF-8-coded frame or sample number is invalid.
    InvalidNumber,
    /// The input ends before the complete header is available.
    TruncatedHeader,
    /// A block-size or sample-rate code is invalid.
    InvalidBlockOrRate,
    /// A channel-assignment or sample-size code is invalid.
    InvalidChannelOrSampleSize,
    /// The header CRC-8 does not match.
    CrcMismatch,
    /// Header values conflict with the supplied STREAMINFO.
    StreamInfoMismatch,
}

impl core::fmt::Display for FlacFrameHeaderError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::InvalidSync => "invalid FLAC sync",
            Self::ReservedField => "reserved FLAC header field",
            Self::InvalidNumber => "invalid UTF-8 coded number",
            Self::TruncatedHeader => "truncated FLAC frame header",
            Self::InvalidBlockOrRate => "invalid block or sample-rate code",
            Self::InvalidChannelOrSampleSize => "invalid channel or sample-size code",
            Self::CrcMismatch => "FLAC header CRC-8 mismatch",
            Self::StreamInfoMismatch => "frame header conflicts with STREAMINFO",
        })
    }
}

impl std::error::Error for FlacFrameHeaderError {}

/// Parses one FLAC frame header, validates its CRC-8, and checks STREAMINFO.
///
/// This function does not decode subframes or validate the frame CRC-16. The
/// minimum STREAMINFO block size is checked by sequence decoders because the
/// last frame is explicitly exempt from that minimum.
///
/// # Errors
/// Returns an error for malformed codes, truncated input, CRC mismatch, or
/// values that conflict with STREAMINFO.
pub fn parse_frame_header(
    bytes: &[u8],
    stream_info: FlacStreamInfo,
) -> Result<FlacFrameHeader, FlacFrameHeaderError> {
    if bytes.len() < 6 {
        return Err(FlacFrameHeaderError::TruncatedHeader);
    }
    if bytes[0] != 0xff || bytes[1] & 0xfc != 0xf8 {
        return Err(FlacFrameHeaderError::InvalidSync);
    }
    if bytes[1] & 0x02 != 0 || bytes[3] & 0x01 != 0 {
        return Err(FlacFrameHeaderError::ReservedField);
    }

    let strategy = if bytes[1] & 1 == 0 {
        FlacBlockingStrategy::Fixed
    } else {
        FlacBlockingStrategy::Variable
    };
    let block_code = bytes[2] >> 4;
    let rate_code = bytes[2] & 0x0f;
    let channel_code = bytes[3] >> 4;
    let sample_size_code = (bytes[3] >> 1) & 0x07;

    let (number, mut offset) = utf8_number(bytes, 4)?;
    let block_size = match block_code {
        1 => 192,
        2..=5 => 576u32 << (block_code - 2),
        6 => {
            let value = *bytes.get(offset).ok_or(FlacFrameHeaderError::TruncatedHeader)?;
            offset += 1;
            u32::from(value) + 1
        }
        7 => {
            let value = bytes.get(offset..offset + 2)
                .ok_or(FlacFrameHeaderError::TruncatedHeader)?;
            offset += 2;
            u32::from(u16::from_be_bytes([value[0], value[1]])) + 1
        }
        8..=15 => 256u32 << (block_code - 8),
        _ => return Err(FlacFrameHeaderError::InvalidBlockOrRate),
    };

    let sample_rate = match rate_code {
        0 => stream_info.sample_rate(),
        1 => 88_200,
        2 => 176_400,
        3 => 192_000,
        4 => 8_000,
        5 => 16_000,
        6 => 22_050,
        7 => 24_000,
        8 => 32_000,
        9 => 44_100,
        10 => 48_000,
        11 => 96_000,
        12 => {
            let value = *bytes.get(offset).ok_or(FlacFrameHeaderError::TruncatedHeader)?;
            offset += 1;
            u32::from(value) * 1_000
        }
        13 | 14 => {
            let value = bytes.get(offset..offset + 2)
                .ok_or(FlacFrameHeaderError::TruncatedHeader)?;
            offset += 2;
            let value = u32::from(u16::from_be_bytes([value[0], value[1]]));
            if rate_code == 14 { value * 10 } else { value }
        }
        _ => return Err(FlacFrameHeaderError::InvalidBlockOrRate),
    };

    let assignment = match channel_code {
        0..=7 => FlacChannelAssignment::Independent(channel_code + 1),
        8 => FlacChannelAssignment::LeftSide,
        9 => FlacChannelAssignment::RightSide,
        10 => FlacChannelAssignment::MidSide,
        _ => return Err(FlacFrameHeaderError::InvalidChannelOrSampleSize),
    };
    let channels = match assignment {
        FlacChannelAssignment::Independent(count) => count,
        FlacChannelAssignment::LeftSide
        | FlacChannelAssignment::RightSide
        | FlacChannelAssignment::MidSide => 2,
    };
    let bits = match sample_size_code {
        0 => stream_info.bits_per_sample(),
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        7 => 32,
        _ => return Err(FlacFrameHeaderError::InvalidChannelOrSampleSize),
    };

    if sample_rate == 0 {
        return Err(FlacFrameHeaderError::InvalidBlockOrRate);
    }
    // FLAC fixed-block frame numbers are limited to 31 bits; variable-block
    // sample numbers may use the full 36-bit UTF-8 integer representation.
    if strategy == FlacBlockingStrategy::Fixed && number > 0x7fff_ffff {
        return Err(FlacFrameHeaderError::InvalidNumber);
    }
    if channels != stream_info.channels()
        || bits != stream_info.bits_per_sample()
        || sample_rate != stream_info.sample_rate()
        || block_size > u32::from(stream_info.max_block_size())
    {
        return Err(FlacFrameHeaderError::StreamInfoMismatch);
    }

    let expected_crc = *bytes.get(offset).ok_or(FlacFrameHeaderError::TruncatedHeader)?;
    if crc8(&bytes[..offset]) != expected_crc {
        return Err(FlacFrameHeaderError::CrcMismatch);
    }

    Ok(FlacFrameHeader {
        strategy,
        number,
        block: block_size,
        rate: sample_rate,
        assignment,
        channels,
        bits,
        size: offset + 1,
    })
}

fn utf8_number(bytes: &[u8], offset: usize) -> Result<(u64, usize), FlacFrameHeaderError> {
    let first = *bytes.get(offset).ok_or(FlacFrameHeaderError::TruncatedHeader)?;
    if first < 0x80 {
        return Ok((u64::from(first), offset + 1));
    }

    let length = first.leading_ones() as usize;
    if !(2..=7).contains(&length) {
        return Err(FlacFrameHeaderError::InvalidNumber);
    }

    let mut value = u64::from(first & (0x7f >> length));
    let end = offset.checked_add(length).ok_or(FlacFrameHeaderError::InvalidNumber)?;
    for byte in bytes.get(offset + 1..end).ok_or(FlacFrameHeaderError::TruncatedHeader)? {
        if byte & 0xc0 != 0x80 {
            return Err(FlacFrameHeaderError::InvalidNumber);
        }
        value = (value << 6) | u64::from(byte & 0x3f);
    }

    let minimum = match length {
        2 => 0x80,
        3 => 0x800,
        4 => 0x1_0000,
        5 => 0x20_0000,
        6 => 0x400_0000,
        _ => 0x8000_0000,
    };
    if value < minimum || value > 0x0f_ffff_ffff {
        return Err(FlacFrameHeaderError::InvalidNumber);
    }
    Ok((value, end))
}

fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0;
    for byte in bytes {
        crc ^= *byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_metadata;

    fn stream_info() -> FlacStreamInfo {
        stream_info_with_rate(48_000)
    }

    fn stream_info_with_rate(sample_rate: u32) -> FlacStreamInfo {
        stream_info_with_rate_and_channels(sample_rate, 2)
    }

    fn stream_info_with_rate_and_channels(sample_rate: u32, channels: u8) -> FlacStreamInfo {
        let mut bytes = b"fLaC".to_vec();
        bytes.extend_from_slice(&[0x80, 0, 0, 34]);
        let mut data = [0u8; 34];
        data[..2].copy_from_slice(&16u16.to_be_bytes());
        data[2..4].copy_from_slice(&4096u16.to_be_bytes());
        let packed = (u64::from(sample_rate) << 44)
            | (u64::from(channels - 1) << 41)
            | (15u64 << 36);
        data[10..18].copy_from_slice(&packed.to_be_bytes());
        bytes.extend_from_slice(&data);
        parse_metadata(&bytes).unwrap().0.stream_info()
    }

    fn header() -> Vec<u8> {
        let mut bytes = vec![0xff, 0xf8, 0xc0, 0x18, 0];
        let checksum = crc8(&bytes);
        bytes.push(checksum);
        bytes
    }

    #[test]
    fn parses_header() {
        let header = parse_frame_header(&header(), stream_info()).unwrap();
        assert_eq!(header.block_size(), 4096);
        assert_eq!(header.sample_rate(), 48_000);
        assert_eq!(header.channels(), 2);
        assert_eq!(header.channel_assignment(), FlacChannelAssignment::Independent(2));
        assert_eq!(header.bits_per_sample(), 16);
        assert_eq!(header.header_size(), 6);
    }

    #[test]
    fn accepts_full_streaminfo_sample_rate_when_header_uses_streaminfo() {
        let info = stream_info_with_rate(1_048_575);
        let parsed = parse_frame_header(&header(), info).unwrap();
        assert_eq!(parsed.sample_rate(), 1_048_575);
    }

    #[test]
    fn accepts_all_eight_independent_channel_assignments() {
        for channels in 1u8..=8 {
            let mut bytes = header();
            bytes[3] = ((channels - 1) << 4) | (bytes[3] & 0x0f);
            let checksum = crc8(&bytes[..5]);
            bytes[5] = checksum;

            let parsed = parse_frame_header(
                &bytes,
                stream_info_with_rate_and_channels(48_000, channels),
            ).unwrap();
            assert_eq!(parsed.channels(), channels);
            assert_eq!(parsed.channel_assignment(), FlacChannelAssignment::Independent(channels));
        }
    }

    #[test]
    fn rejects_reserved_channel_assignments_and_streaminfo_mismatches() {
        for code in 11u8..=15 {
            let mut bytes = header();
            bytes[3] = (code << 4) | (bytes[3] & 0x0f);
            bytes[5] = crc8(&bytes[..5]);
            assert_eq!(
                parse_frame_header(&bytes, stream_info()).err(),
                Some(FlacFrameHeaderError::InvalidChannelOrSampleSize),
                "reserved channel assignment {code} must be rejected"
            );
        }

        let mut mono = header();
        mono[3] = bytes_channel_code(0, mono[3]);
        mono[5] = crc8(&mono[..5]);
        assert_eq!(
            parse_frame_header(&mono, stream_info()).err(),
            Some(FlacFrameHeaderError::StreamInfoMismatch)
        );
    }

    fn bytes_channel_code(code: u8, current: u8) -> u8 {
        (code << 4) | (current & 0x0f)
    }

    #[test]
    fn stereo_decorrelation_assignments_are_rejected_for_non_stereo_streams() {
        for channels in [1u8, 3, 4, 5, 6, 7, 8] {
            for code in 8u8..=10 {
                let mut bytes = header();
                bytes[3] = bytes_channel_code(code, bytes[3]);
                bytes[5] = crc8(&bytes[..5]);
                assert_eq!(
                    parse_frame_header(
                        &bytes,
                        stream_info_with_rate_and_channels(48_000, channels),
                    ).err(),
                    Some(FlacFrameHeaderError::StreamInfoMismatch),
                    "stereo assignment {code} must not describe a {channels}-channel stream"
                );
            }
        }
    }

    #[test]
    fn preserves_stereo_decorrelation_assignments() {
        for (code, expected) in [
            (8, FlacChannelAssignment::LeftSide),
            (9, FlacChannelAssignment::RightSide),
            (10, FlacChannelAssignment::MidSide),
        ] {
            let mut bytes = header();
            bytes[3] = (code << 4) | (bytes[3] & 0x0f);
            let checksum = crc8(&bytes[..5]);
            bytes[5] = checksum;
            let parsed = parse_frame_header(&bytes, stream_info()).unwrap();
            assert_eq!(parsed.channel_assignment(), expected);
            assert_eq!(parsed.channels(), 2);
        }
    }

    #[test]
    fn rejects_crc_and_reserved_bits() {
        let mut bytes = header();
        bytes[5] ^= 1;
        assert_eq!(parse_frame_header(&bytes, stream_info()).err(),
            Some(FlacFrameHeaderError::CrcMismatch));

        let mut bytes = header();
        bytes[3] |= 1;
        assert_eq!(parse_frame_header(&bytes, stream_info()).err(),
            Some(FlacFrameHeaderError::ReservedField));
    }

    #[test]
    fn every_frame_header_truncation_boundary_is_rejected_without_panicking() {
        let valid = header();
        for end in 0..valid.len() {
            let result = std::panic::catch_unwind(|| parse_frame_header(&valid[..end], stream_info()));
            assert!(result.is_ok(), "parser panicked at truncated length {end}");
            assert_eq!(result.unwrap(), Err(FlacFrameHeaderError::TruncatedHeader));
        }
    }

    #[test]
    fn every_single_bit_frame_header_mutation_is_panic_free() {
        let valid = header();
        for byte_index in 0..valid.len() {
            for bit in 0..8 {
                let mut mutated = valid.clone();
                mutated[byte_index] ^= 1 << bit;
                let result = std::panic::catch_unwind(|| parse_frame_header(&mutated, stream_info()));
                assert!(
                    result.is_ok(),
                    "parser panicked for byte {byte_index}, bit {bit}"
                );
            }
        }
    }

    #[test]
    fn frame_header_extended_field_truncations_are_panic_free() {
        // Block-size code 7 encodes 4096 samples; sample-rate code 13
        // encodes 48,000 Hz. Both require two extra bytes.
        let mut extended = vec![0xff, 0xf8, 0x7d, 0x10, 0x00, 0x0f, 0xff, 0xbb, 0x80, 0x00];
        let checksum = crc8(&extended[..9]);
        extended[9] = checksum;
        assert!(parse_frame_header(&extended, stream_info()).is_ok());
        for end in 0..extended.len() {
            let result = std::panic::catch_unwind(|| parse_frame_header(&extended[..end], stream_info()));
            assert!(result.is_ok(), "parser panicked at extended header length {end}");
            assert_eq!(result.unwrap(), Err(FlacFrameHeaderError::TruncatedHeader));
        }
    }


    fn encode_frame_number(value: u64) -> Vec<u8> {
        let length = if value < 0x80 { 1 }
            else if value < 0x800 { 2 }
            else if value < 0x1_0000 { 3 }
            else if value < 0x20_0000 { 4 }
            else if value < 0x400_0000 { 5 }
            else if value < 0x8000_0000 { 6 }
            else { 7 };
        if length == 1 {
            return vec![value as u8];
        }
        let first_payload_bits = 7 - length;
        let prefix = if length == 7 { 0xfe } else { 0xffu8 << (8 - length) };
        let mut encoded = vec![
            prefix | ((value >> (6 * (length - 1))) as u8
                & ((1u8 << first_payload_bits) - 1))
        ];
        for index in (0..length - 1).rev() {
            encoded.push(0x80 | ((value >> (index * 6)) as u8 & 0x3f));
        }
        encoded
    }

    fn header_with_number(number: u64, variable: bool) -> Vec<u8> {
        let mut bytes = vec![0xff, if variable { 0xf9 } else { 0xf8 }, 0x1a, 0x18];
        bytes.extend_from_slice(&encode_frame_number(number));
        let checksum = crc8(&bytes);
        bytes.push(checksum);
        bytes
    }

    #[test]
    fn accepts_maximum_fixed_and_variable_utf8_frame_numbers() {
        let fixed = header_with_number(0x7fff_ffff, false);
        let parsed = parse_frame_header(&fixed, stream_info()).unwrap();
        assert_eq!(parsed.coded_number(), 0x7fff_ffff);
        assert_eq!(parsed.blocking_strategy(), FlacBlockingStrategy::Fixed);

        let variable = header_with_number(0x0f_ffff_ffff, true);
        let parsed = parse_frame_header(&variable, stream_info()).unwrap();
        assert_eq!(parsed.coded_number(), 0x0f_ffff_ffff);
        assert_eq!(parsed.blocking_strategy(), FlacBlockingStrategy::Variable);
    }

    #[test]
    fn rejects_fixed_frame_numbers_above_the_31_bit_limit() {
        let bytes = header_with_number(0x8000_0000, false);
        assert_eq!(
            parse_frame_header(&bytes, stream_info()).err(),
            Some(FlacFrameHeaderError::InvalidNumber)
        );
    }

    #[test]
    fn rejects_overlong_and_malformed_utf8_frame_numbers() {
        for number in [vec![0xc0, 0x80], vec![0xe0, 0x80, 0x80], vec![0xc2, 0x41]] {
            let mut bytes = vec![0xff, 0xf9, 0x1a, 0x18];
            bytes.extend_from_slice(&number);
            let checksum = crc8(&bytes);
            bytes.push(checksum);
            assert_eq!(
                parse_frame_header(&bytes, stream_info()).err(),
                Some(FlacFrameHeaderError::InvalidNumber)
            );
        }

        let truncated = [0xff, 0xf9, 0x1a, 0x18, 0xfe, 0x80];
        assert_eq!(
            parse_frame_header(&truncated, stream_info()).err(),
            Some(FlacFrameHeaderError::TruncatedHeader)
        );
    }

}
