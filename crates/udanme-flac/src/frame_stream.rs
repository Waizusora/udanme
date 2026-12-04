//! Bounded incremental FLAC frame stream decoding.

use crate::{
    decode_frame, scan_frame_header_candidates, frame_sequence::validate_frame_successor,
    FlacDecodedFrame, FlacFrameHeader, FlacFrameSequenceError, FlacStreamInfo,
};

/// Incremental decoder for a contiguous FLAC frame region.
///
/// A frame is emitted only after a later valid header candidate establishes
/// its end and the complete preceding frame passes subframe decoding and
/// CRC-16. The final buffered frame is emitted by finish(). The decoder owns
/// at most max_buffer_bytes of unprocessed input.
pub struct FlacFrameStreamDecoder {
    stream_info: FlacStreamInfo,
    buffer: Vec<u8>,
    max_buffer_bytes: usize,
    previous: Option<FlacFrameHeader>,
    decoded_samples: u64,
    finished: bool,
}

impl FlacFrameStreamDecoder {
    /// Creates a decoder with an explicit maximum pending-input buffer size.
    ///
    /// The limit must be non-zero and should be large enough to hold the
    /// largest encoded frame plus a following frame header.
    ///
    /// # Errors
    /// Returns InvalidBufferLimit when the limit is zero.
    pub fn new(stream_info: FlacStreamInfo, max_buffer_bytes: usize)
        -> Result<Self, FlacFrameSequenceError>
    {
        if max_buffer_bytes == 0 {
            return Err(FlacFrameSequenceError::InvalidBufferLimit);
        }
        Ok(Self {
            stream_info, buffer: Vec::new(), max_buffer_bytes,
            previous: None, decoded_samples: 0, finished: false,
        })
    }

    /// Returns the number of pending bytes retained by the decoder.
    #[must_use]
    pub fn buffered_len(&self) -> usize { self.buffer.len() }

    /// Returns the configured maximum pending-input buffer size.
    #[must_use]
    pub const fn max_buffer_bytes(&self) -> usize { self.max_buffer_bytes }

    /// Appends input and returns frames whose following boundary is confirmed.
    ///
    /// Each input slice must fit in the remaining buffer capacity. A full
    /// buffer with no confirmable next frame boundary returns BufferLimitExceeded.
    ///
    /// # Errors
    /// Returns an error for malformed sequences, discontinuous numbering,
    /// an exceeded buffer limit, or calls made after finish().
    pub fn push(&mut self, input: &[u8])
        -> Result<Vec<FlacDecodedFrame>, FlacFrameSequenceError>
    {
        if self.finished {
            return Err(FlacFrameSequenceError::AlreadyFinished);
        }
        let available = self.max_buffer_bytes.saturating_sub(self.buffer.len());
        if input.len() > available {
            return Err(FlacFrameSequenceError::BufferLimitExceeded);
        }
        self.buffer.extend_from_slice(input);
        let mut output = Vec::new();
        if let Err(error) = self.process_ready(&mut output) {
            self.finished = true;
            return Err(error);
        }
        Ok(output)
    }

    /// Marks input complete and decodes the final buffered frame.
    ///
    /// A non-zero STREAMINFO sample count must match accumulated samples.
    ///
    /// # Errors
    /// Returns an error for empty/truncated input, invalid final frame data,
    /// discontinuous numbering, sample-count mismatch, or repeated finish.
    pub fn finish(&mut self) -> Result<FlacDecodedFrame, FlacFrameSequenceError> {
        if self.finished {
            return Err(FlacFrameSequenceError::AlreadyFinished);
        }
        self.finished = true;
        let mut output = Vec::new();
        self.process_ready(&mut output)?;
        if self.buffer.is_empty() {
            return Err(FlacFrameSequenceError::EmptyInput);
        }
        let frame = decode_frame(&self.buffer, self.stream_info)
            .map_err(FlacFrameSequenceError::Frame)?;
        if let Some(previous) = self.previous {
            let previous_block_size = usize::try_from(previous.block_size())
                .map_err(|_| FlacFrameSequenceError::FixedBlockSizeChanged)?;
            if frame.header().blocking_strategy() == crate::FlacBlockingStrategy::Fixed
                && frame.block_size() > previous_block_size
            {
                return Err(FlacFrameSequenceError::FixedBlockSizeChanged);
            }
        }
        self.accept_frame(&frame)?;
        if self.stream_info.total_samples() != 0
            && self.decoded_samples != self.stream_info.total_samples()
        {
            return Err(FlacFrameSequenceError::TotalSamplesMismatch);
        }
        self.buffer.clear();
        Ok(frame)
    }

    fn process_ready(&mut self, output: &mut Vec<FlacDecodedFrame>)
        -> Result<(), FlacFrameSequenceError>
    {
        loop {
            let candidates = scan_frame_header_candidates(&self.buffer, self.stream_info);
            if candidates.is_empty() {
                if self.previous.is_none() && self.buffer.len() >= 2 && self.buffer[0] != 0xff {
                    return Err(FlacFrameSequenceError::FirstFrameNotAtStart);
                }
                return Ok(());
            }
            if self.previous.is_none() && candidates[0].offset() != 0 {
                return Err(FlacFrameSequenceError::FirstFrameNotAtStart);
            }
            let mut accepted = false;
            for candidate in &candidates {
                if candidate.offset() == 0 { continue; }
                let Ok(frame) = decode_frame(&self.buffer[..candidate.offset()], self.stream_info)
                    else { continue; };
                if frame.block_size() < usize::from(self.stream_info.min_block_size()) {
                    return Err(FlacFrameSequenceError::NonFinalBlockTooSmall);
                }
                if let Some(previous) = self.previous {
                    let previous_block_size = usize::try_from(previous.block_size())
                        .map_err(|_| FlacFrameSequenceError::FixedBlockSizeChanged)?;
                    if frame.header().blocking_strategy() == crate::FlacBlockingStrategy::Fixed
                        && previous_block_size != frame.block_size()
                    {
                        return Err(FlacFrameSequenceError::FixedBlockSizeChanged);
                    }
                }
                self.accept_frame(&frame)?;
                output.push(frame);
                self.buffer.drain(..candidate.offset());
                accepted = true;
                break;
            }
            if !accepted { return Ok(()); }
        }
    }

    fn accept_frame(&mut self, frame: &FlacDecodedFrame)
        -> Result<(), FlacFrameSequenceError>
    {
        validate_frame_successor(
            self.previous, frame.header().blocking_strategy(),
            frame.header().coded_number(),
        )?;
        self.decoded_samples = self.decoded_samples
            .checked_add(u64::from(frame.header().block_size()))
            .ok_or(FlacFrameSequenceError::TotalSamplesMismatch)?;
        self.previous = Some(frame.header());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode_frame_sequence, parse_metadata};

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

    fn frame(number: u8) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xf8, 0x60, 0x00, number, 15];
        bytes.push(crc8(&bytes));
        bytes.push(0x00);
        bytes.extend_from_slice(&0i16.to_be_bytes());
        let checksum = crc16(&bytes);
        bytes.extend_from_slice(&checksum.to_be_bytes());
        bytes
    }

    #[test]
    fn emits_frames_incrementally_across_arbitrary_chunks() {
        let info = stream_info(32);
        let first = frame(0);
        let second = frame(1);
        let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
        assert!(decoder.push(&first[..4]).unwrap().is_empty());
        assert!(decoder.push(&first[4..]).unwrap().is_empty());
        let emitted = decoder.push(&second[..7]).unwrap();
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].header().coded_number(), 0);
        assert!(decoder.push(&second[7..]).unwrap().is_empty());
        let last = decoder.finish().unwrap();
        assert_eq!(last.header().coded_number(), 1);
        assert_eq!(decoder.buffered_len(), 0);
    }

    #[test]
    fn decoding_is_invariant_at_every_single_split_boundary() {
        let info = stream_info(32);
        let mut input = frame(0);
        input.extend_from_slice(&frame(1));
        let expected = decode_frame_sequence(&input, info).unwrap();

        for split in 0..=input.len() {
            let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
            let mut actual = decoder.push(&input[..split]).unwrap();
            assert!(decoder.buffered_len() <= decoder.max_buffer_bytes());
            actual.extend(decoder.push(&input[split..]).unwrap());
            assert!(decoder.buffered_len() <= decoder.max_buffer_bytes());
            actual.push(decoder.finish().unwrap());
            assert_eq!(actual, expected, "frame output differs at split {split}");
            assert_eq!(decoder.buffered_len(), 0);
        }
    }

    #[test]
    fn decoding_is_invariant_for_single_byte_chunks() {
        let info = stream_info(32);
        let mut input = frame(0);
        input.extend_from_slice(&frame(1));
        let expected = decode_frame_sequence(&input, info).unwrap();
        let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
        let mut actual = Vec::new();

        for byte in &input {
            actual.extend(decoder.push(core::slice::from_ref(byte)).unwrap());
            assert!(decoder.buffered_len() <= decoder.max_buffer_bytes());
        }
        actual.push(decoder.finish().unwrap());
        assert_eq!(actual, expected);
        assert_eq!(decoder.buffered_len(), 0);
    }

    #[test]
    fn output_matches_whole_sequence_decoder() {
        let info = stream_info(32);
        let mut input = frame(0);
        input.extend_from_slice(&frame(1));
        let expected = decode_frame_sequence(&input, info).unwrap();
        let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
        let mut actual = decoder.push(&input).unwrap();
        actual.push(decoder.finish().unwrap());
        assert_eq!(actual, expected);
    }

    #[test]
    fn enforces_buffer_limit_and_finished_state() {
        let info = stream_info(0);
        assert_eq!(FlacFrameStreamDecoder::new(info, 0).err(),
            Some(FlacFrameSequenceError::InvalidBufferLimit));
        let mut decoder = FlacFrameStreamDecoder::new(info, 3).unwrap();
        assert_eq!(decoder.push(&[0xff, 0xf8, 0xff, 0xff]).err(),
            Some(FlacFrameSequenceError::BufferLimitExceeded));
        assert!(decoder.finish().is_err());
        assert_eq!(decoder.push(&[0]).err(),
            Some(FlacFrameSequenceError::AlreadyFinished));
        assert_eq!(decoder.finish().err(),
            Some(FlacFrameSequenceError::AlreadyFinished));
    }

    #[test]
    fn enters_terminal_state_after_invalid_frame_sequence() {
        let info = stream_info(0);
        let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
        // A valid frame header with an invalid CRC-8 is rejected during boundary scanning.
        let mut malformed = frame(0);
        malformed[6] ^= 0x01;
        let mut input = malformed;
        input.extend_from_slice(&frame(1));
        assert!(decoder.push(&input).is_err());
        assert_eq!(
            decoder.push(&frame(2)).err(),
            Some(FlacFrameSequenceError::AlreadyFinished)
        );
        assert_eq!(
            decoder.finish().err(),
            Some(FlacFrameSequenceError::AlreadyFinished)
        );
    }

    #[test]
    fn enters_terminal_state_after_truncated_finish() {
        let info = stream_info(0);
        let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
        decoder.push(&[0xff, 0xf8]).unwrap();
        assert!(decoder.finish().is_err());
        assert_eq!(
            decoder.push(&frame(0)).err(),
            Some(FlacFrameSequenceError::AlreadyFinished)
        );
        assert_eq!(
            decoder.finish().err(),
            Some(FlacFrameSequenceError::AlreadyFinished)
        );
    }

    #[test]
    fn rejects_sample_count_mismatch_at_finish() {
        let info = stream_info(32);
        let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
        decoder.push(&frame(0)).unwrap();
        assert_eq!(decoder.finish().err(),
            Some(FlacFrameSequenceError::TotalSamplesMismatch));
    }
    #[test]
    fn rejects_a_short_frame_when_a_following_boundary_is_seen() {
        let info = stream_info_with_minimum(32, 32);
        let mut input = frame(0);
        input.extend_from_slice(&frame(1));
        let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
        assert_eq!(
            decoder.push(&input).err(),
            Some(FlacFrameSequenceError::NonFinalBlockTooSmall)
        );
    }

    #[test]
    fn rejects_final_fixed_block_larger_than_regular_block_size() {
        let info = stream_info(48);
        let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
        assert!(decoder.push(&frame(0)).unwrap().is_empty());
        assert_eq!(
            decoder.push(&block_32_frame(1)).unwrap().len(),
            1
        );
        assert_eq!(
            decoder.finish().err(),
            Some(FlacFrameSequenceError::FixedBlockSizeChanged)
        );
    }

    #[test]
    fn emits_shorter_final_frame_for_fixed_block_stream() {
        let info = stream_info(17);
        let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
        let first = frame(0);
        let final_frame = short_final_frame(1);
        assert!(decoder.push(&first).unwrap().is_empty());
        let emitted = decoder.push(&final_frame).unwrap();
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].block_size(), 16);
        let last = decoder.finish().unwrap();
        assert_eq!(last.block_size(), 1);
    }
    #[test]
    fn rejects_fixed_block_size_change_before_final_frame() {
        let info = stream_info(64);
        let mut decoder = FlacFrameStreamDecoder::new(info, 128).unwrap();
        assert!(decoder.push(&frame(0)).unwrap().is_empty());
        assert_eq!(decoder.push(&block_32_frame(1)).unwrap().len(), 1);
        assert_eq!(
            decoder.push(&frame(2)).err(),
            Some(FlacFrameSequenceError::FixedBlockSizeChanged)
        );
    }

}