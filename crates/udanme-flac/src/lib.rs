//! FLAC metadata and frame-header validation; subframe decoding is not included.
mod frame;
mod metadata;
pub use frame::{
    FlacBlockingStrategy, FlacChannelAssignment, FlacFrameHeader, FlacFrameHeaderError,
    parse_frame_header,
};
pub use metadata::{FlacMetadata, FlacMetadataError, FlacStreamInfo, parse_metadata};
