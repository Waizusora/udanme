//! Differential tests against PCM WAVE files generated and checked by Python's standard library.

use std::{env, fs, path::PathBuf};

use udanme_audio::{AudioSpec, PcmBuffer, PcmSampleFormat, WavReader, write_wav};
use udanme_core::MediaBuffer;

fn corpus_dir() -> Option<PathBuf> {
    env::var_os("UDANME_WAV_INTEROP_DIR").map(PathBuf::from)
}

#[test]
fn python_wave_pcm_corpus_decodes_and_rust_output_is_exported() {
    let Some(root) = corpus_dir() else {
        eprintln!("skipping external WAV differential test: UDANME_WAV_INTEROP_DIR is not set");
        return;
    };
    let formats = [
        (1_u16, PcmSampleFormat::U8),
        (2, PcmSampleFormat::I16Le),
        (3, PcmSampleFormat::I24Le),
        (4, PcmSampleFormat::I32Le),
    ];

    for (width, format) in formats {
        let stem = format!("pcm{width}");
        let wav = fs::read(root.join(format!("{stem}-python.wav"))).expect("Python WAVE fixture");
        let expected = fs::read(root.join(format!("{stem}.pcm"))).expect("raw PCM reference");
        let decoded = WavReader::new(&wav).expect("decode Python-generated PCM WAVE");
        assert_eq!(decoded.pcm().spec().sample_rate(), 48_000);
        assert_eq!(decoded.pcm().spec().channels(), 2);
        assert_eq!(decoded.pcm().spec().sample_format(), format);
        assert_eq!(decoded.pcm().data().as_bytes(), expected);

        let spec = AudioSpec::new(48_000, 2, format).expect("valid PCM specification");
        let pcm = PcmBuffer::new(
            spec,
            MediaBuffer::try_from_vec(expected).expect("bounded PCM buffer"),
        ).expect("frame-aligned PCM");
        let encoded = write_wav(&pcm).expect("encode PCM WAVE");
        fs::write(root.join(format!("{stem}-rust.wav")), encoded).expect("write Rust WAVE output");
    }
}
