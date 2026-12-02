//! Explicit little-endian PCM sample conversion and buffers.

// These casts are deliberate: integer quantization clamps values before
// narrowing, and PCM integer widths are defined by the format.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::manual_is_multiple_of
)]

use udanme_core::MediaBuffer;

/// Errors returned by PCM validation and conversion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcmError {
    /// The sample rate must be greater than zero.
    InvalidSampleRate,
    /// The channel count must be greater than zero.
    InvalidChannelCount,
    /// The provided sample byte slice has an unexpected length.
    InvalidSampleSize {
        /// Required number of bytes.
        expected: usize,
        /// Actual number of bytes.
        actual: usize,
    },
    /// The PCM payload is not an integral number of interleaved frames.
    MisalignedFrameData {
        /// Number of bytes in one frame.
        frame_size: usize,
        /// Actual payload size.
        data_size: usize,
    },
    /// The requested interleaved sample index is outside the payload.
    SampleIndexOutOfBounds {
        /// Requested scalar sample index.
        index: usize,
        /// Number of scalar samples in the payload.
        sample_count: usize,
    },
}

impl core::fmt::Display for PcmError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidSampleRate => f.write_str("sample rate must be greater than zero"),
            Self::InvalidChannelCount => f.write_str("channel count must be greater than zero"),
            Self::InvalidSampleSize { expected, actual } =>
                write!(f, "expected {expected} sample bytes, received {actual}"),
            Self::MisalignedFrameData { frame_size, data_size } =>
                write!(f, "PCM payload size {data_size} is not divisible by frame size {frame_size}"),
            Self::SampleIndexOutOfBounds { index, sample_count } =>
                write!(f, "sample index {index} is outside sample count {sample_count}"),
        }
    }
}

impl std::error::Error for PcmError {}

/// Result type for PCM operations.
pub type PcmResult<T> = core::result::Result<T, PcmError>;

/// Supported little-endian PCM sample representations.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PcmSampleFormat {
    /// Unsigned 8-bit integer PCM, centered at 128.
    U8,
    /// Signed 16-bit little-endian integer PCM.
    I16Le,
    /// Signed packed 24-bit little-endian integer PCM.
    I24Le,
    /// Signed 32-bit little-endian integer PCM.
    I32Le,
    /// IEEE 754 32-bit little-endian floating-point PCM.
    F32Le,
    /// IEEE 754 64-bit little-endian floating-point PCM.
    F64Le,
}

impl PcmSampleFormat {
    /// Returns the storage size of one sample in bytes.
    #[must_use]
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::I16Le => 2,
            Self::I24Le => 3,
            Self::I32Le | Self::F32Le => 4,
            Self::F64Le => 8,
        }
    }

    /// Decodes one sample into a normalized floating-point value.
    ///
    /// Integer formats map to [-1.0, +1.0]. Floating-point formats preserve
    /// IEEE 754 values, including NaN and infinities.
    ///
    /// # Errors
    /// Returns InvalidSampleSize unless bytes contains exactly one sample.
    pub fn decode(self, bytes: &[u8]) -> PcmResult<f64> {
        let expected = self.bytes_per_sample();
        if bytes.len() != expected {
            return Err(PcmError::InvalidSampleSize { expected, actual: bytes.len() });
        }

        let value = match self {
            Self::U8 => {
                let centered = i16::from(bytes[0]) - 128;
                if centered < 0 {
                    f64::from(centered) / 128.0
                } else {
                    f64::from(centered) / 127.0
                }
            }
            Self::I16Le => {
                let raw = i16::from_le_bytes([bytes[0], bytes[1]]);
                normalize_signed(i64::from(raw), 16)
            }
            Self::I24Le => {
                let raw = i32::from(bytes[0]) | (i32::from(bytes[1]) << 8) | (i32::from(bytes[2]) << 16);
                let signed = if raw & 0x0080_0000 != 0 { raw | !0x00ff_ffff } else { raw };
                normalize_signed(i64::from(signed), 24)
            }
            Self::I32Le => {
                let raw = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                normalize_signed(i64::from(raw), 32)
            }
            Self::F32Le => f64::from(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
            Self::F64Le => f64::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7]]),
        };
        Ok(value)
    }

    /// Encodes one normalized floating-point value into a PCM sample.
    ///
    /// Integer formats clamp finite values to [-1.0, +1.0] and quantize to
    /// the nearest integer. NaN maps to silence for integer formats.
    /// Floating-point formats preserve the supplied value.
    ///
    /// # Errors
    /// Returns InvalidSampleSize unless output has exactly one sample's size.
    pub fn encode(self, sample: f64, output: &mut [u8]) -> PcmResult<()> {
        let expected = self.bytes_per_sample();
        if output.len() != expected {
            return Err(PcmError::InvalidSampleSize { expected, actual: output.len() });
        }

        match self {
            Self::U8 => output[0] = quantize_unsigned(sample, 8) as u8,
            Self::I16Le => output.copy_from_slice(&(quantize_signed(sample, 16) as i16).to_le_bytes()),
            Self::I24Le => {
                let bytes = (quantize_signed(sample, 24) as i32).to_le_bytes();
                output.copy_from_slice(&bytes[..3]);
            }
            Self::I32Le => output.copy_from_slice(&(quantize_signed(sample, 32) as i32).to_le_bytes()),
            Self::F32Le => output.copy_from_slice(&(sample as f32).to_le_bytes()),
            Self::F64Le => output.copy_from_slice(&sample.to_le_bytes()),
        }
        Ok(())
    }
}

fn normalize_signed(value: i64, bits: u32) -> f64 {
    let negative_scale = (1_i64 << (bits - 1)) as f64;
    let positive_scale = negative_scale - 1.0;
    if value < 0 { value as f64 / negative_scale } else { value as f64 / positive_scale }
}

fn quantize_signed(sample: f64, bits: u32) -> i64 {
    let negative_scale = (1_i64 << (bits - 1)) as f64;
    let positive_max = negative_scale - 1.0;
    if sample.is_nan() { return 0; }
    let clipped = sample.clamp(-1.0, 1.0);
    if clipped < 0.0 { (clipped * negative_scale).round() as i64 }
    else { (clipped * positive_max).round() as i64 }
}

fn quantize_unsigned(sample: f64, bits: u32) -> u64 {
    let maximum = (1_u64 << bits) - 1;
    if sample.is_nan() { return 1_u64 << (bits - 1); }
    ((sample.clamp(-1.0, 1.0) + 1.0) * (maximum as f64 / 2.0))
        .round().clamp(0.0, maximum as f64) as u64
}

/// A validated interleaved PCM payload.
#[derive(Clone, Debug)]
pub struct PcmBuffer {
    spec: crate::AudioSpec,
    data: MediaBuffer,
}

impl PcmBuffer {
    /// Creates a PCM buffer after validating frame alignment.
    ///
    /// # Errors
    /// Returns MisalignedFrameData if the payload is not a whole number of frames.
    pub fn new(spec: crate::AudioSpec, data: MediaBuffer) -> PcmResult<Self> {
        let frame_size = spec.bytes_per_frame();
        if data.len() % frame_size != 0 {
            return Err(PcmError::MisalignedFrameData { frame_size, data_size: data.len() });
        }
        Ok(Self { spec, data })
    }

    /// Returns the stream specification.
    #[must_use]
    pub const fn spec(&self) -> crate::AudioSpec { self.spec }

    /// Returns the immutable encoded PCM payload.
    #[must_use]
    pub const fn data(&self) -> &MediaBuffer { &self.data }

    /// Returns the number of complete interleaved frames.
    #[must_use]
    pub fn frame_count(&self) -> usize { self.data.len() / self.spec.bytes_per_frame() }

    /// Returns the total number of scalar channel samples.
    #[must_use]
    pub fn sample_count(&self) -> usize { self.frame_count() * self.spec.samples_per_frame() }

    /// Decodes a scalar sample by its interleaved index.
    ///
    /// # Errors
    /// Returns SampleIndexOutOfBounds when index is outside the payload.
    pub fn sample(&self, index: usize) -> PcmResult<f64> {
        if index >= self.sample_count() {
            return Err(PcmError::SampleIndexOutOfBounds { index, sample_count: self.sample_count() });
        }
        let size = self.spec.sample_format().bytes_per_sample();
        let start = index * size;
        self.spec.sample_format().decode(&self.data.as_bytes()[start..start + size])
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)]
    use super::{PcmBuffer, PcmError, PcmSampleFormat};
    use crate::AudioSpec;
    use udanme_core::MediaBuffer;

    #[test]
    fn reports_sample_widths() {
        assert_eq!(PcmSampleFormat::U8.bytes_per_sample(), 1);
        assert_eq!(PcmSampleFormat::I16Le.bytes_per_sample(), 2);
        assert_eq!(PcmSampleFormat::I24Le.bytes_per_sample(), 3);
        assert_eq!(PcmSampleFormat::I32Le.bytes_per_sample(), 4);
        assert_eq!(PcmSampleFormat::F32Le.bytes_per_sample(), 4);
        assert_eq!(PcmSampleFormat::F64Le.bytes_per_sample(), 8);
    }

    #[test]
    fn decodes_signed_24_bit_extremes() {
        assert_eq!(PcmSampleFormat::I24Le.decode(&[0, 0, 0x80]), Ok(-1.0));
        assert_eq!(PcmSampleFormat::I24Le.decode(&[0xff, 0xff, 0x7f]), Ok(1.0));
    }

    #[test]
    fn round_trips_integer_extremes_and_silence() {
        for format in [PcmSampleFormat::U8, PcmSampleFormat::I16Le, PcmSampleFormat::I24Le, PcmSampleFormat::I32Le] {
            for value in [-1.0, 0.0, 1.0] {
                let mut bytes = vec![0; format.bytes_per_sample()];
                format.encode(value, &mut bytes).expect("valid output");
                let decoded = format.decode(&bytes).expect("valid sample");
                assert!((decoded - value).abs() < 1.0e-7, "{format:?}: {value}");
            }
        }
    }

    #[test]
    fn validates_sample_byte_count() {
        assert_eq!(PcmSampleFormat::I16Le.decode(&[0]), Err(PcmError::InvalidSampleSize { expected: 2, actual: 1 }));
    }

    #[test]
    fn validates_interleaved_frame_alignment() {
        let spec = AudioSpec::new(48_000, 2, PcmSampleFormat::I16Le).expect("valid spec");
        let data = MediaBuffer::try_from_vec(vec![0; 3]).expect("valid media buffer");
        assert_eq!(PcmBuffer::new(spec, data).err(), Some(PcmError::MisalignedFrameData { frame_size: 4, data_size: 3 }));
    }

    #[test]
    fn reads_interleaved_samples_and_counts_frames() {
        let spec = AudioSpec::new(48_000, 2, PcmSampleFormat::I16Le).expect("valid spec");
        let data = MediaBuffer::try_from_vec(vec![0, 0, 0xff, 0x7f, 0, 0x80, 0, 0]).expect("valid buffer");
        let pcm = PcmBuffer::new(spec, data).expect("frame-aligned PCM");
        assert_eq!(pcm.frame_count(), 2);
        assert_eq!(pcm.sample_count(), 4);
        assert_eq!(pcm.sample(0), Ok(0.0));
        assert_eq!(pcm.sample(1), Ok(1.0));
        assert_eq!(pcm.sample(2), Ok(-1.0));
    }

    #[test]
    fn float_formats_preserve_nan() {
        let mut bytes = [0; 4];
        PcmSampleFormat::F32Le.encode(f64::NAN, &mut bytes).expect("valid output");
        assert!(PcmSampleFormat::F32Le.decode(&bytes).expect("valid sample").is_nan());
    }
}
