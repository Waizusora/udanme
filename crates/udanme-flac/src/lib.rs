//! FLAC metadata, frame-header, subframe-header, and residual decoding primitives.
mod frame;
mod frame_crc;
mod metadata;
mod residual;
mod subframe;
mod stereo;
pub use frame_crc::{FlacFrameCrcError, verify_frame_crc16};
pub use frame::{
    FlacBlockingStrategy, FlacChannelAssignment, FlacFrameHeader, FlacFrameHeaderError,
    parse_frame_header,
};
pub use metadata::{FlacMetadata, FlacMetadataError, FlacStreamInfo, parse_metadata};
pub use residual::{
    FlacResidualCodingMethod, FlacResidualHeader, FlacResidualHeaderError,
    FlacResidualPartition, FlacResidualPartitionError, parse_residual_header,
    parse_residual_partition,
};
pub use subframe::{
    FlacSubframeHeader, FlacSubframeHeaderError, FlacSubframeType,
    FlacSubframeDecodeError, FlacSubframeSamples, decode_constant_or_verbatim_subframe,
    decode_fixed_subframe, decode_lpc_subframe,
    effective_channel_bits, parse_subframe_header,
};
pub use stereo::{FlacStereoDecodeError, FlacStereoSamples, reconstruct_stereo};
