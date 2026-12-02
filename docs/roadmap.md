# Development roadmap

Udanme is developed in small, testable stages. A stage is complete only after its implementation, documentation, regression tests, and CI quality checks succeed.

## Current foundation

- Core media buffer, metadata, error, and timestamp primitives.
- PCM formats and WAV PCM/IEEE-float I/O.
- Validated RGB/YUV video frame layouts.
- IVF container parsing and writing with opaque VP8/VP9 payloads.
- FLAC metadata, frame-header, subframe-header, and residual-layout parsing foundations.

## Planned direction

1. Complete FLAC residual partition parameter and residual-value parsing.
2. Implement FLAC subframe sample reconstruction and frame-level validation.
3. Add independent interoperability fixtures and malformed-input regression coverage.
4. Continue foundational audio processing (resampling, mixing, and DSP).
5. Introduce RTP/RTCP foundations after the media primitives are stable.

## Deferred scope

Opus, VP8/VP9/AV1 decoding, Matroska, hardware acceleration, and other complex codec/container work remain deferred until a separate scope and dependency review.

## Completion criteria

- Public-format requirements are represented in code and documentation.
- Invalid and truncated input is rejected deterministically.
- Boundary, regression, and interoperability tests are present.
- Clippy, workspace tests, and rustdoc CI pass.
