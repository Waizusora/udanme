# FLAC implementation status

This document describes the current scope of `udanme-flac`. It is an incremental parser and residual decoder foundation, not a complete FLAC decoder or encoder.

## Implemented

1. **Metadata and STREAMINFO**
   - Validates the `fLaC` marker and metadata block boundaries.
   - Requires STREAMINFO to be the first and only STREAMINFO block, with its mandated 34-byte payload.
   - Validates block sizes, sample rate, channel count, bit depth, and frame-size bounds.
   - Skips payloads of other defined metadata block types.

2. **Frame headers**
   - Parses blocking strategy, coded frame/sample number, block size, sample rate, channel assignment, and sample size.
   - Validates the header CRC-8 and compatibility with STREAMINFO.
   - Preserves the three stereo decorrelation assignments.

3. **Subframe headers**
   - Parses constant, verbatim, fixed-predictor, and linear-predictor subframe types.
   - Validates padding, reserved type codes, wasted-bit unary coding, and effective channel bit depth.
   - Supports bit-addressed input, including non-byte-aligned offsets.

4. **Constant and verbatim subframes**\n   - Decodes signed sample payloads using the effective channel bit width.\n   - Expands constant subframes to the requested block size.\n   - Restores wasted least-significant bits with checked arithmetic.\n   - Supports non-byte-aligned payload offsets and rejects truncated data.\n\n5. **Residual coding**
   - Parses Rice4/Rice5 coding methods and validates partition geometry against block and predictor orders.
   - Decodes Rice unary quotients and fixed-width remainders, then unfolds signed residual values.
   - Decodes escape-coded signed values, including zero-width all-zero partitions.
   - Bounds partition allocation and reports truncation and signed-value overflow.

6. **Fixed-predictor reconstruction**\n   - Reconstructs predictor orders 0–4 from warm-up samples and residual partitions.\n   - Checks signed sample-width bounds and restores wasted bits after reconstruction.\n\n## Not implemented

- Fixed-predictor sample reconstruction.
- LPC coefficient parsing and sample reconstruction.
- Wasted-bit restoration and stereo decorrelation reconstruction.
- Frame CRC-16 verification.
- Complete frame/stream decoding or encoding.

## Validation model

Parsing is incremental and bit-addressed. Each parser reports the number of bits or bytes consumed so callers can continue without assuming byte alignment. Malformed and truncated input is rejected with typed errors. Residual partitions are bounded to 65,535 samples per call.

The next decoding work is LPC coefficient/payload decoding, followed by stereo decorrelation and frame CRC-16 validation before claiming full-frame decode support.
