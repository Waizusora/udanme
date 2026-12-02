# Architecture

Udanme is a Rust workspace organized around independently testable media concerns.

## Crate boundaries

| Crate | Responsibility |
| --- | --- |
| `udanme-core` | Immutable bounded media buffers, metadata, errors, and rational timestamps. |
| `udanme-audio` | PCM sample representations/conversions and RIFF/WAVE PCM I/O. |
| `udanme-video` | Validated video pixel formats, plane layouts, and stride calculations. |
| `udanme-container` | Container-level parsing and writing, currently IVF. |
| `udanme-flac` | FLAC metadata, frame-header, subframe-header, and residual-layout parsing foundations. |

## Engineering constraints

- Workspace Rust lint configuration forbids unsafe code.
- Parsers treat all external media as untrusted input.
- Lengths, offsets, arithmetic, dimensions, and format constraints must be validated before access or allocation.
- Container parsing is kept separate from codec payload interpretation.
- Tests should cover valid inputs, truncated inputs, reserved values, boundary conditions, and malformed data.

## Verification

The CI quality job runs:

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

Formatting can be checked locally with `cargo fmt --all -- --check`. It is currently not a CI gate because the existing codebase has formatting drift.
