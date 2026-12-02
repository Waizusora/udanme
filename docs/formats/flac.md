# FLAC implementation status

This document describes the current scope of `udanme-flac`. It is a parser foundation, not a complete FLAC decoder or encoder.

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

4. **Residual layout header**
   - Parses the residual coding method and partition order.
   - Validates the partition geometry against the block size and predictor order.
   - Reports partition sample counts without consuming partition parameters or residual payloads.

## Not implemented

- Subframe sample payload decoding.
- Fixed or LPC sample reconstruction.
- Rice-coded residual values or escape-coded residual payloads.
- Stereo decorrelation reconstruction.
- Frame CRC-16 verification.
- Complete stream decoding or encoding.

## Validation model

The FLAC parser APIs return typed errors for malformed and truncated input. Parsing is incremental: each API reports the number of bits or bytes it consumed so a higher-level frame parser can continue without assuming byte alignment.

The next decoding work must parse residual partition parameters and residual values with strict bounds, then reconstruct subframe samples and validate frame CRC-16 before claiming full-frame decode support.
