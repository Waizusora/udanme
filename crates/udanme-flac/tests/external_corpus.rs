//! Opt-in differential tests against the CC0 FLAC decoder testbench and libFLAC CLI.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use udanme_flac::{decode_file, FlacFileStreamDecoder};

const MANIFEST: &str = include_str!("data/flac-testbench-manifest.tsv");

fn corpus_root() -> PathBuf {
    PathBuf::from(
        std::env::var_os("UDANME_FLAC_CORPUS_DIR")
            .expect("UDANME_FLAC_CORPUS_DIR must point to the downloaded pinned corpus"),
    )
}

fn entries() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    MANIFEST.lines().filter_map(|line| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let mut fields = line.splitn(4, '\t');
        let class = fields.next()?;
        let path = fields.next()?;
        let _blob_sha1 = fields.next()?;
        let coverage = fields.next()?;
        Some((class, path, coverage))
    })
}

fn reference_pcm(path: &Path, bits_per_sample: u8) -> Vec<u8> {
    let mut command = Command::new("flac");
    command.args(["--decode", "--stdout", "--silent"]);
    if bits_per_sample % 8 == 0 {
        command.args([
            "--force-raw-format",
            "--endian=little",
            "--sign=signed",
        ]);
    }
    let output = command
        .arg(path)
        .output()
        .expect("the flac reference decoder must be installed");
    assert!(
        output.status.success(),
        "reference flac decoder rejected {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );

    if bits_per_sample % 8 == 0 {
        output.stdout
    } else {
        wave_pcm_data(&output.stdout, bits_per_sample)
    }
}

fn wave_pcm_data(wave: &[u8], expected_bits: u8) -> Vec<u8> {
    assert!(wave.len() >= 12, "reference WAVE output is truncated");
    assert_eq!(&wave[..4], b"RIFF", "reference output is not RIFF");
    assert_eq!(&wave[8..12], b"WAVE", "reference RIFF output is not WAVE");

    let mut offset = 12usize;
    let mut pcm = None;
    let mut container_bits = None;
    let mut format_valid = false;
    while offset + 8 <= wave.len() {
        let chunk_id = &wave[offset..offset + 4];
        let chunk_size = u32::from_le_bytes(
            wave[offset + 4..offset + 8].try_into().expect("four-byte chunk size"),
        ) as usize;
        let start = offset + 8;
        let end = start.checked_add(chunk_size).expect("WAVE chunk end does not overflow");
        assert!(end <= wave.len(), "reference WAVE chunk exceeds output length");

        if chunk_id == b"fmt " {
            assert!(chunk_size >= 16, "reference WAVE fmt chunk is truncated");
            let audio_format = u16::from_le_bytes([wave[start], wave[start + 1]]);
            let bits_in_container = u16::from_le_bytes([wave[start + 14], wave[start + 15]]);
            match audio_format {
                1 => assert_eq!(
                    bits_in_container,
                    u16::from(expected_bits),
                    "reference WAVE PCM bit depth changed"
                ),
                0xfffe => {
                    assert!(chunk_size >= 40, "WAVE extensible fmt chunk is truncated");
                    let valid_bits = u16::from_le_bytes([wave[start + 18], wave[start + 19]]);
                    let pcm_subformat = u16::from_le_bytes([wave[start + 24], wave[start + 25]]);
                    assert_eq!(pcm_subformat, 1, "reference WAVE extensible subformat is not PCM");
                    assert_eq!(
                        valid_bits,
                        u16::from(expected_bits),
                        "reference WAVE valid bit depth changed"
                    );
                    assert_eq!(
                        bits_in_container,
                        u16::from(expected_bits).div_ceil(8) * 8,
                        "reference WAVE container width changed"
                    );
                }
                other => panic!("reference WAVE format {other} is not integer PCM"),
            }
            container_bits = Some(bits_in_container);
            format_valid = true;
        } else if chunk_id == b"data" {
            pcm = Some(wave[start..end].to_vec());
        }

        offset = end.checked_add(chunk_size & 1).expect("WAVE chunk alignment does not overflow");
    }

    assert!(format_valid, "reference WAVE fmt chunk is missing");
    let mut pcm = pcm.expect("reference WAVE data chunk is missing");
    let container_bits = container_bits.expect("reference WAVE container width is missing");
    let shift = container_bits.saturating_sub(u16::from(expected_bits));
    if shift != 0 {
        let bytes_per_sample = usize::from(container_bits).div_ceil(8);
        assert_eq!(pcm.len() % bytes_per_sample, 0, "WAVE PCM data is not sample-aligned");
        for sample_bytes in pcm.chunks_exact_mut(bytes_per_sample) {
            let mut extended = [0u8; 8];
            extended[..bytes_per_sample].copy_from_slice(sample_bytes);
            if sample_bytes[bytes_per_sample - 1] & 0x80 != 0 {
                extended[bytes_per_sample..].fill(0xff);
            }
            let normalized = i64::from_le_bytes(extended) >> shift;
            sample_bytes.copy_from_slice(&normalized.to_le_bytes()[..bytes_per_sample]);
        }
    }
    pcm
}

fn udanme_pcm(decoded: &udanme_flac::FlacDecodedFile) -> Vec<u8> {
    let stream_info = decoded.metadata().stream_info();
    let bytes_per_sample = usize::from(stream_info.bits_per_sample()).div_ceil(8);
    let mut pcm = Vec::new();

    for frame in decoded.frames() {
        for sample_index in 0..frame.block_size() {
            for channel in frame.channels() {
                pcm.extend_from_slice(&channel[sample_index].to_le_bytes()[..bytes_per_sample]);
            }
        }
    }

    pcm
}

#[test]
#[ignore = "requires pinned CC0 corpus and the flac reference decoder"]
fn valid_corpus_matches_reference_pcm_byte_for_byte() {
    let root = corpus_root();
    let mut checked = 0usize;

    for (class, relative, coverage) in entries() {
        if class != "valid" {
            continue;
        }
        let path = root.join(relative);
        let input = fs::read(&path).unwrap_or_else(|error| {
            panic!("cannot read corpus fixture {}: {error}", path.display())
        });
        let decoded = decode_file(&input).unwrap_or_else(|error| {
            panic!("Udanme rejected valid fixture {} ({coverage}): {error}", path.display())
        });
        let actual = udanme_pcm(&decoded);
        let expected = reference_pcm(&path, decoded.metadata().stream_info().bits_per_sample());
        if actual != expected {
            let mismatch = actual.iter().zip(&expected).position(|(left, right)| left != right);
            panic!(
                "PCM mismatch for {} ({coverage}); first differing byte: {:?}; lengths: Udanme={}, reference={}",
                path.display(),
                mismatch,
                actual.len(),
                expected.len()
            );
        }
        assert_eq!(
            decoded.samples_per_channel(),
            decoded.metadata().stream_info().total_samples(),
            "sample count mismatch for {}",
            path.display()
        );
        checked += 1;
    }

    assert!(checked >= 10, "manifest must exercise at least ten valid files");
}

#[test]
#[ignore = "requires pinned CC0 corpus and the flac reference decoder"]
fn incremental_file_stream_matches_whole_file_decoder_for_valid_corpus() {
    let root = corpus_root();
    let mut checked = 0usize;

    for (class, relative, coverage) in entries() {
        if class != "valid" {
            continue;
        }
        let path = root.join(relative);
        let input = fs::read(&path).unwrap_or_else(|error| {
            panic!("cannot read corpus fixture {}: {error}", path.display())
        });
        let expected = decode_file(&input).unwrap_or_else(|error| {
            panic!("whole-file decoder rejected {} ({coverage}): {error}", path.display())
        });
        let mut decoder = FlacFileStreamDecoder::new(16 * 1024 * 1024, 4 * 1024 * 1024)
            .expect("non-zero streaming limits");
        let mut actual_frames = Vec::new();
        let mut offset = 0usize;
        let mut chunk_size = 1usize;

        while offset < input.len() {
            let end = offset.saturating_add(chunk_size).min(input.len());
            let emitted = decoder.push(&input[offset..end]).unwrap_or_else(|error| {
                panic!("incremental decoder rejected {} ({coverage}): {error}", path.display())
            });
            actual_frames.extend(emitted);
            offset = end;
            chunk_size = if chunk_size >= 127 { 1 } else { chunk_size + 1 };
        }

        let finished = decoder.finish().unwrap_or_else(|error| {
            panic!("incremental decoder could not finish {} ({coverage}): {error}", path.display())
        });
        actual_frames.push(finished.final_frame().clone());

        assert_eq!(finished.metadata(), expected.metadata(), "metadata mismatch for {}", path.display());
        assert_eq!(actual_frames, expected.frames(), "frame mismatch for {}", path.display());
        assert_eq!(finished.samples_per_channel(), expected.samples_per_channel());
        assert_eq!(finished.md5_status(), expected.md5_status());
        checked += 1;
    }

    assert!(checked >= 10, "manifest must exercise at least ten valid files");
}

#[test]
#[ignore = "requires pinned CC0 corpus"]
fn faulty_corpus_is_rejected_without_panicking() {
    let root = corpus_root();
    let mut checked = 0usize;

    for (class, relative, coverage) in entries() {
        if class != "invalid" {
            continue;
        }
        let path = root.join(relative);
        let input = fs::read(&path).unwrap_or_else(|error| {
            panic!("cannot read faulty fixture {}: {error}", path.display())
        });
        assert!(
            decode_file(&input).is_err(),
            "Udanme unexpectedly accepted faulty fixture {} ({coverage})",
            path.display()
        );
        checked += 1;
    }

    assert_eq!(checked, 11, "all published faulty fixtures must be tested");
}
