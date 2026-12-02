//! FLAC metadata and frame-header validation; subframe decoding is not included.
mod frame;
mod metadata;
mod subframe;
pub use frame::{
    FlacBlockingStrategy, FlacChannelAssignment, FlacFrameHeader, FlacFrameHeaderError,
    parse_frame_header,
};
pub use metadata::{FlacMetadata, FlacMetadataError, FlacStreamInfo, parse_metadata};
pub use subframe::{
    FlacSubframeHeader, FlacSubframeHeaderError, FlacSubframeType,
    effective_channel_bits, parse_subframe_header,
};
