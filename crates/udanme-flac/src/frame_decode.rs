//! Complete single-frame FLAC decoding orchestration.

use crate::{
    decode_constant_or_verbatim_subframe, decode_fixed_subframe, decode_lpc_subframe,
    effective_channel_bits, parse_frame_header, parse_subframe_header, reconstruct_stereo,
    verify_frame_crc16, FlacChannelAssignment, FlacFrameCrcError, FlacFrameHeader,
    FlacFrameHeaderError, FlacStreamInfo, FlacSubframeDecodeError,
    FlacSubframeHeaderError, FlacStereoDecodeError,
};

/// A fully reconstructed FLAC audio frame.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacDecodedFrame {
    header: FlacFrameHeader,
    channels: Vec<Vec<i64>>,
}

impl FlacDecodedFrame {
    /// Returns the validated frame header.
    #[must_use]
    pub const fn header(&self) -> FlacFrameHeader {
        self.header
    }

    /// Returns all decoded PCM channels in output channel order.
    #[must_use]
    pub fn channels(&self) -> &[Vec<i64>] {
        &self.channels
    }

    /// Returns one decoded PCM channel, or `None` when the index is invalid.
    #[must_use]
    pub fn channel(&self, index: usize) -> Option<&[i64]> {
        self.channels.get(index).map(Vec::as_slice)
    }

    /// Returns the number of decoded samples per channel.
    #[must_use]
    pub fn block_size(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    /// Returns the number of output PCM channels.
    #[must_use]
    pub fn channel_count(&self) -> usize {
        self.channels.len()
    }
}

/// Errors produced while decoding one complete FLAC frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacFrameDecodeError {
    /// The frame header is invalid or conflicts with STREAMINFO.
    Header(FlacFrameHeaderError),
    /// A subframe header is malformed or truncated.
    SubframeHeader(FlacSubframeHeaderError),
    /// A subframe payload cannot be decoded or reconstructed.
    Subframe(FlacSubframeDecodeError),
    /// Stereo decorrelation reconstruction failed.
    Stereo(FlacStereoDecodeError),
    /// The frame CRC-16 footer is invalid.
    Crc(FlacFrameCrcError),
    /// The supplied frame length conflicts with STREAMINFO or frame structure.
    InvalidFrameLength,
    /// More than seven alignment bits remain before the CRC footer.
    InvalidPaddingLength,
    /// One or more subframe alignment bits are non-zero.
    NonZeroPadding,
    /// A bit-offset calculation overflowed.
    BitOffsetOverflow,
}

impl core::fmt::Display for FlacFrameDecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Header(error) => write!(f, "FLAC frame header: {error}"),
            Self::SubframeHeader(error) => write!(f, "FLAC subframe header: {error}"),
            Self::Subframe(error) => write!(f, "FLAC subframe: {error}"),
            Self::Stereo(error) => write!(f, "FLAC stereo reconstruction: {error}"),
            Self::Crc(error) => write!(f, "FLAC frame checksum: {error}"),
            Self::InvalidFrameLength => f.write_str("invalid FLAC frame length"),
            Self::InvalidPaddingLength => f.write_str("invalid FLAC frame padding length"),
            Self::NonZeroPadding => f.write_str("non-zero FLAC frame padding"),
            Self::BitOffsetOverflow => f.write_str("FLAC frame bit offset overflow"),
        }
    }
}

impl std::error::Error for FlacFrameDecodeError {}

/// Decodes one caller-delimited, complete FLAC frame.
///
/// The input must contain exactly one frame, from its sync code through its
/// two-byte CRC-16 footer. Frame boundaries in a byte stream are intentionally
/// outside this function. The frame header CRC-8, subframe syntax and payloads,
/// channel decorrelation, zero alignment padding, and frame CRC-16 are checked.
///
/// # Errors
/// Returns an error for malformed headers or subframes, invalid frame length,
/// non-zero or excessive padding, reconstruction overflow, or CRC mismatch.
pub fn decode_frame(
    frame: &[u8],
    stream_info: FlacStreamInfo,
) -> Result<FlacDecodedFrame, FlacFrameDecodeError> {
    let header = parse_frame_header(frame, stream_info)
        .map_err(FlacFrameDecodeError::Header)?;

    let footer_offset = frame.len().checked_sub(2)
        .ok_or(FlacFrameDecodeError::InvalidFrameLength)?;
    if footer_offset < header.header_size() {
        return Err(FlacFrameDecodeError::InvalidFrameLength);
    }
    if (stream_info.min_frame_size() != 0
        && frame.len() < stream_info.min_frame_size() as usize)
        || (stream_info.max_frame_size() != 0
            && frame.len() > stream_info.max_frame_size() as usize)
    {
        return Err(FlacFrameDecodeError::InvalidFrameLength);
    }

    // Exclude the CRC footer from all subframe bit readers so malformed
    // payloads cannot consume checksum bytes as if they were sample data.
    let payload = &frame[..footer_offset];
    let mut bit_cursor = header.header_size().checked_mul(8)
        .ok_or(FlacFrameDecodeError::BitOffsetOverflow)?;
    let mut decoded_subframes = Vec::with_capacity(usize::from(header.channels()));

    for channel_index in 0..header.channels() {
        let subframe_header = parse_subframe_header(
            payload,
            bit_cursor,
            header.channel_assignment(),
            channel_index,
            header.bits_per_sample(),
        )
        .map_err(FlacFrameDecodeError::SubframeHeader)?;

        bit_cursor = bit_cursor.checked_add(subframe_header.consumed_bits())
            .ok_or(FlacFrameDecodeError::BitOffsetOverflow)?;

        let decoded = match subframe_header.subframe_type() {
            crate::FlacSubframeType::Constant | crate::FlacSubframeType::Verbatim => {
                decode_constant_or_verbatim_subframe(
                    payload, bit_cursor, subframe_header, header.block_size(),
                )
            }
            crate::FlacSubframeType::Fixed { .. } => {
                decode_fixed_subframe(payload, bit_cursor, subframe_header, header.block_size())
            }
            crate::FlacSubframeType::LinearPredictive { .. } => {
                decode_lpc_subframe(payload, bit_cursor, subframe_header, header.block_size())
            }
        }
        .map_err(FlacFrameDecodeError::Subframe)?;

        bit_cursor = bit_cursor.checked_add(decoded.consumed_bits())
            .ok_or(FlacFrameDecodeError::BitOffsetOverflow)?;

        let expected_width = effective_channel_bits(
            header.channel_assignment(),
            channel_index,
            header.bits_per_sample(),
        )
        .map_err(FlacFrameDecodeError::SubframeHeader)?;
        if decoded.samples().len() != header.block_size() as usize
            || expected_width == 0
        {
            return Err(FlacFrameDecodeError::InvalidFrameLength);
        }
        decoded_subframes.push(decoded);
    }

    let footer_bit_offset = footer_offset.checked_mul(8)
        .ok_or(FlacFrameDecodeError::BitOffsetOverflow)?;
    let padding_bits = footer_bit_offset.checked_sub(bit_cursor)
        .ok_or(FlacFrameDecodeError::InvalidPaddingLength)?;
    if padding_bits > 7 {
        return Err(FlacFrameDecodeError::InvalidPaddingLength);
    }
    for bit_offset in bit_cursor..footer_bit_offset {
        let byte = payload[bit_offset / 8];
        let shift = 7 - (bit_offset % 8);
        if (byte >> shift) & 1 != 0 {
            return Err(FlacFrameDecodeError::NonZeroPadding);
        }
    }

    verify_frame_crc16(frame).map_err(FlacFrameDecodeError::Crc)?;

    let channels = match header.channel_assignment() {
        FlacChannelAssignment::Independent(_) => decoded_subframes
            .iter()
            .map(|subframe| subframe.samples().to_vec())
            .collect(),
        assignment @ (FlacChannelAssignment::LeftSide
        | FlacChannelAssignment::RightSide
        | FlacChannelAssignment::MidSide) => {
            if decoded_subframes.len() != 2 {
                return Err(FlacFrameDecodeError::InvalidFrameLength);
            }
            let stereo = reconstruct_stereo(
                assignment,
                header.bits_per_sample(),
                &decoded_subframes[0],
                &decoded_subframes[1],
            )
            .map_err(FlacFrameDecodeError::Stereo)?;
            vec![stereo.left().to_vec(), stereo.right().to_vec()]
        }
    };

    Ok(FlacDecodedFrame { header, channels })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_metadata;

    fn stream_info(channels: u8) -> FlacStreamInfo {
        let mut bytes = b"fLaC".to_vec();
        bytes.extend_from_slice(&[0x80, 0, 0, 34]);
        let mut data = [0u8; 34];
        data[..2].copy_from_slice(&16u16.to_be_bytes());
        data[2..4].copy_from_slice(&4096u16.to_be_bytes());
        let packed = (48_000u64 << 44)
            | (u64::from(channels - 1) << 41)
            | (15u64 << 36);
        data[10..18].copy_from_slice(&packed.to_be_bytes());
        bytes.extend_from_slice(&data);
        parse_metadata(&bytes).unwrap().0.stream_info()
    }

    fn push(value: u64, width: usize, bits: &mut Vec<bool>) {
        for shift in (0..width).rev() {
            bits.push((value >> shift) & 1 != 0);
        }
    }

    fn pack(bits: &[bool]) -> Vec<u8> {
        let mut bytes = vec![0; bits.len().div_ceil(8)];
        for (index, bit) in bits.iter().copied().enumerate() {
            if bit {
                bytes[index / 8] |= 1 << (7 - index % 8);
            }
        }
        bytes
    }

    fn crc8(bytes: &[u8]) -> u8 {
        let mut crc = 0u8;
        for byte in bytes {
            crc ^= *byte;
            for _ in 0..8 {
                crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
            }
        }
        crc
    }

    fn crc16(bytes: &[u8]) -> u16 {
        let mut crc = 0u16;
        for byte in bytes {
            crc ^= u16::from(*byte) << 8;
            for _ in 0..8 {
                crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 };
            }
        }
        crc
    }

    fn frame(channel_code: u8, channels: u8, subframe_bits: &[bool]) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xf8, 0x60, (channel_code << 4) | 0x08, 0, 15];
        let checksum = crc8(&bytes);
        bytes.push(checksum);
        bytes.extend_from_slice(&pack(subframe_bits));
        let checksum = crc16(&bytes);
        bytes.extend_from_slice(&checksum.to_be_bytes());
        assert_eq!(channels, stream_info(channels).channels());
        bytes
    }

    fn constant(value: u64, width: usize, bits: &mut Vec<bool>) {
        bits.push(false);
        push(0, 6, bits);
        bits.push(false);
        push(value, width, bits);
    }

    fn zero_escape_residual(bits: &mut Vec<bool>) {
        push(0, 2, bits);  // Rice4
        push(0, 4, bits);  // one partition
        push(15, 4, bits); // escape parameter
        push(0, 5, bits);  // zero-width residuals
    }

    #[test]
    fn decodes_independent_constant_and_verbatim_channels() {
        let mut bits = Vec::new();
        constant(7, 16, &mut bits);
        bits.push(false);
        push(1, 6, &mut bits);
        bits.push(false);
        for sample in 0..16 {
            push(sample, 16, &mut bits);
        }
        let decoded = decode_frame(&frame(1, 2, &bits), stream_info(2)).unwrap();
        assert_eq!(decoded.channel_count(), 2);
        assert_eq!(decoded.block_size(), 16);
        assert_eq!(decoded.channel(0).unwrap(), &[7; 16]);
        assert_eq!(decoded.channel(1).unwrap(), &(0..16).collect::<Vec<i64>>());
    }

    #[test]
    fn decodes_fixed_and_lpc_predictors() {
        let mut fixed = Vec::new();
        fixed.push(false);
        push(8, 6, &mut fixed); // Fixed order zero
        fixed.push(false);
        zero_escape_residual(&mut fixed);
        let decoded = decode_frame(&frame(0, 1, &fixed), stream_info(1)).unwrap();
        assert_eq!(decoded.channel(0).unwrap(), &[0; 16]);

        let mut lpc = Vec::new();
        lpc.push(false);
        push(32, 6, &mut lpc); // LPC order one
        lpc.push(false);
        push(1, 16, &mut lpc); // warm-up sample
        push(0, 4, &mut lpc); // coefficient precision = 1 bit
        push(0, 5, &mut lpc); // quantization shift
        push(0, 1, &mut lpc); // coefficient zero
        zero_escape_residual(&mut lpc);
        let decoded = decode_frame(&frame(0, 1, &lpc), stream_info(1)).unwrap();
        assert_eq!(decoded.channel(0).unwrap(), &[1; 16]);
    }

    #[test]
    fn reconstructs_left_side_stereo_assignment() {
        let mut bits = Vec::new();
        constant(10, 16, &mut bits);
        constant(3, 17, &mut bits);
        let decoded = decode_frame(&frame(8, 2, &bits), stream_info(2)).unwrap();
        assert_eq!(decoded.channel(0).unwrap(), &[10; 16]);
        assert_eq!(decoded.channel(1).unwrap(), &[7; 16]);
    }

    #[test]
    fn rejects_nonzero_padding_and_crc_mismatch() {
        let mut bits = Vec::new();
        bits.push(false);
        push(8, 6, &mut bits);
        bits.push(false);
        zero_escape_residual(&mut bits);
        assert_eq!(bits.len(), 23);
        let mut encoded = frame(0, 1, &bits);
        let footer = encoded.len() - 2;
        encoded[footer - 1] |= 1;
        let checksum = crc16(&encoded[..footer]);
        encoded[footer..].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(
            decode_frame(&encoded, stream_info(1)).err(),
            Some(FlacFrameDecodeError::NonZeroPadding)
        );

        let mut corrupted = frame(0, 1, &bits);
        corrupted[7] ^= 0x01;
        assert!(matches!(
            decode_frame(&corrupted, stream_info(1)),
            Err(FlacFrameDecodeError::Crc(FlacFrameCrcError::Mismatch { .. }))
                | Err(FlacFrameDecodeError::SubframeHeader(_))
                | Err(FlacFrameDecodeError::Subframe(_))
        ));
    }
}
