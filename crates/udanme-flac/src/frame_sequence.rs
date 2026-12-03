//! Sequential decoding and frame-boundary validation for FLAC frame streams.

use crate::{
    decode_frame, scan_frame_header_candidates, FlacBlockingStrategy,
    FlacDecodedFrame, FlacFrameDecodeError, FlacStreamInfo,
};

/// Errors produced while decoding a complete sequence of FLAC frames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacFrameSequenceError {
    /// The input does not contain any frame data.
    EmptyInput,
    /// No valid complete frame begins at byte offset zero.
    FirstFrameNotAtStart,
    /// A candidate frame could not be decoded completely.
    Frame(FlacFrameDecodeError),
    /// Adjacent frames use different blocking strategies.
    BlockingStrategyChanged,
    /// Frame numbers or sample numbers are not contiguous.
    DiscontinuousNumbering,
    /// A non-final frame is smaller than STREAMINFO minimum block size.
    NonFinalBlockTooSmall,
    /// Fixed-block sizes change before the final frame or the final frame is larger.
    FixedBlockSizeChanged,
    /// The decoded sample count differs from non-zero STREAMINFO total_samples.
    TotalSamplesMismatch,
    /// The configured pending-input buffer limit is zero.
    InvalidBufferLimit,
    /// The pending-input buffer is full before a frame boundary is confirmed.
    BufferLimitExceeded,
    /// Input or finish was called after the decoder was finished.
    AlreadyFinished,
}

impl core::fmt::Display for FlacFrameSequenceError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::EmptyInput => f.write_str("empty FLAC frame sequence"),
            Self::FirstFrameNotAtStart => f.write_str("no valid FLAC frame starts at offset zero"),
            Self::Frame(error) => write!(f, "FLAC frame sequence: {error}"),
            Self::BlockingStrategyChanged => f.write_str("FLAC blocking strategy changed within stream"),
            Self::DiscontinuousNumbering => f.write_str("FLAC frame or sample numbering is discontinuous"),
            Self::NonFinalBlockTooSmall => f.write_str("non-final FLAC frame is smaller than STREAMINFO minimum block size"),
            Self::FixedBlockSizeChanged => f.write_str("fixed-block FLAC frame sizes are inconsistent"),
            Self::TotalSamplesMismatch => f.write_str("decoded sample count differs from STREAMINFO"),
            Self::InvalidBufferLimit => f.write_str("FLAC stream buffer limit must be non-zero"),
            Self::BufferLimitExceeded => f.write_str("FLAC stream pending-input buffer limit exceeded"),
            Self::AlreadyFinished => f.write_str("FLAC stream decoder is already finished"),
        }
    }
}

impl std::error::Error for FlacFrameSequenceError {}

/// Decodes a complete contiguous sequence of FLAC frames.
///
/// The input must begin at the first frame and end immediately after the last
/// frame. Header candidates are considered in byte order, but a candidate is
/// accepted as a boundary only when the preceding byte span decodes as a
/// complete frame, including subframes, alignment padding, and CRC-16. This
/// rejects ordinary sync-like patterns embedded in coded audio payloads.
///
/// Every non-final frame must meet STREAMINFO's minimum block size; the final
/// frame is exempt and may be smaller. Every frame must use the same blocking
/// strategy. Fixed-block streams must keep all non-final block sizes equal,
/// increment frame numbers by one, and must not have a final block larger than
/// the preceding block. Variable-block streams must increment coded sample
/// numbers by the preceding frame's block size. When STREAMINFO declares a
/// non-zero total sample count, the decoded sequence must account for it exactly.
///
/// This function decodes the entire supplied frame region; it does not parse
/// metadata, tolerate leading/trailing tags, or provide incremental streaming.
///
/// # Errors
/// Returns an error for empty or malformed input, invalid frame boundaries,
/// discontinuous numbering, strategy or fixed-block-size changes, or a total
/// sample count that conflicts with STREAMINFO.
pub fn decode_frame_sequence(
    input: &[u8],
    stream_info: FlacStreamInfo,
) -> Result<Vec<FlacDecodedFrame>, FlacFrameSequenceError> {
    decode_frame_sequence_with_offsets(input, stream_info).map(|frames| {
        frames.into_iter().map(|(_, frame)| frame).collect()
    })
}

/// Decodes a complete frame sequence and retains each frame's byte offset.
pub(crate) fn decode_frame_sequence_with_offsets(
    input: &[u8],
    stream_info: FlacStreamInfo,
) -> Result<Vec<(usize, FlacDecodedFrame)>, FlacFrameSequenceError> {
    if input.is_empty() {
        return Err(FlacFrameSequenceError::EmptyInput);
    }

    let candidates = scan_frame_header_candidates(input, stream_info);
    if candidates.first().is_none_or(|candidate| candidate.offset() != 0) {
        return Err(FlacFrameSequenceError::FirstFrameNotAtStart);
    }
    let mut frames = Vec::new();
    let mut frame_start = 0usize;
    let mut decoded_samples = 0u64;
    let mut previous: Option<crate::FlacFrameHeader> = None;

    for candidate in &candidates {
        if candidate.offset() <= frame_start {
            continue;
        }
        let span = &input[frame_start..candidate.offset()];
        let Ok(frame) = decode_frame(span, stream_info) else {
            continue;
        };

        if frame.block_size() < usize::from(stream_info.min_block_size()) {
            return Err(FlacFrameSequenceError::NonFinalBlockTooSmall);
        }
        if let Some(previous) = previous {
            let previous_block_size = usize::try_from(previous.block_size())
                .map_err(|_| FlacFrameSequenceError::FixedBlockSizeChanged)?;
            if frame.header().blocking_strategy() == FlacBlockingStrategy::Fixed
                && previous_block_size != frame.block_size()
            {
                return Err(FlacFrameSequenceError::FixedBlockSizeChanged);
            }
        }
        validate_frame_successor(previous, frame.header().blocking_strategy(), frame.header().coded_number())?;
        decoded_samples = decoded_samples.checked_add(u64::try_from(frame.block_size())
            .map_err(|_| FlacFrameSequenceError::TotalSamplesMismatch)?)
            .ok_or(FlacFrameSequenceError::TotalSamplesMismatch)?;
        previous = Some(frame.header());
        frames.push((frame_start, frame));
        frame_start = candidate.offset();
    }

    let final_frame = decode_frame(&input[frame_start..], stream_info)
        .map_err(FlacFrameSequenceError::Frame)?;
    if let Some(previous) = previous {
        let previous_block_size = usize::try_from(previous.block_size())
            .map_err(|_| FlacFrameSequenceError::FixedBlockSizeChanged)?;
        if final_frame.header().blocking_strategy() == FlacBlockingStrategy::Fixed
            && final_frame.block_size() > previous_block_size
        {
            return Err(FlacFrameSequenceError::FixedBlockSizeChanged);
        }
    }
    validate_frame_successor(previous, final_frame.header().blocking_strategy(),
        final_frame.header().coded_number())?;
    decoded_samples = decoded_samples.checked_add(u64::try_from(final_frame.block_size())
        .map_err(|_| FlacFrameSequenceError::TotalSamplesMismatch)?)
        .ok_or(FlacFrameSequenceError::TotalSamplesMismatch)?;
    frames.push((frame_start, final_frame));

    if stream_info.total_samples() != 0 && decoded_samples != stream_info.total_samples() {
        return Err(FlacFrameSequenceError::TotalSamplesMismatch);
    }

    Ok(frames)
}

pub(super) fn validate_frame_successor(
    previous: Option<crate::FlacFrameHeader>,
    strategy: FlacBlockingStrategy,
    number: u64,
) -> Result<(), FlacFrameSequenceError> {
    let Some(previous) = previous else {
        return Ok(());
    };
    if previous.blocking_strategy() != strategy {
        return Err(FlacFrameSequenceError::BlockingStrategyChanged);
    }
    match strategy {
        FlacBlockingStrategy::Fixed => {
            if previous.coded_number().checked_add(1) != Some(number) {
                return Err(FlacFrameSequenceError::DiscontinuousNumbering);
            }
        }
        FlacBlockingStrategy::Variable => {
            if previous.coded_number().checked_add(u64::from(previous.block_size())) != Some(number) {
                return Err(FlacFrameSequenceError::DiscontinuousNumbering);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_metadata;

    fn stream_info(total_samples: u64) -> FlacStreamInfo {
        stream_info_with_minimum(total_samples, 16)
    }

    fn stream_info_with_minimum(total_samples: u64, minimum: u16) -> FlacStreamInfo {
        let mut bytes = b"fLaC".to_vec();
        bytes.extend_from_slice(&[0x80, 0, 0, 34]);
        let mut data = [0u8; 34];
        data[..2].copy_from_slice(&minimum.to_be_bytes());
        data[2..4].copy_from_slice(&4096u16.to_be_bytes());
        let packed = (48_000u64 << 44) | (15u64 << 36) | total_samples;
        data[10..18].copy_from_slice(&packed.to_be_bytes());
        bytes.extend_from_slice(&data);
        parse_metadata(&bytes).unwrap().0.stream_info()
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

    fn block_32_frame(number: u8) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xf8, 0x60, 0x00, number, 31];
        bytes.push(crc8(&bytes));
        bytes.push(0x00);
        bytes.extend_from_slice(&0i16.to_be_bytes());
        let checksum = crc16(&bytes);
        bytes.extend_from_slice(&checksum.to_be_bytes());
        bytes
    }

    fn short_final_frame(number: u8) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xf8, 0x60, 0x00, number, 0];
        bytes.push(crc8(&bytes));
        bytes.push(0x00);
        bytes.extend_from_slice(&0i16.to_be_bytes());
        let checksum = crc16(&bytes);
        bytes.extend_from_slice(&checksum.to_be_bytes());
        bytes
    }

    fn frame(number: u8, variable: bool, verbatim_sync_payload: bool) -> Vec<u8> {
        let mut bytes = vec![0xff, if variable { 0xf9 } else { 0xf8 }, 0x60, 0x00, number, 15];
        bytes.push(crc8(&bytes));

        if verbatim_sync_payload {
            bytes.push(0x02); // Verbatim subframe header.
            let mut payload = vec![0u8; 32];
            let mut fake = vec![0xff, 0xf8, 0x60, 0x00, 0x00, 15];
            fake.push(crc8(&fake));
            payload[..fake.len()].copy_from_slice(&fake);
            bytes.extend_from_slice(&payload);
        } else {
            bytes.push(0x00); // Constant subframe header.
            bytes.extend_from_slice(&0i16.to_be_bytes());
        }

        let checksum = crc16(&bytes);
        bytes.extend_from_slice(&checksum.to_be_bytes());
        bytes
    }

    #[test]
    fn decodes_two_fixed_block_frames_and_checks_total_samples() {
        let mut input = frame(0, false, false);
        input.extend_from_slice(&frame(1, false, false));
        let decoded = decode_frame_sequence(&input, stream_info(32)).unwrap();
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded[0].header().coded_number(), 0);
        assert_eq!(decoded[1].header().coded_number(), 1);
    }

    #[test]
    fn ignores_valid_header_candidate_inside_verbatim_payload() {
        let mut input = frame(0, false, true);
        input.extend_from_slice(&frame(1, false, false));
        let decoded = decode_frame_sequence(&input, stream_info(32)).unwrap();
        assert_eq!(decoded.len(), 2);
    }

    #[test]
    fn rejects_discontinuous_frame_numbers() {
        let mut input = frame(0, false, false);
        input.extend_from_slice(&frame(2, false, false));
        assert_eq!(
            decode_frame_sequence(&input, stream_info(32)).err(),
            Some(FlacFrameSequenceError::DiscontinuousNumbering)
        );
    }

    #[test]
    fn rejects_strategy_changes_and_sample_count_mismatch() {
        let mut mixed = frame(0, false, false);
        mixed.extend_from_slice(&frame(16, true, false));
        assert_eq!(
            decode_frame_sequence(&mixed, stream_info(32)).err(),
            Some(FlacFrameSequenceError::BlockingStrategyChanged)
        );

        let single = frame(0, false, false);
        assert_eq!(
            decode_frame_sequence(&single, stream_info(32)).err(),
            Some(FlacFrameSequenceError::TotalSamplesMismatch)
        );
    }

    #[test]
    fn rejects_gaps_and_empty_input() {
        assert_eq!(
            decode_frame_sequence(&[], stream_info(0)).err(),
            Some(FlacFrameSequenceError::EmptyInput)
        );
        let mut input = frame(0, false, false);
        input.push(0x55);
        assert!(decode_frame_sequence(&input, stream_info(0)).is_err());
    }
    #[test]
    fn rejects_final_fixed_block_larger_than_regular_block_size() {
        let info = stream_info(48);
        let mut input = frame(0, false, false);
        input.extend_from_slice(&block_32_frame(1));
        assert_eq!(
            decode_frame_sequence(&input, info).err(),
            Some(FlacFrameSequenceError::FixedBlockSizeChanged)
        );
    }

    #[test]
    fn rejects_a_short_non_final_frame() {
        let info = stream_info_with_minimum(32, 32);
        let mut input = frame(0, false, false);
        input.extend_from_slice(&frame(1, false, false));
        assert_eq!(
            decode_frame_sequence(&input, info).err(),
            Some(FlacFrameSequenceError::NonFinalBlockTooSmall)
        );
    }

    #[test]
    fn accepts_shorter_final_frame_in_fixed_block_stream() {
        let info = stream_info(17);
        let mut input = frame(0, false, false);
        input.extend_from_slice(&short_final_frame(1));
        let decoded = decode_frame_sequence(&input, info).unwrap();
        assert_eq!(decoded.len(), 2);
        assert_eq!(decoded[0].block_size(), 16);
        assert_eq!(decoded[1].block_size(), 1);
    }
    #[test]
    fn rejects_fixed_block_size_change_before_final_frame() {
        let info = stream_info(64);
        let mut input = frame(0, false, false);
        input.extend_from_slice(&block_32_frame(1));
        input.extend_from_slice(&frame(2, false, false));
        assert_eq!(
            decode_frame_sequence(&input, info).err(),
            Some(FlacFrameSequenceError::FixedBlockSizeChanged)
        );
    }

}