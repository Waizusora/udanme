# FLAC implementation status

This document describes the current scope of `udanme-flac`. It is an incremental FLAC parser and subframe reconstruction foundation, not a complete FLAC decoder or encoder.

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

4. **Constant and verbatim subframes**
   - Decodes signed sample payloads using the effective channel bit width.
   - Expands constant subframes to the requested block size.
   - Restores wasted least-significant bits with checked arithmetic.
   - Supports non-byte-aligned payload offsets and rejects truncated data.

5. **Residual coding**
   - Parses Rice4/Rice5 coding methods and validates partition geometry against block and predictor orders.
   - Decodes Rice unary quotients and fixed-width remainders, then unfolds signed residual values.
   - Decodes escape-coded signed values, including zero-width all-zero partitions.
   - Bounds partition allocation and reports truncation and signed-value overflow.

6. **Fixed-predictor reconstruction**
   - Reconstructs predictor orders 0–4 from warm-up samples and residual partitions.
   - Checks signed sample-width bounds and restores wasted bits after reconstruction.

7. **LPC subframe reconstruction**
   - Parses coefficient precision, signed quantization shift, and signed LPC coefficients for orders 1–32.
   - Reconstructs samples from warm-up history and decoded Rice/escape residual partitions.
   - Applies arithmetic right shifts and checked left shifts according to the signed quantization shift.
   - Checks reconstructed sample-width bounds and restores wasted bits.

8. **Stereo decorrelation reconstruction**
   - Reconstructs left-side, side-right, and mid-side stereo assignments.
   - Validates side-channel width, base-channel width, equal block lengths, and final PCM range.
   - Restores the mid-side low bit from side-channel parity as specified by RFC 9639.

9. **Frame CRC-16 verification**
   - Verifies the two-byte big-endian footer against the complete preceding frame bytes.
   - Uses the RFC 9639 polynomial 0x8005 and initial value zero.
   - Rejects truncated frames and checksum mismatches.
   - Does not locate frame boundaries or parse subframe padding.

## Not implemented

- Complete frame/stream decoding or encoding.

## Validation model

Parsing is incremental and bit-addressed. Each parser reports the number of bits or bytes consumed so callers can continue without assuming byte alignment. Malformed and truncated input is rejected with typed errors. Residual partitions are bounded to 65,535 samples per call.

The next decoding work is complete frame boundary and subframe parsing integration. The current implementation must not be described as a complete FLAC frame or stream decoder.
