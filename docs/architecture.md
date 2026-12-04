# Architecture

Udanme is a Rust workspace organized around independently testable media concerns.

## Crate boundaries

| Crate | Responsibility |
| --- | --- |
| `udanme-core` | Immutable bounded media buffers, shared metadata/errors, and rational timestamps. |
| `udanme-audio` | PCM sample representations/conversions and RIFF/WAVE PCM I/O. |
| `udanme-video` | Validated video pixel formats, plane layouts, and stride calculations. |
| `udanme-container` | Container-level parsing and writing, currently IVF; codec payloads remain opaque. |
| `udanme-flac` | FLAC metadata parsing, frame and subframe decoding, residual and stereo reconstruction, CRC validation, whole-file and incremental decoding, MD5 verification, and validated SEEKTABLE lookup. |

## Engineering constraints

- Workspace Rust lint configuration forbids unsafe code.
- Parsers treat all external media as untrusted input.
- Lengths, offsets, arithmetic, dimensions, and format constraints must be validated before access or allocation.
- Container parsing is kept separate from codec payload interpretation.
- Incremental decoders use explicit caller-configured buffer limits and terminal error states.
- Tests should cover valid inputs, truncated inputs, reserved values, boundary conditions, malformed data, and independent reference behavior.

## Verification

The CI quality job runs:

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

The FLAC implementation also has a pinned external reference-corpus interoperability workflow and bounded cargo-fuzz targets. See [FLAC implementation status](formats/flac.md) for their scope and limitations.

Formatting can be checked locally with `cargo fmt --all -- --check`. It is currently not a CI gate because the existing codebase has formatting drift.
