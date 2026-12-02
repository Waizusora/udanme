//! FLAC metadata block parsing and STREAMINFO validation.

/// The mandatory STREAMINFO data describing a FLAC stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlacStreamInfo {
    min_block_size: u16,
    max_block_size: u16,
    min_frame_size: u32,
    max_frame_size: u32,
    sample_rate: u32,
    channels: u8,
    bits_per_sample: u8,
    total_samples: u64,
    md5: [u8; 16],
}

impl FlacStreamInfo {
    /// Returns the minimum block size in samples per channel.
    #[must_use]
    pub const fn min_block_size(self) -> u16 { self.min_block_size }
    /// Returns the maximum block size in samples per channel.
    #[must_use]
    pub const fn max_block_size(self) -> u16 { self.max_block_size }
    /// Returns the minimum frame size in bytes, or zero when unknown.
    #[must_use]
    pub const fn min_frame_size(self) -> u32 { self.min_frame_size }
    /// Returns the maximum frame size in bytes, or zero when unknown.
    #[must_use]
    pub const fn max_frame_size(self) -> u32 { self.max_frame_size }
    /// Returns the sample rate in hertz.
    #[must_use]
    pub const fn sample_rate(self) -> u32 { self.sample_rate }
    /// Returns the number of channels.
    #[must_use]
    pub const fn channels(self) -> u8 { self.channels }
    /// Returns the number of bits per sample.
    #[must_use]
    pub const fn bits_per_sample(self) -> u8 { self.bits_per_sample }
    /// Returns the total number of samples per channel; zero means unknown.
    #[must_use]
    pub const fn total_samples(self) -> u64 { self.total_samples }
    /// Returns the MD5 signature of the decoded audio samples.
    #[must_use]
    pub const fn md5(self) -> [u8; 16] { self.md5 }
}

/// Parsed FLAC metadata summary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacMetadata {
    stream_info: FlacStreamInfo,
    metadata_blocks: usize,
}

impl FlacMetadata {
    /// Returns the mandatory STREAMINFO block.
    #[must_use]
    pub const fn stream_info(&self) -> FlacStreamInfo { self.stream_info }
    /// Returns the number of metadata blocks, including STREAMINFO.
    #[must_use]
    pub const fn metadata_blocks(&self) -> usize { self.metadata_blocks }
}

/// Errors produced while parsing FLAC metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacMetadataError {
    /// The input does not begin with the FLAC marker.
    InvalidMarker,
    /// A metadata header or payload is truncated.
    TruncatedMetadata,
    /// STREAMINFO is missing, misplaced, duplicated, or has the wrong length.
    InvalidStreamInfoBlock,
    /// A reserved metadata block type was encountered.
    ReservedBlockType,
    /// STREAMINFO contains values outside the format constraints.
    InvalidStreamInfo,
}

impl core::fmt::Display for FlacMetadataError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::InvalidMarker => "invalid FLAC marker",
            Self::TruncatedMetadata => "truncated FLAC metadata",
            Self::InvalidStreamInfoBlock => "invalid STREAMINFO block",
            Self::ReservedBlockType => "reserved metadata block type",
            Self::InvalidStreamInfo => "invalid STREAMINFO values",
        })
    }
}

impl std::error::Error for FlacMetadataError {}

/// Parses the FLAC marker and metadata blocks.
///
/// STREAMINFO must be the first and only STREAMINFO block. Other defined
/// metadata blocks are skipped without interpreting their payloads. The
/// returned offset points to the first byte following the metadata section.
///
/// # Errors
/// Returns an error for malformed markers, truncated blocks, reserved block
/// types, or invalid STREAMINFO data.
pub fn parse_metadata(input: &[u8]) -> Result<(FlacMetadata, usize), FlacMetadataError> {
    if input.get(..4) != Some(b"fLaC") {
        return Err(FlacMetadataError::InvalidMarker);
    }

    let mut offset = 4usize;
    let mut count = 0usize;
    let mut last = false;
    let mut stream_info = None;

    while !last {
        let header_end = offset.checked_add(4).ok_or(FlacMetadataError::TruncatedMetadata)?;
        let header = input.get(offset..header_end).ok_or(FlacMetadataError::TruncatedMetadata)?;
        last = header[0] & 0x80 != 0;
        let kind = header[0] & 0x7f;
        if kind == 127 {
            return Err(FlacMetadataError::ReservedBlockType);
        }

        let length = (usize::from(header[1]) << 16)
            | (usize::from(header[2]) << 8)
            | usize::from(header[3]);
        let payload_start = header_end;
        let payload_end = payload_start.checked_add(length)
            .ok_or(FlacMetadataError::TruncatedMetadata)?;
        let payload = input.get(payload_start..payload_end)
            .ok_or(FlacMetadataError::TruncatedMetadata)?;

        if count == 0 && kind != 0 {
            return Err(FlacMetadataError::InvalidStreamInfoBlock);
        }
        if kind == 0 {
            if count != 0 || length != 34 {
                return Err(FlacMetadataError::InvalidStreamInfoBlock);
            }
            stream_info = Some(parse_stream_info(payload)?);
        }

        count += 1;
        offset = payload_end;
    }

    Ok((
        FlacMetadata {
            stream_info: stream_info.ok_or(FlacMetadataError::InvalidStreamInfoBlock)?,
            metadata_blocks: count,
        },
        offset,
    ))
}

fn parse_stream_info(data: &[u8]) -> Result<FlacStreamInfo, FlacMetadataError> {
    if data.len() != 34 {
        return Err(FlacMetadataError::InvalidStreamInfoBlock);
    }

    let min_block_size = u16::from_be_bytes([data[0], data[1]]);
    let max_block_size = u16::from_be_bytes([data[2], data[3]]);
    let min_frame_size = (u32::from(data[4]) << 16)
        | (u32::from(data[5]) << 8)
        | u32::from(data[6]);
    let max_frame_size = (u32::from(data[7]) << 16)
        | (u32::from(data[8]) << 8)
        | u32::from(data[9]);
    let packed = u64::from_be_bytes(data[10..18].try_into().expect("checked STREAMINFO length"));
    let sample_rate = ((packed >> 44) & 0x0f_ffff) as u32;
    let channels = (((packed >> 41) & 0x07) + 1) as u8;
    let bits_per_sample = (((packed >> 36) & 0x1f) + 1) as u8;
    let total_samples = packed & 0x0f_ffff_ffff;

    if min_block_size < 16
        || max_block_size < min_block_size
        || sample_rate == 0
        || sample_rate > 655_350
        || !(4..=32).contains(&bits_per_sample)
        || (min_frame_size != 0 && max_frame_size != 0 && min_frame_size > max_frame_size)
    {
        return Err(FlacMetadataError::InvalidStreamInfo);
    }

    let mut md5 = [0; 16];
    md5.copy_from_slice(&data[18..34]);

    Ok(FlacStreamInfo {
        min_block_size,
        max_block_size,
        min_frame_size,
        max_frame_size,
        sample_rate,
        channels,
        bits_per_sample,
        total_samples,
        md5,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> Vec<u8> {
        let mut bytes = b"fLaC".to_vec();
        bytes.extend_from_slice(&[0x80, 0, 0, 34]);
        let mut data = [0u8; 34];
        data[..2].copy_from_slice(&16u16.to_be_bytes());
        data[2..4].copy_from_slice(&4096u16.to_be_bytes());
        let packed = (48_000u64 << 44) | (1u64 << 41) | (15u64 << 36) | 96_000;
        data[10..18].copy_from_slice(&packed.to_be_bytes());
        bytes.extend_from_slice(&data);
        bytes
    }

    #[test]
    fn parses_streaminfo() {
        let (metadata, offset) = parse_metadata(&file()).unwrap();
        let info = metadata.stream_info();
        assert_eq!(info.sample_rate(), 48_000);
        assert_eq!(info.channels(), 2);
        assert_eq!(info.bits_per_sample(), 16);
        assert_eq!(info.total_samples(), 96_000);
        assert_eq!(offset, 42);
    }

    #[test]
    fn skips_other_metadata() {
        let mut bytes = file();
        // STREAMINFO is mandatory first; a final APPLICATION block follows it.
        bytes[4] = 0;
        bytes.extend_from_slice(&[0x82, 0, 0, 2, 7, 8]);
        let (metadata, offset) = parse_metadata(&bytes).unwrap();
        assert_eq!(metadata.metadata_blocks(), 2);
        assert_eq!(offset, bytes.len());
    }

    #[test]
    fn rejects_invalid_metadata() {
        assert_eq!(parse_metadata(b"fLaC").err(), Some(FlacMetadataError::TruncatedMetadata));
        let mut bytes = file();
        bytes[8..10].copy_from_slice(&0u16.to_be_bytes());
        assert_eq!(parse_metadata(&bytes).err(), Some(FlacMetadataError::InvalidStreamInfo));
    }

    #[test]
    fn rejects_invalid_bits_per_sample() {
        let mut bytes = file();
        let packed = u64::from_be_bytes(bytes[18..26].try_into().unwrap());
        let invalid = (packed & !(0x1f << 36)) | (2u64 << 36);
        bytes[18..26].copy_from_slice(&invalid.to_be_bytes());
        assert_eq!(parse_metadata(&bytes).err(), Some(FlacMetadataError::InvalidStreamInfo));
    }
}
