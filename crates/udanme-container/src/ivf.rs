//! IVF (DKIF) container parsing and serialization.
//!
//! This module handles the IVF container envelope only. VP8/VP9 payloads are
//! retained as opaque frame data; no codec parsing or decoding is performed.

use udanme_core::{BufferLimits, MediaBuffer, MediaError};

const IVF_HEADER_SIZE: usize = 32;
const FRAME_HEADER_SIZE: usize = 12;

/// Supported IVF video codec identifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IvfFourcc {
    /// VP8 elementary frame payload ("VP80").
    Vp8,
    /// VP9 elementary frame payload ("VP90").
    Vp9,
}

impl IvfFourcc {
    /// Returns the four-byte IVF codec identifier.
    #[must_use]
    pub const fn as_bytes(self) -> [u8; 4] {
        match self { Self::Vp8 => *b"VP80", Self::Vp9 => *b"VP90" }
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        match bytes {
            b"VP80" => Some(Self::Vp8),
            b"VP90" => Some(Self::Vp9),
            _ => None,
        }
    }
}

/// Errors from IVF parsing and serialization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IvfError {
    /// Input is shorter than a complete IVF file header.
    TruncatedHeader,
    /// The DKIF signature or header version/size is invalid.
    InvalidHeader,
    /// The codec FourCC is not supported by this container crate.
    UnsupportedCodec,
    /// Width, height, rate, or scale is zero.
    InvalidStreamInfo,
    /// A frame header or declared frame payload is truncated.
    TruncatedFrame,
    /// The frame count or payload length cannot be represented.
    SizeOverflow,
    /// The file contains more frames than its declared frame count.
    FrameCountExceeded,
    /// The parsed frame count differs from the declared non-zero count.
    FrameCountMismatch,
    /// A frame payload exceeds the configured buffer limit.
    Media(MediaError),
}

impl core::fmt::Display for IvfError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TruncatedHeader => f.write_str("IVF header is truncated"),
            Self::InvalidHeader => f.write_str("invalid IVF DKIF header"),
            Self::UnsupportedCodec => f.write_str("unsupported IVF codec FourCC"),
            Self::InvalidStreamInfo => f.write_str("invalid IVF stream dimensions or timebase"),
            Self::TruncatedFrame => f.write_str("IVF frame header or payload is truncated"),
            Self::SizeOverflow => f.write_str("IVF size or frame count overflow"),
            Self::FrameCountExceeded => f.write_str("IVF contains more frames than declared"),
            Self::FrameCountMismatch => f.write_str("IVF frame count does not match its header"),
            Self::Media(error) => write!(f, "invalid IVF frame buffer: {error}"),
        }
    }
}

impl std::error::Error for IvfError {}

impl From<MediaError> for IvfError {
    fn from(value: MediaError) -> Self { Self::Media(value) }
}

/// One opaque IVF frame payload and its 64-bit stream timestamp.
#[derive(Clone, Debug)]
pub struct IvfFrame {
    timestamp: u64,
    data: MediaBuffer,
}

impl IvfFrame {
    /// Returns the frame timestamp in IVF timebase ticks.
    #[must_use]
    pub const fn timestamp(&self) -> u64 { self.timestamp }

    /// Returns the immutable encoded frame payload.
    #[must_use]
    pub const fn data(&self) -> &MediaBuffer { &self.data }
}

/// A validated IVF stream and its encoded frames.
#[derive(Clone, Debug)]
pub struct IvfReader {
    codec: IvfFourcc,
    width: u16,
    height: u16,
    rate: u32,
    scale: u32,
    frames: Vec<IvfFrame>,
}

impl IvfReader {
    /// Parses an IVF byte slice, validating every frame boundary and frame count.
    ///
    /// A declared frame count of zero is treated as unspecified. Frame payloads
    /// are copied into bounded immutable buffers and remain codec-opaque.
    ///
    /// # Errors
    /// Returns an error for malformed headers, unsupported FourCCs, truncated
    /// frames, inconsistent frame counts, or payloads exceeding buffer limits.
    pub fn new(input: &[u8]) -> Result<Self, IvfError> {
        if input.len() < IVF_HEADER_SIZE { return Err(IvfError::TruncatedHeader); }
        if &input[0..4] != b"DKIF" || read_u16(input, 4)? != 0
            || usize::from(read_u16(input, 6)?) != IVF_HEADER_SIZE {
            return Err(IvfError::InvalidHeader);
        }
        let codec = IvfFourcc::from_bytes(&input[8..12]).ok_or(IvfError::UnsupportedCodec)?;
        let width = read_u16(input, 12)?;
        let height = read_u16(input, 14)?;
        let rate = read_u32(input, 16)?;
        let scale = read_u32(input, 20)?;
        let declared_count = read_u32(input, 24)?;
        if width == 0 || height == 0 || rate == 0 || scale == 0 {
            return Err(IvfError::InvalidStreamInfo);
        }

        let mut offset = IVF_HEADER_SIZE;
        let mut frames = Vec::new();
        while offset < input.len() {
            if input.len() - offset < FRAME_HEADER_SIZE { return Err(IvfError::TruncatedFrame); }
            if declared_count != 0 && frames.len() >= declared_count as usize {
                return Err(IvfError::FrameCountExceeded);
            }
            let size = usize::try_from(read_u32(input, offset)?).map_err(|_| IvfError::SizeOverflow)?;
            let timestamp = read_u64(input, offset + 4)?;
            let start = offset.checked_add(FRAME_HEADER_SIZE).ok_or(IvfError::SizeOverflow)?;
            let end = start.checked_add(size).ok_or(IvfError::SizeOverflow)?;
            if end > input.len() { return Err(IvfError::TruncatedFrame); }
            let data = MediaBuffer::try_copy_from_slice_with_limits(
                &input[start..end], udanme_core::BufferMetadata::default(),
                BufferLimits::default(),
            )?;
            frames.push(IvfFrame { timestamp, data });
            offset = end;
        }
        if declared_count != 0 && frames.len() != declared_count as usize {
            return Err(IvfError::FrameCountMismatch);
        }
        Ok(Self { codec, width, height, rate, scale, frames })
    }

    /// Returns the stream codec identifier.
    #[must_use]
    pub const fn codec(&self) -> IvfFourcc { self.codec }
    /// Returns coded frame width in pixels.
    #[must_use]
    pub const fn width(&self) -> u16 { self.width }
    /// Returns coded frame height in pixels.
    #[must_use]
    pub const fn height(&self) -> u16 { self.height }
    /// Returns the IVF timebase numerator.
    #[must_use]
    pub const fn rate(&self) -> u32 { self.rate }
    /// Returns the IVF timebase denominator.
    #[must_use]
    pub const fn scale(&self) -> u32 { self.scale }
    /// Returns all validated encoded frames.
    #[must_use]
    pub fn frames(&self) -> &[IvfFrame] { &self.frames }
}

/// An IVF writer that emits a complete file when finalized.
#[derive(Clone, Debug)]
pub struct IvfWriter {
    codec: IvfFourcc,
    width: u16,
    height: u16,
    rate: u32,
    scale: u32,
    frames: Vec<(u64, Vec<u8>)>,
}

impl IvfWriter {
    /// Creates a writer for a non-zero stream geometry and timebase.
    ///
    /// # Errors
    /// Returns InvalidStreamInfo if width, height, rate, or scale is zero.
    pub fn new(codec: IvfFourcc, width: u16, height: u16, rate: u32, scale: u32)
        -> Result<Self, IvfError> {
        if width == 0 || height == 0 || rate == 0 || scale == 0 {
            return Err(IvfError::InvalidStreamInfo);
        }
        Ok(Self { codec, width, height, rate, scale, frames: Vec::new() })
    }

    /// Appends an opaque encoded frame and its IVF timebase timestamp.
    ///
    /// # Errors
    /// Returns SizeOverflow if the frame payload exceeds IVF's 32-bit size field.
    pub fn write_frame(&mut self, timestamp: u64, payload: &[u8]) -> Result<(), IvfError> {
        u32::try_from(payload.len()).map_err(|_| IvfError::SizeOverflow)?;
        self.frames.try_reserve(1).map_err(|_| IvfError::SizeOverflow)?;
        self.frames.push((timestamp, payload.to_vec()));
        Ok(())
    }

    /// Finalizes the file, writing the exact frame count and frame records.
    ///
    /// # Errors
    /// Returns SizeOverflow if the frame count or total output size overflows.
    pub fn finish(self) -> Result<Vec<u8>, IvfError> {
        let count = u32::try_from(self.frames.len()).map_err(|_| IvfError::SizeOverflow)?;
        let total = self.frames.iter().try_fold(IVF_HEADER_SIZE, |sum, (_, data)| {
            sum.checked_add(FRAME_HEADER_SIZE)?.checked_add(data.len())
        }).ok_or(IvfError::SizeOverflow)?;
        let mut out = Vec::new();
        out.try_reserve_exact(total).map_err(|_| IvfError::SizeOverflow)?;
        out.extend_from_slice(b"DKIF");
        push_u16(&mut out, 0);
        push_u16(&mut out, IVF_HEADER_SIZE as u16);
        out.extend_from_slice(&self.codec.as_bytes());
        push_u16(&mut out, self.width);
        push_u16(&mut out, self.height);
        push_u32(&mut out, self.rate);
        push_u32(&mut out, self.scale);
        push_u32(&mut out, count);
        push_u32(&mut out, 0);
        for (timestamp, data) in self.frames {
            push_u32(&mut out, u32::try_from(data.len()).map_err(|_| IvfError::SizeOverflow)?);
            push_u64(&mut out, timestamp);
            out.extend_from_slice(&data);
        }
        Ok(out)
    }
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, IvfError> {
    let bytes = data.get(offset..offset + 2).ok_or(IvfError::TruncatedHeader)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}
fn read_u32(data: &[u8], offset: usize) -> Result<u32, IvfError> {
    let bytes = data.get(offset..offset + 4).ok_or(IvfError::TruncatedHeader)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}
fn read_u64(data: &[u8], offset: usize) -> Result<u64, IvfError> {
    let bytes = data.get(offset..offset + 8).ok_or(IvfError::TruncatedHeader)?;
    Ok(u64::from_le_bytes(bytes.try_into().expect("slice length checked")))
}
fn push_u16(out: &mut Vec<u8>, value: u16) { out.extend_from_slice(&value.to_le_bytes()); }
fn push_u32(out: &mut Vec<u8>, value: u32) { out.extend_from_slice(&value.to_le_bytes()); }
fn push_u64(out: &mut Vec<u8>, value: u64) { out.extend_from_slice(&value.to_le_bytes()); }

#[cfg(test)]
mod tests {
    use super::{IvfError, IvfFourcc, IvfReader, IvfWriter};

    #[test]
    fn round_trips_vp8_and_vp9_opaque_frames() {
        for codec in [IvfFourcc::Vp8, IvfFourcc::Vp9] {
            let mut writer = IvfWriter::new(codec, 640, 360, 30, 1).unwrap();
            writer.write_frame(0, &[1, 2, 3]).unwrap();
            writer.write_frame(7, &[4, 5]).unwrap();
            let bytes = writer.finish().unwrap();
            let reader = IvfReader::new(&bytes).unwrap();
            assert_eq!(reader.codec(), codec);
            assert_eq!((reader.width(), reader.height()), (640, 360));
            assert_eq!((reader.rate(), reader.scale()), (30, 1));
            assert_eq!(reader.frames().len(), 2);
            assert_eq!(reader.frames()[1].timestamp(), 7);
            assert_eq!(reader.frames()[1].data().as_bytes(), &[4, 5]);
        }
    }

    #[test]
    fn rejects_bad_or_truncated_headers() {
        assert_eq!(IvfReader::new(b"DKIF").err(), Some(IvfError::TruncatedHeader));
        let mut bytes = IvfWriter::new(IvfFourcc::Vp8, 1, 1, 1, 1).unwrap().finish().unwrap();
        bytes[0] = b'X';
        assert_eq!(IvfReader::new(&bytes).err(), Some(IvfError::InvalidHeader));
    }

    #[test]
    fn rejects_unsupported_fourcc_and_zero_dimensions() {
        let mut bytes = IvfWriter::new(IvfFourcc::Vp8, 2, 2, 1, 1).unwrap().finish().unwrap();
        bytes[8..12].copy_from_slice(b"AV01");
        assert_eq!(IvfReader::new(&bytes).err(), Some(IvfError::UnsupportedCodec));
        assert_eq!(IvfWriter::new(IvfFourcc::Vp8, 0, 2, 1, 1).err(), Some(IvfError::InvalidStreamInfo));
    }

    #[test]
    fn rejects_truncated_frame_payload_and_count_mismatch() {
        let mut writer = IvfWriter::new(IvfFourcc::Vp8, 2, 2, 1, 1).unwrap();
        writer.write_frame(5, &[1, 2, 3]).unwrap();
        let mut bytes = writer.finish().unwrap();
        bytes.pop();
        assert_eq!(IvfReader::new(&bytes).err(), Some(IvfError::TruncatedFrame));

        let mut bytes = IvfWriter::new(IvfFourcc::Vp8, 2, 2, 1, 1).unwrap().finish().unwrap();
        bytes[24..28].copy_from_slice(&1_u32.to_le_bytes());
        assert_eq!(IvfReader::new(&bytes).err(), Some(IvfError::FrameCountMismatch));
    }

    #[test]
    fn rejects_trailing_partial_frame_header() {
        let mut bytes = IvfWriter::new(IvfFourcc::Vp8, 2, 2, 1, 1).unwrap().finish().unwrap();
        bytes.push(0);
        assert_eq!(IvfReader::new(&bytes).err(), Some(IvfError::TruncatedFrame));
    }
}
