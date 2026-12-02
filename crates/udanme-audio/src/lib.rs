//! Audio primitives and PCM sample formats for udanme.

mod pcm;
mod spec;
mod wav;

pub use pcm::{PcmBuffer, PcmError, PcmResult, PcmSampleFormat};
pub use spec::AudioSpec;
pub use wav::{WavError, WavReader, WavResult, write_wav};
