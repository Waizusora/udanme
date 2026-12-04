//! Incremental decoding of complete FLAC files, including metadata and PCM integrity checks.

use crate::{
    FlacDecodedFrame, FlacFrameSequenceError, FlacFrameStreamDecoder, FlacMd5Error,
    FlacMd5Status, FlacMd5Verifier, FlacMetadata, FlacMetadataError,
    parse_metadata,
};

/// Errors produced while incrementally decoding a complete FLAC file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacFileStreamError {
    /// The marker or metadata section is invalid.
    Metadata(FlacMetadataError),
    /// Metadata exceeds the configured buffering limit.
    MetadataBufferLimitExceeded,
    /// The frame stream is invalid or exceeds its pending-input limit.
    Frames(FlacFrameSequenceError),
    /// Decoded PCM violates STREAMINFO integrity constraints.
    Md5(FlacMd5Error),
    /// One of the configured buffer limits is zero.
    InvalidBufferLimit,
    /// The decoder has already been finished or has entered a terminal error state.
    AlreadyFinished,
}

impl core::fmt::Display for FlacFileStreamError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Metadata(error) => write!(f, "FLAC file stream metadata: {error}"),
            Self::MetadataBufferLimitExceeded => f.write_str("FLAC metadata exceeds configured buffer limit"),
            Self::Frames(error) => write!(f, "FLAC file stream frames: {error}"),
            Self::Md5(error) => write!(f, "FLAC file stream PCM verification: {error}"),
            Self::InvalidBufferLimit => f.write_str("FLAC file stream buffer limits must be non-zero"),
            Self::AlreadyFinished => f.write_str("FLAC file stream decoder is already finished"),
        }
    }
}

impl std::error::Error for FlacFileStreamError {}

/// Final state returned after a complete incremental FLAC file has been decoded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacFileStreamFinish {
    metadata: FlacMetadata,
    final_frame: FlacDecodedFrame,
    samples_per_channel: u64,
    md5_status: FlacMd5Status,
}

impl FlacFileStreamFinish {
    /// Returns all validated file metadata.
    #[must_use]
    pub const fn metadata(&self) -> &FlacMetadata { &self.metadata }

    /// Returns the final frame, which is held until end-of-input is confirmed.
    #[must_use]
    pub const fn final_frame(&self) -> &FlacDecodedFrame { &self.final_frame }

    /// Returns the decoded sample count per channel.
    #[must_use]
    pub const fn samples_per_channel(&self) -> u64 { self.samples_per_channel }

    /// Returns the STREAMINFO MD5 verification result.
    #[must_use]
    pub const fn md5_status(&self) -> FlacMd5Status { self.md5_status }
}

/// Incremental whole-file FLAC decoder with bounded pending-input memory.
///
/// Metadata is accumulated only until the final metadata block is complete.
/// Audio bytes are then passed to the bounded frame-stream decoder. Completed
/// frames are returned by `push`; only the final frame is retained until
/// `finish`. PCM MD5 is updated as frames are emitted, so decoded PCM history
/// is never retained by this decoder.
///
/// The metadata limit includes the four-byte marker and every metadata header
/// and payload. The frame limit is passed to `FlacFrameStreamDecoder` and must
/// accommodate the largest encoded frame plus a following frame header.
pub struct FlacFileStreamDecoder {
    metadata_buffer: Vec<u8>,
    metadata_limit: usize,
    max_frame_buffer_bytes: usize,
    metadata: Option<FlacMetadata>,
    frame_decoder: Option<FlacFrameStreamDecoder>,
    verifier: Option<FlacMd5Verifier>,
    finished: bool,
}

enum MetadataProgress {
    Need(usize),
    Complete(usize),
}

impl FlacFileStreamDecoder {
    /// Creates a whole-file decoder with independent metadata and frame limits.
    ///
    /// # Errors
    /// Returns `InvalidBufferLimit` if either limit is zero.
    pub fn new(
        max_metadata_bytes: usize,
        max_frame_buffer_bytes: usize,
    ) -> Result<Self, FlacFileStreamError> {
        if max_metadata_bytes == 0 || max_frame_buffer_bytes == 0 {
            return Err(FlacFileStreamError::InvalidBufferLimit);
        }
        Ok(Self {
            metadata_buffer: Vec::new(),
            metadata_limit: max_metadata_bytes,
            max_frame_buffer_bytes,
            metadata: None,
            frame_decoder: None,
            verifier: None,
            finished: false,
        })
    }

    /// Returns parsed metadata after the complete metadata section is received.
    #[must_use]
    pub fn metadata(&self) -> Option<&FlacMetadata> { self.metadata.as_ref() }

    /// Returns the number of metadata bytes currently buffered.
    #[must_use]
    pub fn metadata_buffered_len(&self) -> usize { self.metadata_buffer.len() }

    /// Appends arbitrary file bytes and returns every frame whose end is confirmed.
    ///
    /// Input may be larger than the frame pending-input limit; it is split into
    /// bounded pieces internally. The configured frame limit must still be large
    /// enough to confirm a boundary before its pending buffer fills.
    ///
    /// # Errors
    /// Returns an error for malformed metadata or frames, configured buffer
    /// limits, PCM integrity violations, or calls after finish. An error places
    /// the decoder in a terminal state.
    pub fn push(&mut self, input: &[u8]) -> Result<Vec<FlacDecodedFrame>, FlacFileStreamError> {
        if self.finished {
            return Err(FlacFileStreamError::AlreadyFinished);
        }
        let result = self.push_inner(input);
        if result.is_err() {
            self.finished = true;
        }
        result
    }

    fn push_inner(&mut self, mut input: &[u8]) -> Result<Vec<FlacDecodedFrame>, FlacFileStreamError> {
        let mut output = Vec::new();

        while self.metadata.is_none() {
            let progress = metadata_progress(&self.metadata_buffer)
                .map_err(FlacFileStreamError::Metadata)?;
            let target = match progress {
                MetadataProgress::Need(target) => target,
                MetadataProgress::Complete(length) => {
                    let (metadata, consumed) = parse_metadata(&self.metadata_buffer)
                        .map_err(FlacFileStreamError::Metadata)?;
                    if consumed != length || consumed != self.metadata_buffer.len() {
                        return Err(FlacFileStreamError::Metadata(FlacMetadataError::TruncatedMetadata));
                    }
                    let stream_info = metadata.stream_info();
                    let frame_decoder = FlacFrameStreamDecoder::new(
                        stream_info,
                        self.frame_limit_from_configuration()?,
                    ).map_err(FlacFileStreamError::Frames)?;
                    self.verifier = Some(FlacMd5Verifier::new(stream_info));
                    self.frame_decoder = Some(frame_decoder);
                    self.metadata = Some(metadata);
                    self.metadata_buffer.clear();
                    break;
                }
            };

            if target > self.metadata_limit {
                return Err(FlacFileStreamError::MetadataBufferLimitExceeded);
            }
            if self.metadata_buffer.len() == target {
                continue;
            }
            if input.is_empty() {
                return Ok(output);
            }
            let count = (target - self.metadata_buffer.len()).min(input.len());
            self.metadata_buffer.extend_from_slice(&input[..count]);
            input = &input[count..];
        }

        if !input.is_empty() {
            self.push_audio(input, &mut output)?;
        }
        Ok(output)
    }

    fn frame_limit_from_configuration(&self) -> Result<usize, FlacFileStreamError> {
        Ok(self.max_frame_buffer_bytes)
    }

    fn push_audio(
        &mut self,
        mut input: &[u8],
        output: &mut Vec<FlacDecodedFrame>,
    ) -> Result<(), FlacFileStreamError> {
        let decoder = self.frame_decoder.as_mut().ok_or(
            FlacFileStreamError::Metadata(FlacMetadataError::TruncatedMetadata)
        )?;
        while !input.is_empty() {
            let available = decoder.max_buffer_bytes().saturating_sub(decoder.buffered_len());
            if available == 0 {
                return Err(FlacFileStreamError::Frames(FlacFrameSequenceError::BufferLimitExceeded));
            }
            let count = available.min(input.len());
            let frames = decoder.push(&input[..count]).map_err(FlacFileStreamError::Frames)?;
            input = &input[count..];
            for frame in frames {
                self.verifier.as_mut().ok_or(
                    FlacFileStreamError::Metadata(FlacMetadataError::TruncatedMetadata)
                )?.update_frame(&frame).map_err(FlacFileStreamError::Md5)?;
                output.push(frame);
            }
        }
        Ok(())
    }

    /// Finishes the file, validates its final frame, sample count, and PCM MD5.
    ///
    /// # Errors
    /// Returns an error for incomplete metadata/audio, invalid final frame data,
    /// a sample-count mismatch, or a PCM MD5 mismatch. The decoder becomes
    /// terminal whether finishing succeeds or fails.
    pub fn finish(&mut self) -> Result<FlacFileStreamFinish, FlacFileStreamError> {
        if self.finished {
            return Err(FlacFileStreamError::AlreadyFinished);
        }
        self.finished = true;

        if self.metadata.is_none() {
            return Err(FlacFileStreamError::Metadata(FlacMetadataError::TruncatedMetadata));
        }
        let final_frame = self.frame_decoder.as_mut().ok_or(
            FlacFileStreamError::Metadata(FlacMetadataError::TruncatedMetadata)
        )?.finish().map_err(FlacFileStreamError::Frames)?;

        let verifier = self.verifier.as_mut().ok_or(
            FlacFileStreamError::Metadata(FlacMetadataError::TruncatedMetadata)
        )?;
        verifier.update_frame(&final_frame).map_err(FlacFileStreamError::Md5)?;
        let samples_per_channel = verifier.samples_per_channel();
        let md5_status = self.verifier.take().ok_or(
            FlacFileStreamError::Metadata(FlacMetadataError::TruncatedMetadata)
        )?.finish().map_err(FlacFileStreamError::Md5)?;

        Ok(FlacFileStreamFinish {
            metadata: self.metadata.take().ok_or(
                FlacFileStreamError::Metadata(FlacMetadataError::TruncatedMetadata)
            )?,
            final_frame,
            samples_per_channel,
            md5_status,
        })
    }
}

fn metadata_progress(input: &[u8]) -> Result<MetadataProgress, FlacMetadataError> {
    const MARKER: &[u8; 4] = b"fLaC";
    let prefix_len = input.len().min(MARKER.len());
    if input.get(..prefix_len) != Some(&MARKER[..prefix_len]) {
        return Err(FlacMetadataError::InvalidMarker);
    }
    if input.len() < MARKER.len() {
        return Ok(MetadataProgress::Need(MARKER.len()));
    }

    let mut offset = MARKER.len();
    loop {
        let header_end = offset.checked_add(4).ok_or(FlacMetadataError::TruncatedMetadata)?;
        if input.len() < header_end {
            return Ok(MetadataProgress::Need(header_end));
        }
        let header = &input[offset..header_end];
        let last = header[0] & 0x80 != 0;
        let length = (usize::from(header[1]) << 16)
            | (usize::from(header[2]) << 8)
            | usize::from(header[3]);
        let payload_end = header_end.checked_add(length)
            .ok_or(FlacMetadataError::TruncatedMetadata)?;
        if input.len() < payload_end {
            return Ok(MetadataProgress::Need(payload_end));
        }
        if last {
            return Ok(MetadataProgress::Complete(payload_end));
        }
        offset = payload_end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use md5::{Digest, Md5};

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

    fn stream_info(md5: [u8; 16]) -> Vec<u8> {
        stream_info_with_samples(md5, 16)
    }

    fn stream_info_with_samples(md5: [u8; 16], samples: u64) -> Vec<u8> {
        let mut file = b"fLaC".to_vec();
        file.extend_from_slice(&[0x80, 0, 0, 34]);
        let mut payload = [0u8; 34];
        payload[..2].copy_from_slice(&16u16.to_be_bytes());
        payload[2..4].copy_from_slice(&16u16.to_be_bytes());
        let packed = (48_000u64 << 44) | (15u64 << 36) | samples;
        payload[10..18].copy_from_slice(&packed.to_be_bytes());
        payload[18..34].copy_from_slice(&md5);
        file.extend_from_slice(&payload);
        file
    }

    fn zero_frame() -> Vec<u8> {
        zero_frame_number(0)
    }

    fn zero_frame_number(number: u8) -> Vec<u8> {
        let mut frame = vec![0xff, 0xf8, 0x60, 0x00, number, 15];
        let header_crc = crc8(&frame);
        frame.push(header_crc);
        frame.push(0x00);
        frame.extend_from_slice(&0i16.to_be_bytes());
        let checksum = crc16(&frame);
        frame.extend_from_slice(&checksum.to_be_bytes());
        frame
    }

    fn valid_file() -> Vec<u8> {
        let digest: [u8; 16] = Md5::digest([0u8; 32]).into();
        let mut file = stream_info(digest);
        file.extend_from_slice(&zero_frame());
        file
    }

    #[test]
    fn decodes_complete_file_across_single_byte_chunks() {
        let input = valid_file();
        let mut decoder = FlacFileStreamDecoder::new(1024, 128).unwrap();
        let mut emitted = Vec::new();
        for byte in &input {
            emitted.extend(decoder.push(core::slice::from_ref(byte)).unwrap());
        }
        assert!(emitted.is_empty());
        let finished = decoder.finish().unwrap();
        assert_eq!(finished.final_frame().channel(0), Some(&[0; 16][..]));
        assert_eq!(finished.samples_per_channel(), 16);
        assert_eq!(finished.md5_status(), FlacMd5Status::Verified);
        assert_eq!(finished.metadata().stream_info().channels(), 1);
    }

    #[test]
    fn emits_completed_frames_and_verifies_md5_across_multiple_frames() {
        let digest: [u8; 16] = Md5::digest([0u8; 64]).into();
        let mut input = stream_info_with_samples(digest, 32);
        input.extend_from_slice(&zero_frame_number(0));
        input.extend_from_slice(&zero_frame_number(1));

        let mut decoder = FlacFileStreamDecoder::new(1024, 128).unwrap();
        let emitted = decoder.push(&input).unwrap();
        assert_eq!(emitted.len(), 1);
        assert_eq!(emitted[0].header().coded_number(), 0);

        let finished = decoder.finish().unwrap();
        assert_eq!(finished.final_frame().header().coded_number(), 1);
        assert_eq!(finished.samples_per_channel(), 32);
        assert_eq!(finished.md5_status(), FlacMd5Status::Verified);
    }

    #[test]
    fn accepts_large_pushes_and_emits_completed_frames() {
        let input = valid_file();
        let mut decoder = FlacFileStreamDecoder::new(1024, 128).unwrap();
        let frames = decoder.push(&input).unwrap();
        assert!(frames.is_empty());
        let finished = decoder.finish().unwrap();
        assert_eq!(finished.final_frame().block_size(), 16);
    }

    #[test]
    fn reports_metadata_only_after_final_metadata_block() {
        let mut input = stream_info([0; 16]);
        input[4] = 0x00;
        input.extend_from_slice(&[0x81, 0, 0, 2, 0, 0]);
        let mut decoder = FlacFileStreamDecoder::new(128, 128).unwrap();
        assert!(decoder.push(&input[..10]).unwrap().is_empty());
        assert!(decoder.metadata().is_none());
        assert!(decoder.push(&input[10..]).unwrap().is_empty());
        assert!(decoder.metadata().is_some());
    }

    #[test]
    fn rejects_metadata_limit_and_invalid_marker() {
        let mut decoder = FlacFileStreamDecoder::new(8, 128).unwrap();
        assert_eq!(
            decoder.push(b"fLaC\x80\x00\x00\x22").err(),
            Some(FlacFileStreamError::MetadataBufferLimitExceeded)
        );
        let mut decoder = FlacFileStreamDecoder::new(128, 128).unwrap();
        assert_eq!(
            decoder.push(b"nope").err(),
            Some(FlacFileStreamError::Metadata(FlacMetadataError::InvalidMarker))
        );
    }

    #[test]
    fn verifies_pcm_md5_mismatch_at_finish() {
        let mut input = stream_info([0x5a; 16]);
        input.extend_from_slice(&zero_frame());
        let mut decoder = FlacFileStreamDecoder::new(1024, 128).unwrap();
        decoder.push(&input).unwrap();
        assert!(matches!(
            decoder.finish(),
            Err(FlacFileStreamError::Md5(FlacMd5Error::Mismatch { .. }))
        ));
    }

    #[test]
    fn rejects_incomplete_metadata_and_repeated_finish() {
        let mut decoder = FlacFileStreamDecoder::new(128, 128).unwrap();
        decoder.push(b"fLaC").unwrap();
        assert_eq!(
            decoder.finish().err(),
            Some(FlacFileStreamError::Metadata(FlacMetadataError::TruncatedMetadata))
        );
        assert_eq!(decoder.finish().err(), Some(FlacFileStreamError::AlreadyFinished));
    }

    #[test]
    fn metadata_push_errors_make_the_decoder_terminal() {
        let mut invalid_marker = FlacFileStreamDecoder::new(128, 128).unwrap();
        assert_eq!(
            invalid_marker.push(b"nope").err(),
            Some(FlacFileStreamError::Metadata(FlacMetadataError::InvalidMarker))
        );
        assert_eq!(
            invalid_marker.push(&valid_file()).err(),
            Some(FlacFileStreamError::AlreadyFinished)
        );
        assert_eq!(
            invalid_marker.finish().err(),
            Some(FlacFileStreamError::AlreadyFinished)
        );

        let mut over_limit = FlacFileStreamDecoder::new(8, 128).unwrap();
        assert_eq!(
            over_limit.push(b"fLaC\x80\x00\x00\x22").err(),
            Some(FlacFileStreamError::MetadataBufferLimitExceeded)
        );
        assert_eq!(
            over_limit.push(&valid_file()).err(),
            Some(FlacFileStreamError::AlreadyFinished)
        );
    }

    #[test]
    fn frame_finish_errors_make_the_decoder_terminal() {
        let mut input = stream_info([0; 16]);
        input.extend_from_slice(&zero_frame()[..7]);
        let mut decoder = FlacFileStreamDecoder::new(1024, 128).unwrap();
        decoder.push(&input).unwrap();
        assert!(matches!(
            decoder.finish(),
            Err(FlacFileStreamError::Frames(_))
        ));
        assert_eq!(
            decoder.push(&zero_frame()).err(),
            Some(FlacFileStreamError::AlreadyFinished)
        );
        assert_eq!(
            decoder.finish().err(),
            Some(FlacFileStreamError::AlreadyFinished)
        );
    }

    #[test]
    fn md5_finish_errors_make_the_decoder_terminal() {
        let mut input = stream_info([0x5a; 16]);
        input.extend_from_slice(&zero_frame());
        let mut decoder = FlacFileStreamDecoder::new(1024, 128).unwrap();
        decoder.push(&input).unwrap();
        assert!(matches!(
            decoder.finish(),
            Err(FlacFileStreamError::Md5(FlacMd5Error::Mismatch { .. }))
        ));
        assert_eq!(
            decoder.push(&zero_frame()).err(),
            Some(FlacFileStreamError::AlreadyFinished)
        );
        assert_eq!(
            decoder.finish().err(),
            Some(FlacFileStreamError::AlreadyFinished)
        );
    }

    #[test]
    fn decoding_is_invariant_at_every_single_split_boundary() {
        let digest: [u8; 16] = Md5::digest([0u8; 64]).into();
        let metadata = stream_info_with_samples(digest, 32);
        let mut input = metadata.clone();
        input.extend_from_slice(&zero_frame_number(0));
        input.extend_from_slice(&zero_frame_number(1));

        let expected_frames = {
            let mut frames = Vec::new();
            let mut decoder = FlacFileStreamDecoder::new(1024, 128).unwrap();
            frames.extend(decoder.push(&input).unwrap());
            frames.push(decoder.finish().unwrap().final_frame().clone());
            frames
        };

        for split in 0..=input.len() {
            let mut decoder = FlacFileStreamDecoder::new(1024, 128).unwrap();
            let mut actual_frames = decoder.push(&input[..split]).unwrap();
            assert!(
                decoder.metadata_buffered_len() <= metadata.len(),
                "metadata buffer exceeded the complete metadata size at split {split}"
            );
            actual_frames.extend(decoder.push(&input[split..]).unwrap());
            assert!(
                decoder.metadata_buffered_len() <= metadata.len(),
                "metadata buffer exceeded the complete metadata size after split {split}"
            );
            let finished = decoder.finish().unwrap();
            actual_frames.push(finished.final_frame().clone());

            assert_eq!(actual_frames, expected_frames, "frame output differs at split {split}");
            assert_eq!(finished.metadata().stream_info().total_samples(), 32);
            assert_eq!(finished.samples_per_channel(), 32);
            assert_eq!(finished.md5_status(), FlacMd5Status::Verified);
        }
    }

    #[test]
    fn metadata_limit_accepts_exact_size_and_rejects_one_byte_less() {
        let metadata = stream_info([0; 16]);

        let mut exact = FlacFileStreamDecoder::new(metadata.len(), 128).unwrap();
        exact.push(&metadata).unwrap();
        assert!(exact.metadata().is_some());
        assert_eq!(exact.metadata_buffered_len(), 0);

        let mut undersized = FlacFileStreamDecoder::new(metadata.len() - 1, 128).unwrap();
        assert_eq!(
            undersized.push(&metadata).err(),
            Some(FlacFileStreamError::MetadataBufferLimitExceeded)
        );
        assert_eq!(
            undersized.push(&metadata).err(),
            Some(FlacFileStreamError::AlreadyFinished)
        );
    }
}
