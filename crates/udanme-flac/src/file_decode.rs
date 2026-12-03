//! Whole-file FLAC decoding and STREAMINFO integrity verification.

use crate::{
    decode_frame_sequence, parse_metadata, FlacFrameSequenceError, FlacMd5Error,
    FlacMd5Status, FlacMd5Verifier, FlacMetadata, FlacMetadataError, FlacDecodedFrame,
};

/// A completely decoded FLAC file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacDecodedFile {
    metadata: FlacMetadata,
    frames: Vec<FlacDecodedFrame>,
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
}

impl core::fmt::Display for FlacFileDecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Metadata(error) => write!(f, "FLAC file metadata: {error}"),
            Self::Frames(error) => write!(f, "FLAC file audio frames: {error}"),
            Self::Md5(error) => write!(f, "FLAC file PCM verification: {error}"),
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
    let frames = decode_frame_sequence(&input[audio_offset..], stream_info)
        .map_err(FlacFileDecodeError::Frames)?;

    let mut verifier = FlacMd5Verifier::new(stream_info);
    for frame in &frames {
        verifier.update_frame(frame).map_err(FlacFileDecodeError::Md5)?;
    }
    let samples_per_channel = verifier.samples_per_channel();
    let md5_status = verifier.finish().map_err(FlacFileDecodeError::Md5)?;

    Ok(FlacDecodedFile { metadata, frames, md5_status, samples_per_channel })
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
}
