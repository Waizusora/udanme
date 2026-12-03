//! Opt-in differential tests against the CC0 FLAC decoder testbench and libFLAC CLI.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use udanme_flac::decode_file;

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

fn reference_pcm(path: &Path) -> Vec<u8> {
    let output = Command::new("flac")
        .args([
            "--decode",
            "--stdout",
            "--force-raw-format",
            "--endian=little",
            "--sign=signed",
            "--silent",
        ])
        .arg(path)
        .output()
        .expect("the flac reference decoder must be installed");
    assert!(
        output.status.success(),
        "reference flac decoder rejected {}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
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
        let expected = reference_pcm(&path);
        assert_eq!(actual, expected, "PCM mismatch for {} ({coverage})", path.display());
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
