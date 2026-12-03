//! Verified frame indexing and sample-accurate lookup for decoded FLAC files.
use crate::{FlacDecodedFrame, FlacMetadata};

/// A frame-relative position for an absolute per-channel sample number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlacSeekPosition {
    frame_index: usize,
    sample_offset: usize,
    frame_sample_start: u64,
    frame_stream_offset: u64,
}
impl FlacSeekPosition {
    /// Returns the index into the decoded file's frame list.
    #[must_use] pub const fn frame_index(self) -> usize { self.frame_index }
    /// Returns the sample offset within the selected frame.
    #[must_use] pub const fn sample_offset(self) -> usize { self.sample_offset }
    /// Returns the absolute sample number at the start of the frame.
    #[must_use] pub const fn frame_sample_start(self) -> u64 { self.frame_sample_start }
    /// Returns the byte offset from the first audio frame.
    #[must_use] pub const fn frame_stream_offset(self) -> u64 { self.frame_stream_offset }
}

/// Errors produced while validating SEEKTABLE entries against decoded frames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacSeekIndexError {
    /// A seek point offset does not identify a decoded frame.
    InvalidFrameOffset,
    /// A seek point sample number does not match the referenced frame start.
    InvalidSampleNumber,
    /// A seek point frame sample count does not match the decoded frame.
    InvalidFrameSampleCount,
    /// Decoded frame offsets or cumulative sample positions are inconsistent.
    InvalidFrameIndex,
}
impl core::fmt::Display for FlacSeekIndexError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::InvalidFrameOffset => "SEEKTABLE offset does not identify a decoded frame",
            Self::InvalidSampleNumber => "SEEKTABLE sample number does not match its frame",
            Self::InvalidFrameSampleCount => "SEEKTABLE frame sample count does not match its frame",
            Self::InvalidFrameIndex => "decoded FLAC frame index is inconsistent",
        })
    }
}
impl std::error::Error for FlacSeekIndexError {}

pub(crate) fn build_seek_index(
    metadata: &FlacMetadata,
    frames: &[(usize, FlacDecodedFrame)],
) -> Result<(Vec<u64>, Vec<u64>), FlacSeekIndexError> {
    let mut frame_offsets = Vec::with_capacity(frames.len());
    let mut sample_starts = Vec::with_capacity(frames.len());
    let mut sample_cursor = 0u64;
    let mut previous_offset = None;
    for (offset, frame) in frames {
        let offset = u64::try_from(*offset).map_err(|_| FlacSeekIndexError::InvalidFrameIndex)?;
        if previous_offset.is_some_and(|previous| offset <= previous) || frame.block_size() == 0 {
            return Err(FlacSeekIndexError::InvalidFrameIndex);
        }
        previous_offset = Some(offset);
        frame_offsets.push(offset);
        sample_starts.push(sample_cursor);
        sample_cursor = sample_cursor
            .checked_add(u64::try_from(frame.block_size()).map_err(|_| FlacSeekIndexError::InvalidFrameIndex)?)
            .ok_or(FlacSeekIndexError::InvalidFrameIndex)?;
    }
    if frame_offsets.first() != Some(&0) {
        return Err(FlacSeekIndexError::InvalidFrameIndex);
    }
    if let Some(points) = metadata.seek_table() {
        for point in points.iter().filter(|point| !point.is_placeholder()) {
            let offset = point.stream_offset();
            let frame_index = frame_offsets.binary_search(&offset)
                .map_err(|_| FlacSeekIndexError::InvalidFrameOffset)?;
            if sample_starts[frame_index] != point.sample_number() {
                return Err(FlacSeekIndexError::InvalidSampleNumber);
            }
            if usize::from(point.frame_samples()) != frames[frame_index].1.block_size() {
                return Err(FlacSeekIndexError::InvalidFrameSampleCount);
            }
        }
    }
    Ok((frame_offsets, sample_starts))
}

pub(crate) fn locate_sample(
    frames: &[FlacDecodedFrame],
    frame_offsets: &[u64],
    sample_starts: &[u64],
    sample_number: u64,
) -> Option<FlacSeekPosition> {
    if frames.len() != frame_offsets.len() || frames.len() != sample_starts.len() {
        return None;
    }
    let frame_index = sample_starts.partition_point(|start| *start <= sample_number).checked_sub(1)?;
    let sample_offset = usize::try_from(sample_number.checked_sub(sample_starts[frame_index])?).ok()?;
    if sample_offset >= frames[frame_index].block_size() { return None; }
    Some(FlacSeekPosition {
        frame_index, sample_offset,
        frame_sample_start: sample_starts[frame_index],
        frame_stream_offset: frame_offsets[frame_index],
    })
}
