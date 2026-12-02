# udanme

Udanme is a native Rust multimedia framework for working with open media formats and royalty-free media technologies. It is designed as a modular, safe, and testable foundation for audio, video, containers, codecs, and media transport.

The project prioritizes format correctness, defensive parsing, interoperability, and maintainability. It does not require FFmpeg or GStreamer.

## Current implementation

- **Core:** bounded immutable media buffers and rational media timestamps.
- **Audio:** PCM sample formats and RIFF/WAVE PCM reader and writer.
- **Video:** validated RGB24, RGBA, BGRA, and planar YUV420P frame layouts.
- **Containers:** IVF parsing and writing; VP8/VP9 frame payloads remain opaque.
- **FLAC:** metadata, frame-header, subframe-header, and residual-layout parsing foundations. Full sample reconstruction is not implemented.

## Project principles

- Native Rust implementation with `unsafe` forbidden.
- Modular crates and minimal dependencies.
- Public specifications as the basis for format implementations.
- Correctness and validation before optimization.
- Explicit review of patent and licensing considerations for each technology. The MIT license does not grant third-party patent rights.

## Documentation

- [Documentation index](docs/README.md)
- [Architecture and crate boundaries](docs/architecture.md)
- [FLAC implementation status](docs/formats/flac.md)
- [Development roadmap](docs/roadmap.md)
- [Contributing guide](docs/CONTRIBUTING.md)
- [Security policy](docs/SECURITY.md)

## License

Copyright (c) 2026 Udanme Contributors.

Licensed under the [MIT License](LICENSE-MIT).
