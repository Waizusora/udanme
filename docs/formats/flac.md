# FLAC implementation status

This document describes the current scope of `udanme-flac`. It implements metadata parsing, frame decoding, bounded incremental frame processing, PCM MD5 verification, and a whole-file FLAC decoding convenience API. FLAC encoding is not implemented.

## Implemented

1. **Metadata and STREAMINFO**
   - Validates the `fLaC` marker and metadata block boundaries.
   - Requires STREAMINFO to be the first and only STREAMINFO block, with its mandated 34-byte payload.
   - Validates block sizes (including the 16- and 65,535-sample boundaries), the full 20-bit STREAMINFO sample-rate range (0–1,048,575 Hz), channel count (1–8), bit depth (4–32), and known frame-size bounds. Zero frame-size fields mean unknown. A zero sample rate is permitted for non-audio representations as specified by RFC 9639; frame-header decoding still requires a non-zero audio sample rate.
   - Parses PADDING (zero-fill), APPLICATION (four-byte ID), SEEKTABLE (18-byte entries and ordering), and VORBIS_COMMENT (UTF-8 vendor/fields).
   - Parses CUESHEET catalog numbers, CD-DA lead-in, tracks, ISRCs, flags, reserved bytes, and ordered index points.
   - Parses PICTURE type, RFC 2046 media type or URI marker, UTF-8 description, informational dimensions, and image/URI payload; rejects malformed media types and duplicate singleton icon types.
   - Parses and validates `WAVEFORMATEXTENSIBLE_CHANNEL_MASK` as a case-insensitive hexadecimal Vorbis comment field and exposes it through `FlacMetadata::channel_mask()`.
   - Enforces unique SEEKTABLE and VORBIS_COMMENT blocks while allowing multiple PADDING and APPLICATION blocks.

2. **Frame headers**
   - Parses blocking strategy, coded frame/sample number, block size, sample rate, channel assignment, and sample size.
   - Validates the header CRC-8 and compatibility with STREAMINFO.
   - Preserves the three stereo decorrelation assignments.

3. **Frame-header candidate scanning**
   - Scans arbitrary byte slices for the FLAC sync prefix.
   - Validates candidate headers, CRC-8, and STREAMINFO compatibility.
   - Returns ordered byte offsets and parsed headers.
   - Candidates are not guaranteed frame boundaries: sync-like bytes can occur in subframe payload. Complete-frame validation, including CRC-16, is required to confirm a boundary.

4. **Subframe headers**
   - Parses constant, verbatim, fixed-predictor, and linear-predictor subframe types.
   - Validates padding, reserved type codes, wasted-bit unary coding, and effective channel bit depth.
   - Supports bit-addressed input, including non-byte-aligned offsets.

5. **Constant and verbatim subframes**
   - Decodes signed sample payloads using the effective channel bit width.
   - Expands constant subframes to the requested block size.
   - Restores wasted least-significant bits with checked arithmetic.
   - Supports non-byte-aligned payload offsets and rejects truncated data.

6. **Residual coding**
   - Parses Rice4/Rice5 coding methods and validates partition geometry against block and predictor orders.
   - Decodes Rice unary quotients and fixed-width remainders, then unfolds signed residual values.
   - Decodes escape-coded signed values, including zero-width all-zero partitions.
   - Bounds partition allocation and reports truncation and signed-value overflow.

7. **Fixed-predictor reconstruction**
   - Reconstructs predictor orders 0–4 from warm-up samples and residual partitions.
   - Checks signed sample-width bounds and restores wasted bits after reconstruction.

8. **LPC subframe reconstruction**
   - Parses coefficient precision, signed quantization shift, and signed LPC coefficients for orders 1–32.
   - Reconstructs samples from warm-up history and decoded Rice/escape residual partitions.
   - Applies arithmetic right shifts and checked left shifts according to the signed quantization shift.
   - Checks reconstructed sample-width bounds and restores wasted bits.

9. **Stereo decorrelation reconstruction**
   - Reconstructs left-side, side-right, and mid-side stereo assignments.
   - Validates side-channel width, base-channel width, equal block lengths, and final PCM range.
   - Restores the mid-side low bit from side-channel parity as specified by RFC 9639.

10. **Frame CRC-16 verification**
    - Verifies the two-byte big-endian footer against the complete preceding frame bytes.
    - Uses the RFC 9639 polynomial 0x8005 and initial value zero.
    - Rejects truncated frames and checksum mismatches.

11. **Complete single-frame decoding**
    - Integrates frame-header CRC-8 validation with every supported subframe decoder.
    - Advances a checked bit cursor without copying or byte-aligning individual subframes.
    - Reconstructs independent PCM channels and all three stereo decorrelation assignments.
    - Validates zero alignment padding (at most seven bits) before the CRC-16 footer.
    - Checks STREAMINFO frame-size bounds when those bounds are specified and verifies CRC-16.
    - Requires the caller to provide exactly one complete frame; frame boundary discovery is not included.

12. **Whole-file decoding**
    - Parses the metadata section and locates the first audio frame.
    - Decodes the complete contiguous frame region and validates frame numbering and STREAMINFO sample count.
    - Verifies decoded PCM against the STREAMINFO MD5 signature, when present.
    - Returns the metadata summary, decoded frames, sample count, and MD5 verification status.
    - Retains typed STREAMINFO, PADDING, APPLICATION, SEEKTABLE, VORBIS_COMMENT, CUESHEET, and PICTURE metadata in the returned metadata model.

13. **SEEKTABLE validation and sample seeking**
    - Retains verified byte offsets for every decoded frame, relative to the first audio frame.
    - Validates each non-placeholder SEEKTABLE entry against the actual frame offset, cumulative sample number, and decoded block size.
    - Exposes zero-based sample lookup as a frame index and an in-frame sample offset.
    - Exposes verified frame byte offsets for callers implementing file-backed I/O.
    - Placeholder seek points are ignored for lookup and do not create synthetic frame entries.

### Channel-mask and multichannel details

- `WAVEFORMATEXTENSIBLE_CHANNEL_MASK` field-name matching and hexadecimal parsing are case-insensitive; the `0x` prefix and hexadecimal digits accept either letter case. Arbitrary leading-zero padding is accepted while the significant value is constrained to 32 bits; the original Vorbis comment is preserved unchanged.
- A mask of `0x0` is valid. A mask may identify fewer speaker positions than the number of decoded channels; the remaining channels are not implicitly mapped to speakers. The parser does not require `popcount(mask)` to equal STREAMINFO's channel count.
- The mask describes which speaker positions are present, not the order of PCM channels. `FlacMetadata::channel_mask()` exposes the first matching field but does not reorder decoded PCM. A file that relies on this metadata for channel ordering is outside RFC 9639's streamable subset.
- STREAMINFO and frame headers are constrained to 1–8 channels. Independent frame assignments 1–8 are accepted only when their channel count matches STREAMINFO; the three decorrelation assignments are accepted only for stereo streams, and reserved assignments 11–15 are rejected.

### CUESHEET and PICTURE details

- CUESHEET validation enforces the mandatory lead-out track, unique nonzero track numbers, required index presence on regular tracks, reserved-zero fields, and CD-DA numbering, catalog, lead-in, and 588-sample alignment constraints.
- PICTURE accepts the defined type values 0–20, syntactically valid RFC 2046 media types (including token and quoted-string parameters) or the URI marker (`-->`), UTF-8 descriptions, and exact length-delimited payloads. Quoted parameter values may contain delimiters such as semicolons and escaped quotes. Width, height, color depth, and indexed-color count remain informational and are not used to decode image bytes.
- Linked URI data is retained as bytes only. The library does not perform network or filesystem access.

## Reference conformance and interoperability

- The unit-test corpus includes the complete independent FLAC files from RFC 9639 Appendices D.1, D.2, and D.3.
- D.1 checks STREAMINFO fields, stereo channel order, a one-sample final block, reconstructed signed PCM, and the published MD5. D.2 checks seek table, UTF-8 Vorbis comments, padding, fixed prediction, Rice residuals, side-right stereo reconstruction, a three-sample final block, and MD5. D.3 checks 8-bit mono LPC order 3, partitioned Rice and escape residuals, all 24 reconstructed samples, and MD5.
- Frame-header parsing enforces the STREAMINFO maximum block size but defers the minimum-size check until a following frame boundary proves that a frame is non-final. Both whole-sequence and incremental decoders reject undersized non-final frames, require equal sizes across non-final fixed-block frames, and accept a final fixed-block frame that is smaller (but not larger) than the regular block size.
- The fixture is transcribed from the RFC's hexadecimal representation in [RFC 9639 Appendix D.1](https://www.rfc-editor.org/rfc/rfc9639.html#appendix-D.1); it is not generated by Udanme's encoder or test helpers.
- The [upstream FLAC decoder testbench](https://github.com/ietf-wg-cellar/flac-test-files) is an additional interoperability corpus. Its [README](https://github.com/ietf-wg-cellar/flac-test-files/blob/aa7b0c6cf32994c106ae517a08134c28a96ff5b2/README.txt) identifies the collection as CC0 and describes baseline subset, uncommon-valid, and malformed-file groups. Large corpus files are not vendored in this stage; importing selected files requires per-vector scope and expected-result review.
- These three RFC vectors provide an independently specified conformance baseline, not broad interoperability certification. Additional vectors for variable-block streams, other channel assignments, higher bit depths, multichannel layouts, and metadata extremes remain follow-up work.

## External reference corpus and differential testing

- The opt-in integration suite is driven by `tests/data/flac-testbench-manifest.tsv`, pinned to `ietf-wg-cellar/flac-test-files` revision `aa7b0c6cf32994c106ae517a08134c28a96ff5b2`.
- The selected CC0 valid corpus covers fixed predictor orders, Rice escape partitions (including zero-width escape partitions), variable block sizes, 8-, 12-, 16-, 20-, 24-, and 32-bit PCM, mono and independent 3- through 8-channel layouts, 192 kHz eight-channel LPC order-32 audio, predictor overflow vectors, and maximum Rice partition order. The 32-bit fixture is an uncommon-valid stream outside the streamable subset.
- For each valid file, `decode_file` output is serialized as signed little-endian interleaved PCM and compared byte-for-byte with the reference `flac` command-line decoder. This checks sample values and channel ordering independently of Udanme's STREAMINFO MD5 implementation.
- All eleven published `faulty/` vectors are required to be rejected. Their manifest entries record the specific malformed condition.
- The corpus is downloaded only in the dedicated GitHub Actions workflow. Each file is pinned to the upstream commit and checked against its Git blob SHA-1 before use; the upstream CC0 license and README are also verified and retained with failure artifacts.
- Run locally after downloading the manifest files and installing the reference `flac` CLI: `UDANME_FLAC_CORPUS_DIR=/path/to/corpus cargo test -p udanme-flac --test external_corpus -- --ignored --nocapture`.
- The external corpus is not vendored in the runtime crate and the reference decoder is not a runtime dependency. Corpus coverage is representative, not exhaustive certification of every FLAC stream or decoder implementation.

## Incremental whole-file decoding

- `FlacFileStreamDecoder` accepts complete FLAC file bytes incrementally, including the marker, metadata blocks, and audio frames.
- Metadata is buffered only until the last metadata block is complete. The metadata buffer has an explicit caller-configured limit; declared block lengths are checked against that limit before more bytes are retained.
- After metadata parsing, audio bytes are passed in bounded pieces to `FlacFrameStreamDecoder`. Completed frames are returned by `push`; the final frame is returned by `finish`.
- PCM MD5 is updated as each completed frame is emitted. The decoder retains the digest state and sample count, not decoded PCM history.
- `finish` validates the final frame, declared total sample count, and STREAMINFO MD5. A zero STREAMINFO MD5 is reported as unavailable by the existing verifier semantics.
- The API is terminal after a parsing/decoding error or after `finish`. The caller configures independent metadata and pending-frame byte limits.
- Regression tests exercise every possible single split boundary of a multi-frame file, including splits inside the marker, metadata header/payload, and frame data; they also verify exact metadata-buffer limit acceptance and one-byte-under-limit rejection.
- `FlacFrameStreamDecoder` regression tests exercise every possible single split boundary of a two-frame region and byte-at-a-time input, comparing emitted frames and the final frame against `decode_frame_sequence` while checking the configured pending-buffer bound.
- The incremental API currently does not build the random-access SEEKTABLE index. Use `decode_file` when retained frames and verified sample seeking are required.

## Adversarial testing and fuzzing

- Deterministic regression tests exercise malformed metadata headers, maximum 24-bit declared payload lengths, truncated headers, and generated arbitrary metadata bytes. The parser must return an error rather than panic or read beyond the supplied slice.
- The separate `fuzz/` package provides cargo-fuzz targets for metadata parsing, whole-file decoding, and frame-header candidate scanning after valid metadata.
- `.github/workflows/fuzz.yml` runs each target for a bounded 45-second session on pull requests, manual dispatch, and the weekly schedule. The fuzz package is intentionally excluded from the stable workspace build because cargo-fuzz uses nightly Rust and libFuzzer.
- Fuzzing is coverage-guided and time-bounded; a successful run is evidence for the tested corpus and duration, not a proof of parser correctness.

## Sequential frame decoding

- `decode_frame_sequence` decodes a complete contiguous frame region beginning at offset zero and ending at the final frame footer.
- Header candidates are accepted as boundaries only after the preceding span passes complete frame decoding, including CRC-16; ordinary sync-like patterns inside payload are skipped.
- Enforces a stable blocking strategy, contiguous fixed frame numbers or variable sample numbers, and exact non-zero STREAMINFO `total_samples`.
- Every non-final frame must meet STREAMINFO's minimum block size. Fixed-block streams keep one size across non-final frames; the final frame may be smaller but not larger than that size.
- This is whole-region decoding, not incremental streaming, metadata parsing, or tag-tolerant file I/O.

## Incremental frame decoding

- `FlacFrameStreamDecoder` accepts arbitrary input chunks and retains incomplete frame data in a caller-bounded buffer.
- Emits a frame only after the next candidate boundary is confirmed by full frame decoding and CRC-16; the final pending frame is returned by `finish()`.
- Each pushed chunk must fit in the remaining buffer capacity; `BufferLimitExceeded` is returned when it does not.
- `finish()` validates the final frame and non-zero STREAMINFO `total_samples`; calls after finishing are rejected.
- The API starts at the first frame and handles frame bytes only. Metadata parsing, tags, seeking, asynchronous I/O, and transport backpressure remain caller responsibilities.

## Not implemented

- Image payload decoding and URI retrieval (PICTURE bytes are preserved without image decoding; URI payloads are never fetched).
- Incremental whole-file decoding that emits completed file objects without retaining all decoded frames.
- FLAC encoding and native file-system I/O/seeking.

## Validation model

Parsing is incremental and bit-addressed. Each parser reports the number of bits or bytes consumed so callers can continue without assuming byte alignment. Malformed and truncated input is rejected with typed errors. Residual partitions are bounded to 65,535 samples per call.

The candidate-scanning API is `scan_frame_header_candidates(input, stream_info)`. It returns byte offsets of headers with valid sync, fields, CRC-8, and STREAMINFO compatibility; it does not assert that those offsets are true frame boundaries. The single-frame API is `decode_frame(frame, stream_info)`, which validates one caller-delimited frame including subframes, padding, and CRC-16.


## APPLICATION and metadata block boundaries

- APPLICATION metadata requires a complete four-byte application identifier. The identifier is preserved as opaque bytes; the parser does not assume a particular registry entry or byte encoding.
- Application data is opaque to the FLAC container and is preserved byte-for-byte. An empty application-data region is valid; multiple APPLICATION blocks are allowed.
- PADDING blocks may be empty or repeated. Every supplied padding byte must be zero.
- Metadata block payload lengths are read from the unsigned 24-bit big-endian header and checked against the available input before payload parsing or allocation. Defined metadata types are 0 through 6; reserved types 7 through 126 and forbidden type 127 are rejected.
