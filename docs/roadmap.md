# Development roadmap

Udanme is developed in small, testable stages. A stage is complete only after its implementation, documentation, regression tests, and applicable CI checks succeed. Implemented capabilities below describe the current repository state; they are not claims of exhaustive format certification.

## Implemented foundation

- **Core:** bounded immutable media buffers, shared metadata/errors, and rational media timestamps.
- **Audio:** PCM sample formats and RIFF/WAVE PCM I/O.
- **Video:** validated RGB24, RGBA, BGRA, and planar YUV420P frame layouts.
- **Containers:** IVF parsing and writing. VP8/VP9 payloads are retained as opaque frame data.
- **FLAC:** typed metadata parsing; frame-header and subframe parsing; constant, verbatim, fixed-predictor, and LPC sample reconstruction; Rice and escape residual decoding; stereo decorrelation; frame CRC validation; sequential and incremental frame decoding; whole-file and incremental file decoding; PCM MD5 verification; and validated SEEKTABLE sample lookup.
- **FLAC validation:** RFC 9639 conformance vectors, pinned external differential corpus, malformed-file rejection, regression tests for chunk-boundary invariance and terminal error states, and bounded fuzz targets.
- **WAV validation:** Python standard-library differential coverage for PCM 8/16/24/32-bit read/write interoperability.

See [format-specific FLAC documentation](formats/flac.md) for detailed supported behavior, test coverage, and known limitations.

## Next engineering priorities

1. Continue FLAC conformance expansion with independently sourced vectors for variable-block streams, additional channel assignments, higher bit depths, multichannel layouts, and metadata boundary cases.
2. Review and improve audio PCM/WAV edge-case coverage and interoperability.
3. Expand container validation while keeping codec payload interpretation separate.
4. Reassess foundational audio processing (resampling, mixing, and DSP) only after format primitives and their tests are stable.
5. Introduce RTP/RTCP foundations after media primitives are stable and their scope is separately specified.

Each priority should be split into independently reviewable stages with specification references, negative tests, and interoperability checks where an independent oracle exists.

## Deferred scope

FLAC encoding, Opus, VP8/VP9/AV1 decoding, Matroska, image decoding, hardware acceleration, and platform-specific I/O remain deferred until a separate scope and dependency review. Udanme does not depend on FFmpeg or GStreamer.

## Completion criteria

- Public-format requirements are represented in code and documentation.
- Invalid and truncated input is rejected deterministically.
- Boundary, regression, and interoperability tests are present where applicable.
- Clippy, workspace tests, and rustdoc CI pass.
- Fuzzing and external interoperability workflows pass when affected by the change.
