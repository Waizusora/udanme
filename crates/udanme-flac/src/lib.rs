//! FLAC metadata, frame parsing, and single-frame decoding primitives.
mod frame;
mod frame_crc;
mod frame_decode;
mod file_decode;
mod file_stream;
mod frame_scan;
mod frame_sequence;
mod frame_stream;
mod md5_verify;
mod metadata;
mod residual;
mod seek;
mod subframe;
mod stereo;
pub use frame_crc::{FlacFrameCrcError, verify_frame_crc16};
pub use frame_decode::{FlacDecodedFrame, FlacFrameDecodeError, decode_frame};
pub use file_decode::{FlacDecodedFile, FlacFileDecodeError, decode_file};
pub use file_stream::{FlacFileStreamDecoder, FlacFileStreamError, FlacFileStreamFinish};
pub use seek::{FlacSeekIndexError, FlacSeekPosition};
pub use frame_scan::{FlacFrameHeaderCandidate, scan_frame_header_candidates};
pub use frame_sequence::{FlacFrameSequenceError, decode_frame_sequence};
pub use frame_stream::FlacFrameStreamDecoder;
pub use md5_verify::{FlacMd5Error, FlacMd5Status, FlacMd5Verifier};
pub use frame::{
    FlacBlockingStrategy, FlacChannelAssignment, FlacFrameHeader, FlacFrameHeaderError,
    parse_frame_header,
};
pub use metadata::{FlacCueSheet, FlacCueSheetIndex, FlacCueSheetTrack, FlacMetadata, FlacMetadataBlock, FlacMetadataError, FlacPicture, FlacSeekPoint, FlacStreamInfo, FlacVorbisComment, parse_metadata};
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
