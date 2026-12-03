//! Whole-file FLAC decoding and STREAMINFO integrity verification.

use crate::{
    frame_sequence::decode_frame_sequence_with_offsets,
    parse_metadata,
    seek::{build_seek_index, locate_sample},
    FlacFrameSequenceError, FlacMd5Error, FlacMd5Status, FlacMd5Verifier,
    FlacMetadata, FlacMetadataError, FlacDecodedFrame, FlacSeekIndexError, FlacSeekPosition,
};

/// A completely decoded FLAC file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacDecodedFile {
    metadata: FlacMetadata,
    frames: Vec<FlacDecodedFrame>,
    frame_stream_offsets: Vec<u64>,
    frame_sample_starts: Vec<u64>,
    md5_status: FlacMd5Status,
    samples_per_channel: u64,
}

impl FlacDecodedFile {
    /// Returns the parsed metadata summary.
    #[must_use]
    pub const fn metadata(&self) -> &FlacMetadata {
        &self.metadata
    }

    /// Returns all decoded audio frames in stream order.
    #[must_use]
    pub fn frames(&self) -> &[FlacDecodedFrame] {
        &self.frames
    }

    /// Returns the byte offset of a decoded frame from the first audio frame.
    #[must_use]
    pub fn frame_stream_offset(&self, frame_index: usize) -> Option<u64> {
        self.frame_stream_offsets.get(frame_index).copied()
    }

    /// Locates a zero-based absolute per-channel sample in the decoded frames.
    #[must_use]
    pub fn seek_sample(&self, sample_number: u64) -> Option<FlacSeekPosition> {
        locate_sample(&self.frames, &self.frame_stream_offsets, &self.frame_sample_starts, sample_number)
    }

    /// Returns the STREAMINFO MD5 verification result.
    #[must_use]
    pub const fn md5_status(&self) -> FlacMd5Status {
        self.md5_status
    }

    /// Returns the total number of decoded samples per channel.
    #[must_use]
    pub const fn samples_per_channel(&self) -> u64 {
        self.samples_per_channel
    }
}

/// Errors produced while decoding a complete FLAC file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacFileDecodeError {
    /// The FLAC marker or metadata section is invalid.
    Metadata(FlacMetadataError),
    /// The audio frame region is invalid or inconsistent.
    Frames(FlacFrameSequenceError),
    /// The decoded PCM does not satisfy STREAMINFO integrity constraints.
    Md5(FlacMd5Error),
    /// A SEEKTABLE entry does not identify its declared decoded frame.
    Seek(FlacSeekIndexError),
}

impl core::fmt::Display for FlacFileDecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Metadata(error) => write!(f, "FLAC file metadata: {error}"),
            Self::Frames(error) => write!(f, "FLAC file audio frames: {error}"),
            Self::Md5(error) => write!(f, "FLAC file PCM verification: {error}"),
            Self::Seek(error) => write!(f, "FLAC file seek index: {error}"),
        }
    }
}

impl std::error::Error for FlacFileDecodeError {}

/// Parses and decodes one complete FLAC file held in memory.
///
/// The file must contain a valid `fLaC` marker, a complete metadata section,
/// and a contiguous audio-frame region ending at the end of the input. The
/// metadata parser validates STREAMINFO and skips other defined metadata
/// payloads without interpreting them. Audio frames are decoded in order,
/// then checked against STREAMINFO's sample count and PCM MD5 signature.
///
/// This convenience API retains all decoded frames in the returned value.
/// Applications that need bounded pending-input buffering without retaining
/// the complete decoded output should use `crate::FlacFrameStreamDecoder` directly
/// after parsing metadata.
///
/// # Errors
/// Returns an error for malformed metadata, invalid frame sequences, sample
/// count inconsistencies, or a PCM MD5 mismatch.
pub fn decode_file(input: &[u8]) -> Result<FlacDecodedFile, FlacFileDecodeError> {
    let (metadata, audio_offset) =
        parse_metadata(input).map_err(FlacFileDecodeError::Metadata)?;
    let stream_info = metadata.stream_info();
    let indexed_frames = decode_frame_sequence_with_offsets(&input[audio_offset..], stream_info)
        .map_err(FlacFileDecodeError::Frames)?;
    let (frame_stream_offsets, frame_sample_starts) =
        build_seek_index(&metadata, &indexed_frames).map_err(FlacFileDecodeError::Seek)?;
    let frames: Vec<FlacDecodedFrame> = indexed_frames.into_iter().map(|(_, frame)| frame).collect();

    let mut verifier = FlacMd5Verifier::new(stream_info);
    for frame in &frames {
        verifier.update_frame(frame).map_err(FlacFileDecodeError::Md5)?;
    }
    let samples_per_channel = verifier.samples_per_channel();
    let md5_status = verifier.finish().map_err(FlacFileDecodeError::Md5)?;

    Ok(FlacDecodedFile { metadata, frames, frame_stream_offsets, frame_sample_starts, md5_status, samples_per_channel })
}

#[cfg(test)]
mod tests {
    use super::*;
    use md5::{Digest, Md5};

    fn decode_hex(hex: &str) -> Vec<u8> {
        let digits: Vec<u8> = hex.bytes().filter(|byte| !byte.is_ascii_whitespace()).collect();
        assert_eq!(digits.len() % 2, 0, "RFC hexadecimal fixture has an odd digit count");
        digits.chunks_exact(2).map(|pair| {
            let pair = core::str::from_utf8(pair).expect("RFC hexadecimal digits are ASCII");
            u8::from_str_radix(pair, 16).expect("valid RFC hexadecimal byte")
        }).collect()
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

    fn stream_info(md5: [u8; 16]) -> Vec<u8> {
        let mut file = b"fLaC".to_vec();
        file.extend_from_slice(&[0x80, 0, 0, 34]);
        let mut payload = [0u8; 34];
        payload[..2].copy_from_slice(&16u16.to_be_bytes());
        payload[2..4].copy_from_slice(&16u16.to_be_bytes());
        let packed = (48_000u64 << 44) | (15u64 << 36) | 16;
        payload[10..18].copy_from_slice(&packed.to_be_bytes());
        payload[18..34].copy_from_slice(&md5);
        file.extend_from_slice(&payload);
        file
    }

    fn zero_frame() -> Vec<u8> {
        let mut frame = vec![0xff, 0xf8, 0x60, 0x00, 0x00, 15];
        let header_crc = crc8(&frame);
        frame.push(header_crc);
        frame.push(0x00); // Constant subframe, zero-valued 16-bit samples.
        frame.extend_from_slice(&0i16.to_be_bytes());
        let frame_crc = crc16(&frame);
        frame.extend_from_slice(&frame_crc.to_be_bytes());
        frame
    }

    fn valid_file() -> Vec<u8> {
        let digest: [u8; 16] = Md5::digest([0u8; 32]).into();
        let mut file = stream_info(digest);
        file.extend_from_slice(&zero_frame());
        file
    }

    fn file_with_seek_point(sample_number: u64, stream_offset: u64, frame_samples: u16) -> Vec<u8> {
        let mut file = valid_file();
        file[4] = 0x00; // STREAMINFO is followed by SEEKTABLE.
        let mut seek_block = vec![0x83, 0, 0, 18];
        seek_block.extend_from_slice(&sample_number.to_be_bytes());
        seek_block.extend_from_slice(&stream_offset.to_be_bytes());
        seek_block.extend_from_slice(&frame_samples.to_be_bytes());
        file.splice(42..42, seek_block);
        file
    }

    #[test]
    fn decodes_complete_file_and_verifies_pcm_md5() {
        let decoded = decode_file(&valid_file()).unwrap();
        assert_eq!(decoded.metadata().metadata_blocks(), 1);
        assert_eq!(decoded.frames().len(), 1);
        assert_eq!(decoded.frames()[0].channel(0).unwrap(), &[0; 16]);
        assert_eq!(decoded.samples_per_channel(), 16);
        assert_eq!(decoded.md5_status(), FlacMd5Status::Verified);
    }

    #[test]
    fn validates_seek_table_and_locates_samples_within_decoded_frames() {
        let decoded = decode_file(&file_with_seek_point(0, 0, 16)).unwrap();
        assert_eq!(decoded.frame_stream_offset(0), Some(0));
        let first = decoded.seek_sample(0).unwrap();
        assert_eq!(first.frame_index(), 0);
        assert_eq!(first.sample_offset(), 0);
        assert_eq!(first.frame_sample_start(), 0);
        assert_eq!(first.frame_stream_offset(), 0);
        let last = decoded.seek_sample(15).unwrap();
        assert_eq!(last.frame_index(), 0);
        assert_eq!(last.sample_offset(), 15);
        assert_eq!(decoded.seek_sample(16), None);
        assert_eq!(decoded.frame_stream_offset(1), None);
    }

    #[test]
    fn rejects_seek_points_that_do_not_match_verified_frames() {
        assert_eq!(
            decode_file(&file_with_seek_point(0, 1, 16)).err(),
            Some(FlacFileDecodeError::Seek(FlacSeekIndexError::InvalidFrameOffset))
        );
        assert_eq!(
            decode_file(&file_with_seek_point(1, 0, 16)).err(),
            Some(FlacFileDecodeError::Seek(FlacSeekIndexError::InvalidSampleNumber))
        );
        assert_eq!(
            decode_file(&file_with_seek_point(0, 0, 15)).err(),
            Some(FlacFileDecodeError::Seek(FlacSeekIndexError::InvalidFrameSampleCount))
        );
    }

    #[test]
    fn skips_defined_metadata_blocks_before_audio() {
        let mut file = valid_file();
        file[4] = 0x00; // STREAMINFO is no longer the last metadata block.
        file.splice(42..42, [0x82, 0, 0, 4, b'T', b'E', b'S', b'T']);
        let decoded = decode_file(&file).unwrap();
        assert_eq!(decoded.metadata().metadata_blocks(), 2);
        assert_eq!(decoded.frames().len(), 1);
    }

    #[test]
    fn rejects_missing_audio_and_trailing_garbage() {
        let digest: [u8; 16] = Md5::digest([0u8; 32]).into();
        assert_eq!(
            decode_file(&stream_info(digest)).err(),
            Some(FlacFileDecodeError::Frames(FlacFrameSequenceError::EmptyInput))
        );

        let mut file = valid_file();
        file.push(0x55);
        assert!(matches!(
            decode_file(&file),
            Err(FlacFileDecodeError::Frames(_))
        ));
    }

    #[test]
    fn rejects_pcm_md5_mismatch() {
        let mut file = stream_info([0x5a; 16]);
        file.extend_from_slice(&zero_frame());
        assert!(matches!(
            decode_file(&file),
            Err(FlacFileDecodeError::Md5(FlacMd5Error::Mismatch { .. }))
        ));
    }

    #[test]
    fn rejects_malformed_metadata_before_decoding_audio() {
        assert_eq!(
            decode_file(b"not flac").err(),
            Some(FlacFileDecodeError::Metadata(FlacMetadataError::InvalidMarker))
        );
    }
    /// RFC 9639 Appendix D.1, a complete independently specified FLAC file.
    #[test]
    fn decodes_rfc_9639_appendix_d1_reference_file() {
        let file = [
            0x66, 0x4c, 0x61, 0x43, 0x80, 0x00, 0x00, 0x22,
            0x10, 0x00, 0x10, 0x00, 0x00, 0x00, 0x0f, 0x00,
            0x00, 0x0f, 0x0a, 0xc4, 0x42, 0xf0, 0x00, 0x00,
            0x00, 0x01, 0x3e, 0x84, 0xb4, 0x18, 0x07, 0xdc,
            0x69, 0x03, 0x07, 0x58, 0x6a, 0x3d, 0xad, 0x1a,
            0x2e, 0x0f, 0xff, 0xf8, 0x69, 0x18, 0x00, 0x00,
            0xbf, 0x03, 0x58, 0xfd, 0x03, 0x12, 0x8b, 0xaa,
            0x9a,
        ];

        let decoded = decode_file(&file).unwrap();
        let info = decoded.metadata().stream_info();

        assert_eq!(info.sample_rate(), 44_100);
        assert_eq!(info.channels(), 2);
        assert_eq!(info.bits_per_sample(), 16);
        assert_eq!(info.total_samples(), 1);
        assert_eq!(decoded.frames().len(), 1);
        assert_eq!(decoded.frames()[0].block_size(), 1);
        assert_eq!(decoded.frames()[0].channel(0), Some(&[25_588][..]));
        assert_eq!(decoded.frames()[0].channel(1), Some(&[10_416][..]));
        assert_eq!(decoded.samples_per_channel(), 1);
        assert_eq!(decoded.md5_status(), FlacMd5Status::Verified);
    }

    /// RFC 9639 Appendix D.2: metadata, fixed prediction, Rice residuals,
    /// side-right stereo decorrelation, a short final frame, and STREAMINFO MD5.
    #[test]
    fn decodes_rfc_9639_appendix_d2_reference_file() {
        let file = decode_hex(
            "664c6143 00000022 00100010 00001700 00440ac4 42f00000 \
             0013d5b0 564975e9 8b8d8b93 0422757b 81030300 00120000 \
             00000000 00000000 00000000 00000010 0400003a 20000000 \
             72656665 72656e63 65206c69 62464c41 4320312e 332e3320 \
             32303139 30383034 01000000 0e000000 5449544c 453dd7a9 \
             d79cd795 d79d8100 00060000 00000000fff8 6998000f \
             99120867 01623d14 42998f5d f70d6fe0 0c17caeb 21000ee7 \
             a77a24a1 590c1217 b603097b 784faa9a 33d285e0 70ad5b1b \
             4851b401 0d99d2cd 1a68f1e6 b810fff8 69180102 a402c382 \
             c40bc14a 03ee48dd 03b67c13 30"
        );

        let decoded = decode_file(&file).unwrap();
        let info = decoded.metadata().stream_info();

        assert_eq!(info.sample_rate(), 44_100);
        assert_eq!(info.channels(), 2);
        assert_eq!(info.bits_per_sample(), 16);
        assert_eq!(info.total_samples(), 19);
        assert_eq!(decoded.metadata().metadata_blocks(), 4);
        let seek_points = decoded.metadata().seek_table().unwrap();
        assert_eq!(seek_points.len(), 1);
        assert_eq!(seek_points[0].sample_number(), 0);
        assert_eq!(seek_points[0].stream_offset(), 0);
        assert_eq!(seek_points[0].frame_samples(), 16);
        let (vendor, comments) = decoded.metadata().vorbis_comment().unwrap();
        assert_eq!(vendor, "reference libFLAC 1.3.3 20190804");
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].name(), "TITLE");
        assert_eq!(comments[0].value(), "שלום");
        assert_eq!(decoded.frames().len(), 2);
        assert_eq!(decoded.frames()[0].block_size(), 16);
        assert_eq!(decoded.frames()[1].block_size(), 3);
        assert_eq!(
            decoded.frames()[0].channel(0),
            Some(&[
                10_372, 18_041, 14_942, 17_876, 15_627, 17_899, 16_242, 18_077,
                16_824, 18_263, 17_295, -14_418, -15_201, -14_508, -15_195, -14_818,
            ][..])
        );
        assert_eq!(
            decoded.frames()[0].channel(1),
            Some(&[
                6_070, 10_545, 8_743, 10_449, 9_143, 10_463, 9_502, 10_569,
                9_840, 10_680, 10_113, -8_428, -8_895, -8_476, -8_896, -8_653,
            ][..])
        );
        assert_eq!(
            decoded.frames()[1].channel(0),
            Some(&[-15_486, -15_349, -16_054][..])
        );
        assert_eq!(
            decoded.frames()[1].channel(1),
            Some(&[-9_072, -8_958, -9_410][..])
        );
        assert_eq!(decoded.samples_per_channel(), 19);
        assert_eq!(decoded.md5_status(), FlacMd5Status::Verified);
    }

    /// RFC 9639 Appendix D.3: 8-bit mono LPC order 3, partitioned Rice
    /// residuals, escape-coded residuals, and STREAMINFO MD5.
    #[test]
    fn decodes_rfc_9639_appendix_d3_reference_file() {
        let file = decode_hex(
            "664c6143 80000022 10001000 00001f00 001f07d0 00700000 \
             0018f8f9 e396f5cb cfc6dc80 7f997790 6b32fff8 68020017 \
             e944004f 6f313d10 47d227cb 6d090831 452bdc28 22228057 a3"
        );

        let decoded = decode_file(&file).unwrap();
        let info = decoded.metadata().stream_info();

        assert_eq!(info.sample_rate(), 32_000);
        assert_eq!(info.channels(), 1);
        assert_eq!(info.bits_per_sample(), 8);
        assert_eq!(info.total_samples(), 24);
        assert_eq!(decoded.frames().len(), 1);
        assert_eq!(decoded.frames()[0].block_size(), 24);
        assert_eq!(
            decoded.frames()[0].channel(0),
            Some(&[
                0, 79, 111, 78, 8, -61, -90, -68, -13, 42, 67, 53,
                13, -27, -46, -38, -12, 14, 24, 19, 6, -4, -5, 0,
            ][..])
        );
        assert_eq!(decoded.samples_per_channel(), 24);
        assert_eq!(decoded.md5_status(), FlacMd5Status::Verified);
    }

}
