# udanme

A native Rust multimedia framework for royalty-free, open media technologies.

## Project scope

The initial development scope focuses on approachable and intermediate components:

- PCM audio sample formats
- WAV container reading and writing
- RGB and YUV video frame formats
- IVF container reading and writing
- FLAC decoding and encoding
- Audio resampling, mixing, and foundational DSP
- RTP and RTCP transport components

More complex codecs and containers, including Opus, VP8, VP9, AV1, and Matroska, are explicitly deferred to later development phases.

## Design principles

- Native Rust implementation; no mandatory FFmpeg or GStreamer dependency.
- Prefer open specifications and technologies with royalty-free patent policies.
- Keep crates modular and dependencies minimal.
- Prioritize correctness, safe parsing, interoperability, and testability before optimization.
- Use independent implementations as interoperability references, not as copied source code unless their licenses and attribution requirements are explicitly satisfied.

## License

Copyright (c) 2026 Udanme Contributors.

Licensed under either of:

- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Codec and format specifications may have separate patent and implementation-license considerations. The project's MIT license does not grant patent rights belonging to third parties. Each technology must be reviewed before inclusion or release.
