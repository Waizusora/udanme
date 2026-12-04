//! RIFF/WAVE PCM container parsing and serialization.

use udanme_core::{MediaBuffer, MediaError};

use crate::{AudioSpec, PcmBuffer, PcmError, PcmSampleFormat};

/// Errors returned while reading or writing RIFF/WAVE files.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WavError {
    /// The input does not contain a valid RIFF/WAVE header.
    InvalidHeader,
    /// The RIFF size extends beyond the supplied input.
    TruncatedContainer,
    /// A chunk header or payload is truncated.
    TruncatedChunk,
    /// The file contains duplicate format or data chunks.
    DuplicateChunk,
    /// The format chunk is missing.
    MissingFormat,
    /// The data chunk is missing.
    MissingData,
    /// The format encoding is not supported.
    UnsupportedEncoding(u16),
    /// The sample width is not supported for the selected encoding.
    UnsupportedBitDepth {
        /// WAVE format tag.
        encoding: u16,
        /// Declared bits per sample.
        bits_per_sample: u16,
    },
    /// The format chunk contains inconsistent values.
    InvalidFormat,
    /// The data length is not a whole number of audio frames.
    MisalignedData,
    /// A container or chunk size cannot be represented by RIFF's 32-bit fields.
    SizeOverflow,
    /// A PCM validation or conversion error occurred.
    Pcm(PcmError),
    /// The media buffer rejected the payload.
    Media(MediaError),
}

impl core::fmt::Display for WavError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidHeader => f.write_str("invalid RIFF/WAVE header"),
            Self::TruncatedContainer => f.write_str("RIFF container is truncated"),
            Self::TruncatedChunk => f.write_str("RIFF chunk is truncated"),
            Self::DuplicateChunk => f.write_str("duplicate fmt or data chunk"),
            Self::MissingFormat => f.write_str("WAVE fmt chunk is missing"),
            Self::MissingData => f.write_str("WAVE data chunk is missing"),
            Self::UnsupportedEncoding(v) => write!(f, "unsupported WAVE encoding {v}"),
            Self::UnsupportedBitDepth { encoding, bits_per_sample } =>
                write!(f, "unsupported bit depth {bits_per_sample} for WAVE encoding {encoding}"),
            Self::InvalidFormat => f.write_str("inconsistent WAVE format fields"),
            Self::MisalignedData => f.write_str("WAVE data is not aligned to complete frames"),
            Self::SizeOverflow => f.write_str("WAVE size exceeds RIFF limits"),
            Self::Pcm(error) => write!(f, "invalid PCM data: {error}"),
            Self::Media(error) => write!(f, "invalid media buffer: {error}"),
        }
    }
}

impl std::error::Error for WavError {}

impl From<PcmError> for WavError {
    fn from(value: PcmError) -> Self { Self::Pcm(value) }
}

impl From<MediaError> for WavError {
    fn from(value: MediaError) -> Self { Self::Media(value) }
}

/// Result type for WAVE container operations.
pub type WavResult<T> = core::result::Result<T, WavError>;

/// A parsed WAVE file containing interleaved PCM audio.
#[derive(Clone, Debug)]
pub struct WavReader {
    pcm: PcmBuffer,
}

impl WavReader {
    /// Parses a RIFF/WAVE byte slice, accepting unknown chunks and either fmt/data order.
    ///
    /// PCM integer (8/16/24/32-bit) and IEEE float (32/64-bit) encodings are supported.
    /// The declared RIFF boundary is authoritative; bytes after it are ignored.
    ///
    /// # Errors
    /// Returns an error for malformed, truncated, unsupported, or misaligned files.
    pub fn new(input: &[u8]) -> WavResult<Self> {
        if input.len() < 12 || &input[0..4] != b"RIFF" || &input[8..12] != b"WAVE" {
            return Err(WavError::InvalidHeader);
        }
        let riff_size = read_u32(input, 4)? as usize;
        let end = 8_usize.checked_add(riff_size).ok_or(WavError::SizeOverflow)?;
        if riff_size < 4 || end > input.len() { return Err(WavError::TruncatedContainer); }

        let mut offset = 12_usize;
        let mut format = None;
        let mut payload = None;
        while offset < end {
            if end - offset < 8 { return Err(WavError::TruncatedChunk); }
            let id = &input[offset..offset + 4];
            let size = read_u32(input, offset + 4)? as usize;
            let start = offset + 8;
            let chunk_end = start.checked_add(size).ok_or(WavError::SizeOverflow)?;
            if chunk_end > end { return Err(WavError::TruncatedChunk); }
            match id {
                b"fmt " => {
                    if format.is_some() { return Err(WavError::DuplicateChunk); }
                    format = Some(parse_format(&input[start..chunk_end])?);
                }
                b"data" => {
                    if payload.is_some() { return Err(WavError::DuplicateChunk); }
                    payload = Some(&input[start..chunk_end]);
                }
                _ => {}
            }
            let padded_end = chunk_end.checked_add(size & 1).ok_or(WavError::SizeOverflow)?;
            if padded_end > end { return Err(WavError::TruncatedChunk); }
            offset = padded_end;
        }

        let spec = format.ok_or(WavError::MissingFormat)?;
        let data = payload.ok_or(WavError::MissingData)?;
        if data.len() % spec.bytes_per_frame() != 0 { return Err(WavError::MisalignedData); }
        let buffer = MediaBuffer::try_copy_from_slice(data)?;
        let pcm = PcmBuffer::new(spec, buffer)?;
        Ok(Self { pcm })
    }

    /// Returns the validated interleaved PCM payload.
    #[must_use]
    pub const fn pcm(&self) -> &PcmBuffer { &self.pcm }

    /// Consumes the reader and returns its PCM payload.
    #[must_use]
    pub fn into_pcm(self) -> PcmBuffer { self.pcm }
}

/// Serializes a PCM buffer into a canonical 44-byte-header RIFF/WAVE file.
///
/// # Errors
/// Returns an error if a RIFF size field would overflow.
pub fn write_wav(pcm: &PcmBuffer) -> WavResult<Vec<u8>> {
    let spec = pcm.spec();
    let data = pcm.data().as_bytes();
    let channels = spec.channels();
    let bits = u16::try_from(spec.sample_format().bytes_per_sample() * 8)
        .map_err(|_| WavError::SizeOverflow)?;
    let block_align = u16::try_from(spec.bytes_per_frame()).map_err(|_| WavError::SizeOverflow)?;
    let byte_rate = spec.checked_byte_rate().and_then(|v| u32::try_from(v).ok())
        .ok_or(WavError::SizeOverflow)?;
    let data_size = u32::try_from(data.len()).map_err(|_| WavError::SizeOverflow)?;
    let riff_size = 36_u32.checked_add(data_size).and_then(|v| v.checked_add(data_size & 1))
        .ok_or(WavError::SizeOverflow)?;
    let encoding = match spec.sample_format() {
        PcmSampleFormat::F32Le | PcmSampleFormat::F64Le => 3_u16,
        _ => 1_u16,
    };

    let output_capacity = usize::try_from(riff_size)
        .ok()
        .and_then(|size| size.checked_add(8))
        .ok_or(WavError::SizeOverflow)?;
    let mut output = Vec::with_capacity(output_capacity);
    output.extend_from_slice(b"RIFF");
    push_u32(&mut output, riff_size);
    output.extend_from_slice(b"WAVEfmt ");
    push_u32(&mut output, 16);
    push_u16(&mut output, encoding);
    push_u16(&mut output, channels);
    push_u32(&mut output, spec.sample_rate());
    push_u32(&mut output, byte_rate);
    push_u16(&mut output, block_align);
    push_u16(&mut output, bits);
    output.extend_from_slice(b"data");
    push_u32(&mut output, data_size);
    output.extend_from_slice(data);
    if data.len() & 1 != 0 { output.push(0); }
    Ok(output)
}

fn parse_format(bytes: &[u8]) -> WavResult<AudioSpec> {
    if bytes.len() < 16 { return Err(WavError::InvalidFormat); }
    // WAVEFORMAT (16-byte PCM layout) is valid without an extension.
    // WAVEFORMATEX carries cbSize at byte 16; reject partial or inconsistent
    // extension declarations instead of silently accepting malformed fmt chunks.
    if bytes.len() == 17 {
        return Err(WavError::InvalidFormat);
    }
    if bytes.len() >= 18 {
        let extension_size = usize::from(read_u16(bytes, 16)?);
        if 18_usize.checked_add(extension_size) != Some(bytes.len()) {
            return Err(WavError::InvalidFormat);
        }
    }

    let encoding = read_u16(bytes, 0)?;
    let channels = read_u16(bytes, 2)?;
    let sample_rate = read_u32(bytes, 4)?;
    let byte_rate = read_u32(bytes, 8)?;
    let block_align = read_u16(bytes, 12)?;
    let bits = read_u16(bytes, 14)?;
    let sample_format = match (encoding, bits) {
        (1, 8) => PcmSampleFormat::U8,
        (1, 16) => PcmSampleFormat::I16Le,
        (1, 24) => PcmSampleFormat::I24Le,
        (1, 32) => PcmSampleFormat::I32Le,
        (3, 32) => PcmSampleFormat::F32Le,
        (3, 64) => PcmSampleFormat::F64Le,
        (1 | 3, _) => return Err(WavError::UnsupportedBitDepth { encoding, bits_per_sample: bits }),
        _ => return Err(WavError::UnsupportedEncoding(encoding)),
    };
    let spec = AudioSpec::new(sample_rate, channels, sample_format).map_err(WavError::Pcm)?;
    let expected_align = u16::try_from(spec.bytes_per_frame()).map_err(|_| WavError::InvalidFormat)?;
    let expected_rate = spec.checked_byte_rate().and_then(|v| u32::try_from(v).ok())
        .ok_or(WavError::InvalidFormat)?;
    if block_align != expected_align || byte_rate != expected_rate { return Err(WavError::InvalidFormat); }
    Ok(spec)
}

fn read_u16(bytes: &[u8], offset: usize) -> WavResult<u16> {
    let slice = bytes.get(offset..offset + 2).ok_or(WavError::TruncatedChunk)?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> WavResult<u32> {
    let slice = bytes.get(offset..offset + 4).ok_or(WavError::TruncatedChunk)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn push_u16(out: &mut Vec<u8>, value: u16) { out.extend_from_slice(&value.to_le_bytes()); }
fn push_u32(out: &mut Vec<u8>, value: u32) { out.extend_from_slice(&value.to_le_bytes()); }

#[cfg(test)]
mod tests {
    use super::{WavError, WavReader, write_wav};
    use crate::{AudioSpec, PcmBuffer, PcmSampleFormat};
    use udanme_core::MediaBuffer;

    fn sample_pcm() -> PcmBuffer {
        let spec = AudioSpec::new(48_000, 2, PcmSampleFormat::I16Le).unwrap();
        let bytes = vec![0, 0, 0xff, 0x7f, 0, 0x80, 0, 0];
        PcmBuffer::new(spec, MediaBuffer::try_from_vec(bytes).unwrap()).unwrap()
    }

    #[test]
    fn round_trips_pcm_wave() {
        let encoded = write_wav(&sample_pcm()).unwrap();
        let decoded = WavReader::new(&encoded).unwrap();
        assert_eq!(decoded.pcm().spec(), sample_pcm().spec());
        assert_eq!(decoded.pcm().data().as_bytes(), sample_pcm().data().as_bytes());
    }

    #[test]
    fn rejects_invalid_header_and_truncated_container() {
        assert_eq!(WavReader::new(b"not a wave file").err(), Some(WavError::InvalidHeader));
        let mut bytes = write_wav(&sample_pcm()).unwrap();
        bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(WavReader::new(&bytes).err(), Some(WavError::TruncatedContainer));
    }

    #[test]
    fn rejects_misaligned_data() {
        let mut bytes = write_wav(&sample_pcm()).unwrap();
        let data_size_offset = 40;
        bytes[data_size_offset..data_size_offset + 4].copy_from_slice(&7_u32.to_le_bytes());
        assert_eq!(WavReader::new(&bytes).err(), Some(WavError::MisalignedData));
    }

    #[test]
    fn accepts_unknown_odd_sized_chunks() {
        let mut bytes = write_wav(&sample_pcm()).unwrap();
        let chunk = [b'J', b'U', b'N', b'K', 1, 0, 0, 0, b'x', 0];
        bytes.splice(12..12, chunk);
        let riff_size = (bytes.len() - 8) as u32;
        bytes[4..8].copy_from_slice(&riff_size.to_le_bytes());
        assert!(WavReader::new(&bytes).is_ok());
    }

    #[test]
    fn accepts_wavformatex_with_empty_extension() {
        let encoded = write_wav(&sample_pcm()).unwrap();
        let mut extended = Vec::with_capacity(encoded.len() + 2);
        extended.extend_from_slice(&encoded[..36]);
        extended.extend_from_slice(&[0, 0]); // cbSize = 0
        extended.extend_from_slice(&encoded[36..]);
        extended[16..20].copy_from_slice(&18_u32.to_le_bytes());
        let riff_size = u32::try_from(extended.len() - 8).unwrap();
        extended[4..8].copy_from_slice(&riff_size.to_le_bytes());

        assert!(WavReader::new(&extended).is_ok());
    }

    #[test]
    fn rejects_partial_or_inconsistent_wavformatex_extension() {
        let encoded = write_wav(&sample_pcm()).unwrap();

        let mut partial = Vec::with_capacity(encoded.len() + 1);
        partial.extend_from_slice(&encoded[..36]);
        partial.push(0);
        partial.extend_from_slice(&encoded[36..]);
        partial[16..20].copy_from_slice(&17_u32.to_le_bytes());
        let riff_size = u32::try_from(partial.len() - 8).unwrap();
        partial[4..8].copy_from_slice(&riff_size.to_le_bytes());
        assert_eq!(WavReader::new(&partial).err(), Some(WavError::InvalidFormat));

        let mut inconsistent = Vec::with_capacity(encoded.len() + 2);
        inconsistent.extend_from_slice(&encoded[..36]);
        inconsistent.extend_from_slice(&[2, 0]); // declares two extension bytes
        inconsistent.extend_from_slice(&encoded[36..]);
        inconsistent[16..20].copy_from_slice(&18_u32.to_le_bytes());
        let riff_size = u32::try_from(inconsistent.len() - 8).unwrap();
        inconsistent[4..8].copy_from_slice(&riff_size.to_le_bytes());
        assert_eq!(WavReader::new(&inconsistent).err(), Some(WavError::InvalidFormat));
    }

    #[test]
    fn rejects_corrupt_format_alignment() {
        let mut bytes = write_wav(&sample_pcm()).unwrap();
        bytes[32..34].copy_from_slice(&2_u16.to_le_bytes());
        assert_eq!(WavReader::new(&bytes).err(), Some(WavError::InvalidFormat));
    }

    #[test]
    fn accepts_data_before_format_and_ignores_bytes_after_riff_boundary() {
        let encoded = write_wav(&sample_pcm()).unwrap();
        let mut reordered = Vec::with_capacity(encoded.len() + 3);
        reordered.extend_from_slice(&encoded[..12]);
        reordered.extend_from_slice(&encoded[36..]);
        reordered.extend_from_slice(&encoded[12..36]);
        let riff_size = u32::try_from(reordered.len() - 8).unwrap();
        reordered[4..8].copy_from_slice(&riff_size.to_le_bytes());
        reordered.extend_from_slice(b"tail");

        let decoded = WavReader::new(&reordered).unwrap();
        assert_eq!(decoded.pcm().data().as_bytes(), sample_pcm().data().as_bytes());
    }

    #[test]
    fn writes_and_reads_odd_sized_mono_u8_payload_with_riff_padding() {
        let spec = AudioSpec::new(44_100, 1, PcmSampleFormat::U8).unwrap();
        let pcm = PcmBuffer::new(
            spec,
            MediaBuffer::try_from_vec(vec![128]).unwrap(),
        ).unwrap();

        let encoded = write_wav(&pcm).unwrap();
        assert_eq!(u32::from_le_bytes(encoded[4..8].try_into().unwrap()), 38);
        assert_eq!(u32::from_le_bytes(encoded[40..44].try_into().unwrap()), 1);
        assert_eq!(encoded.len(), 46);
        assert_eq!(encoded[45], 0);

        let decoded = WavReader::new(&encoded).unwrap();
        assert_eq!(decoded.pcm().data().as_bytes(), &[128]);
    }

    #[test]
    fn rejects_odd_sized_chunk_without_required_padding() {
        let encoded = write_wav(&sample_pcm()).unwrap();
        let mut malformed = Vec::with_capacity(encoded.len() + 9);
        malformed.extend_from_slice(&encoded[..12]);
        malformed.extend_from_slice(b"JUNK");
        malformed.extend_from_slice(&1_u32.to_le_bytes());
        malformed.push(b'x');
        malformed.extend_from_slice(&encoded[12..]);
        let riff_size = u32::try_from(malformed.len() - 8).unwrap();
        malformed[4..8].copy_from_slice(&riff_size.to_le_bytes());

        assert_eq!(WavReader::new(&malformed).err(), Some(WavError::TruncatedChunk));
    }

    #[test]
    fn rejects_duplicate_data_chunks() {
        let encoded = write_wav(&sample_pcm()).unwrap();
        let mut malformed = encoded.clone();
        malformed.extend_from_slice(&encoded[36..]);
        let riff_size = u32::try_from(malformed.len() - 8).unwrap();
        malformed[4..8].copy_from_slice(&riff_size.to_le_bytes());

        assert_eq!(WavReader::new(&malformed).err(), Some(WavError::DuplicateChunk));
    }

    #[test]
    fn rejects_chunk_payload_crossing_riff_boundary_even_with_trailing_bytes() {
        let encoded = write_wav(&sample_pcm()).unwrap();
        let mut malformed = encoded.clone();
        // Declare a data payload one byte longer than the RIFF boundary.
        malformed[40..44].copy_from_slice(&9_u32.to_le_bytes());
        malformed.extend_from_slice(b"outside");
        assert_eq!(WavReader::new(&malformed).err(), Some(WavError::TruncatedChunk));
    }

    #[test]
    fn rejects_truncated_format_chunk_payload() {
        let mut malformed = write_wav(&sample_pcm()).unwrap();
        // Keep the RIFF container length intact, but shorten fmt payload below
        // the mandatory 16-byte WAVEFORMAT structure.
        malformed[16..20].copy_from_slice(&15_u32.to_le_bytes());
        let riff_size = u32::try_from(malformed.len() - 8).unwrap();
        malformed[4..8].copy_from_slice(&riff_size.to_le_bytes());

        assert_eq!(WavReader::new(&malformed).err(), Some(WavError::InvalidFormat));
    }

    #[test]
    fn rejects_riff_form_without_wave_type_bytes() {
        let malformed = *b"RIFF\\x04\\x00\\x00\\x00";
        assert_eq!(WavReader::new(&malformed).err(), Some(WavError::InvalidHeader));
    }

    #[test]
    fn rejects_partial_chunk_header_at_riff_boundary() {
        let mut malformed = write_wav(&sample_pcm()).unwrap();
        malformed.extend_from_slice(b"JUNK");
        let riff_size = u32::try_from(malformed.len() - 8).unwrap();
        malformed[4..8].copy_from_slice(&riff_size.to_le_bytes());

        assert_eq!(WavReader::new(&malformed).err(), Some(WavError::TruncatedChunk));
    }
}
