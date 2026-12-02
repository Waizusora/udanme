//! Audio primitives and PCM sample formats for udanme.

mod pcm;
mod spec;

pub use pcm::{PcmBuffer, PcmError, PcmResult, PcmSampleFormat};
pub use spec::AudioSpec;
