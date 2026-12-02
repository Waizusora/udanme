//! Validated video frame layouts and pixel formats.

use udanme_core::{MediaBuffer, MediaError};

/// Pixel formats supported by the initial video foundation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PixelFormat {
    /// Packed red, green, blue bytes.
    Rgb24,
    /// Packed red, green, blue, alpha bytes.
    Rgba,
    /// Packed blue, green, red, alpha bytes.
    Bgra,
    /// Planar 8-bit Y, Cb, Cr (4:2:0), with ceil-divided chroma dimensions.
    Yuv420p,
}

/// Width, height, and pixel format of a video frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VideoSpec {
    width: u32,
    height: u32,
    format: PixelFormat,
}

impl VideoSpec {
    /// Creates a video specification with non-zero dimensions.
    pub fn new(width: u32, height: u32, format: PixelFormat) -> Result<Self, VideoError> {
        if width == 0 || height == 0 {
            return Err(VideoError::ZeroDimension);
        }
        Ok(Self { width, height, format })
    }

    /// Returns frame width in pixels.
    #[must_use]
    pub const fn width(self) -> u32 { self.width }

    /// Returns frame height in pixels.
    #[must_use]
    pub const fn height(self) -> u32 { self.height }

    /// Returns the pixel format.
    #[must_use]
    pub const fn format(self) -> PixelFormat { self.format }
}

/// A plane's byte range and row geometry within a frame buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlaneLayout {
    offset: usize,
    row_bytes: usize,
    stride: usize,
    rows: usize,
    len: usize,
}

impl PlaneLayout {
    /// Byte offset of this plane from the start of the frame buffer.
    #[must_use]
    pub const fn offset(self) -> usize { self.offset }
    /// Number of meaningful bytes in each row, excluding padding.
    #[must_use]
    pub const fn row_bytes(self) -> usize { self.row_bytes }
    /// Distance in bytes between consecutive rows.
    #[must_use]
    pub const fn stride(self) -> usize { self.stride }
    /// Number of rows in this plane.
    #[must_use]
    pub const fn rows(self) -> usize { self.rows }
    /// Total allocated bytes occupied by this plane, including final-row padding.
    #[must_use]
    pub const fn len(self) -> usize { self.len }
    /// Whether the plane contains no bytes.
    #[must_use]
    pub const fn is_empty(self) -> bool { self.len == 0 }
}

/// Errors from video specification and frame validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoError {
    /// Width or height is zero.
    ZeroDimension,
    /// A row stride is smaller than the row's meaningful byte count.
    StrideTooSmall {
        /// Zero-based plane index.
        plane: usize,
        /// Minimum number of bytes required for one row.
        minimum: usize,
        /// Supplied row stride in bytes.
        actual: usize,
    },
    /// A packed format supplied unused non-zero plane strides.
    UnexpectedStride {
        /// Zero-based plane index that must have a zero stride.
        plane: usize,
    },
    /// A dimension, stride, offset, or total size overflowed usize.
    SizeOverflow,
    /// The supplied buffer length differs from the computed frame size.
    BufferLengthMismatch {
        /// Total frame size computed from the plane layouts.
        expected: usize,
        /// Actual size of the supplied media buffer.
        actual: usize,
    },
    /// The media buffer rejected the payload.
    Media(MediaError),
}

impl core::fmt::Display for VideoError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ZeroDimension => f.write_str("video dimensions must be non-zero"),
            Self::StrideTooSmall { plane, minimum, actual } =>
                write!(f, "plane {plane} stride {actual} is smaller than {minimum}"),
            Self::UnexpectedStride { plane } => write!(f, "unexpected stride for plane {plane}"),
            Self::SizeOverflow => f.write_str("video frame layout size overflow"),
            Self::BufferLengthMismatch { expected, actual } =>
                write!(f, "frame buffer length {actual} does not match expected {expected}"),
            Self::Media(error) => write!(f, "invalid media buffer: {error}"),
        }
    }
}

impl std::error::Error for VideoError {}

impl From<MediaError> for VideoError {
    fn from(value: MediaError) -> Self { Self::Media(value) }
}

/// A validated frame backed by an immutable, reference-counted media buffer.
#[derive(Clone, Debug)]
pub struct VideoFrame {
    spec: VideoSpec,
    planes: [Option<PlaneLayout>; 3],
    buffer: MediaBuffer,
}

impl VideoFrame {
    /// Validates a frame buffer against the supplied per-plane strides.
    ///
    /// Packed formats use stride 0 and require strides 1 and 2 to be zero.
    /// YUV420P uses all three strides. Each plane occupies stride × rows bytes,
    /// including padding after its final row.
    pub fn new(
        spec: VideoSpec,
        strides: [usize; 3],
        buffer: MediaBuffer,
    ) -> Result<Self, VideoError> {
        let width = usize::try_from(spec.width).map_err(|_| VideoError::SizeOverflow)?;
        let height = usize::try_from(spec.height).map_err(|_| VideoError::SizeOverflow)?;
        let (row_bytes, rows, plane_count) = match spec.format {
            PixelFormat::Rgb24 => ([width.checked_mul(3).ok_or(VideoError::SizeOverflow)?, 0, 0], [height, 0, 0], 1),
            PixelFormat::Rgba | PixelFormat::Bgra => ([width.checked_mul(4).ok_or(VideoError::SizeOverflow)?, 0, 0], [height, 0, 0], 1),
            PixelFormat::Yuv420p => {
                let cw = width.checked_add(1).ok_or(VideoError::SizeOverflow)? / 2;
                let ch = height.checked_add(1).ok_or(VideoError::SizeOverflow)? / 2;
                ([width, cw, cw], [height, ch, ch], 3)
            }
        };
        let mut planes = [None; 3];
        let mut offset = 0_usize;
        for index in 0..3 {
            if index >= plane_count {
                if strides[index] != 0 { return Err(VideoError::UnexpectedStride { plane: index }); }
                continue;
            }
            if strides[index] < row_bytes[index] {
                return Err(VideoError::StrideTooSmall {
                    plane: index, minimum: row_bytes[index], actual: strides[index],
                });
            }
            let len = strides[index].checked_mul(rows[index]).ok_or(VideoError::SizeOverflow)?;
            planes[index] = Some(PlaneLayout {
                offset, row_bytes: row_bytes[index], stride: strides[index], rows: rows[index], len,
            });
            offset = offset.checked_add(len).ok_or(VideoError::SizeOverflow)?;
        }
        if buffer.len() != offset {
            return Err(VideoError::BufferLengthMismatch { expected: offset, actual: buffer.len() });
        }
        Ok(Self { spec, planes, buffer })
    }

    /// Returns the validated frame specification.
    #[must_use]
    pub const fn spec(&self) -> VideoSpec { self.spec }

    /// Returns the layout for a plane, or None when the format has no such plane.
    #[must_use]
    pub const fn plane_layout(&self, index: usize) -> Option<PlaneLayout> {
        if index < 3 { self.planes[index] } else { None }
    }

    /// Returns a plane's complete byte range, including row padding.
    #[must_use]
    pub fn plane(&self, index: usize) -> Option<&[u8]> {
        let layout = self.plane_layout(index)?;
        self.buffer.as_bytes().get(layout.offset..layout.offset + layout.len)
    }

    /// Returns the immutable backing media buffer.
    #[must_use]
    pub const fn buffer(&self) -> &MediaBuffer { &self.buffer }
}

#[cfg(test)]
mod tests {
    use super::{PixelFormat, VideoError, VideoFrame, VideoSpec};
    use udanme_core::MediaBuffer;

    fn buffer(size: usize) -> MediaBuffer {
        MediaBuffer::try_from_vec(vec![0; size]).expect("bounded test buffer")
    }

    #[test]
    fn validates_rgb24_and_row_padding() {
        let spec = VideoSpec::new(2, 2, PixelFormat::Rgb24).unwrap();
        let frame = VideoFrame::new(spec, [8, 0, 0], buffer(16)).unwrap();
        let plane = frame.plane_layout(0).unwrap();
        assert_eq!(plane.row_bytes(), 6);
        assert_eq!(plane.stride(), 8);
        assert_eq!(plane.rows(), 2);
        assert_eq!(frame.plane(0).unwrap().len(), 16);
        assert!(frame.plane(1).is_none());
    }

    #[test]
    fn validates_rgba_and_bgra_packed_sizes() {
        for format in [PixelFormat::Rgba, PixelFormat::Bgra] {
            let spec = VideoSpec::new(3, 2, format).unwrap();
            assert!(VideoFrame::new(spec, [12, 0, 0], buffer(24)).is_ok());
        }
    }

    #[test]
    fn validates_yuv420p_odd_dimensions() {
        let spec = VideoSpec::new(3, 3, PixelFormat::Yuv420p).unwrap();
        let frame = VideoFrame::new(spec, [3, 2, 2], buffer(17)).unwrap();
        assert_eq!(frame.plane_layout(0).unwrap().rows(), 3);
        assert_eq!(frame.plane_layout(1).unwrap().row_bytes(), 2);
        assert_eq!(frame.plane_layout(1).unwrap().rows(), 2);
        assert_eq!(frame.plane(2).unwrap().len(), 4);
    }

    #[test]
    fn rejects_zero_dimensions_and_short_stride() {
        assert_eq!(VideoSpec::new(0, 1, PixelFormat::Rgb24), Err(VideoError::ZeroDimension));
        let spec = VideoSpec::new(2, 2, PixelFormat::Rgb24).unwrap();
        assert!(matches!(
            VideoFrame::new(spec, [5, 0, 0], buffer(10)),
            Err(VideoError::StrideTooSmall { plane: 0, .. })
        ));
    }

    #[test]
    fn rejects_wrong_buffer_length_and_unused_strides() {
        let spec = VideoSpec::new(2, 2, PixelFormat::Rgba).unwrap();
        assert!(matches!(
            VideoFrame::new(spec, [8, 0, 0], buffer(15)),
            Err(VideoError::BufferLengthMismatch { expected: 16, actual: 15 })
        ));
        assert!(matches!(
            VideoFrame::new(spec, [8, 1, 0], buffer(16)),
            Err(VideoError::UnexpectedStride { plane: 1 })
        ));
    }
}
