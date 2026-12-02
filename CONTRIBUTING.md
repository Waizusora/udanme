# Contributing to udanme

## Development principles

- Implement from public specifications and document the exact specification revision used.
- Do not copy reference implementation code unless its license is compatible and all notices are preserved.
- Keep unsafe Rust forbidden by default. Any future exception requires a documented safety rationale and focused review.
- Add unit, integration, malformed-input, and interoperability tests for parsers and codecs.
- Keep format, codec, transport, and platform concerns in separate crates.

## Before submitting changes

Run:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo doc --workspace --no-deps
```

## Scope control

The initial roadmap is limited to PCM, WAV, RGB/YUV frame formats, IVF, FLAC, foundational audio processing, RTP, and RTCP. Complex codecs and containers are deferred until a separate roadmap decision.
