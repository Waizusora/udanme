//! Bounded-work FLAC frame-header candidate scanning.

use crate::{parse_frame_header, FlacFrameHeader, FlacStreamInfo};

/// A byte offset containing a syntactically valid FLAC frame header candidate.
///
/// A candidate has a valid sync pattern, header fields, CRC-8, and
/// STREAMINFO compatibility. It is not proof of a frame boundary: the same
/// byte pattern can occur inside coded subframe data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlacFrameHeaderCandidate {
    offset: usize,
    header: FlacFrameHeader,
}

impl FlacFrameHeaderCandidate {
    /// Returns the candidate's byte offset relative to the scanned input.
    #[must_use]
    pub const fn offset(self) -> usize { self.offset }

    /// Returns the validated frame header.
    #[must_use]
    pub const fn header(self) -> FlacFrameHeader { self.header }
}

/// Scans a byte slice for FLAC frame-header candidates.
///
/// The scanner checks every possible byte offset for the 14-bit FLAC sync
/// pattern, then validates the complete header, its CRC-8, and its fields
/// against STREAMINFO. Invalid and truncated candidates are ignored.
///
/// Returned offsets are ordered and may overlap or point into coded frame
/// payload. A caller must confirm actual frame boundaries using complete-frame
/// validation (including subframe decoding and CRC-16); header CRC-8 alone is
/// not sufficient to establish a boundary.
///
/// The scan is linear in the input length. Header parsing is attempted only
/// where the two-byte sync prefix matches.
///
/// # Errors
///
/// This scanner does not return an error. An input with no valid candidates
/// produces an empty vector.
#[must_use]
pub fn scan_frame_header_candidates(
    input: &[u8],
    stream_info: FlacStreamInfo,
) -> Vec<FlacFrameHeaderCandidate> {
    let mut candidates = Vec::new();
    if input.len() < 6 {
        return candidates;
    }

    for offset in 0..=input.len() - 6 {
        if input[offset] != 0xff || input[offset + 1] & 0xfc != 0xf8 {
            continue;
        }
        if let Ok(header) = parse_frame_header(&input[offset..], stream_info) {
            candidates.push(FlacFrameHeaderCandidate { offset, header });
        }
    }

    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_metadata;

    fn stream_info() -> FlacStreamInfo {
        let mut bytes = b"fLaC".to_vec();
        bytes.extend_from_slice(&[0x80, 0, 0, 34]);
        let mut data = [0u8; 34];
        data[..2].copy_from_slice(&16u16.to_be_bytes());
        data[2..4].copy_from_slice(&4096u16.to_be_bytes());
        let packed = (48_000u64 << 44) | (1u64 << 41) | (15u64 << 36);
        data[10..18].copy_from_slice(&packed.to_be_bytes());
        bytes.extend_from_slice(&data);
        parse_metadata(&bytes).unwrap().0.stream_info()
    }

    fn crc8(bytes: &[u8]) -> u8 {
        let mut crc = 0u8;
        for byte in bytes {
            crc ^= *byte;
            for _ in 0..8 {
                crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
            }
        }
        crc
    }

    fn header(number: u8) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xf8, 0x60, 0x08, number, 15];
        let checksum = crc8(&bytes);
        bytes.push(checksum);
        bytes
    }

    #[test]
    fn finds_headers_after_arbitrary_prefix_and_keeps_order() {
        let first = header(0);
        let second = header(1);
        let mut input = vec![0x11, 0x22, 0x33];
        input.extend_from_slice(&first);
        input.extend_from_slice(&[0x55, 0xaa]);
        input.extend_from_slice(&second);

        let candidates = scan_frame_header_candidates(&input, stream_info());
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].offset(), 3);
        assert_eq!(candidates[0].header().coded_number(), 0);
        assert_eq!(candidates[1].offset(), 12);
        assert_eq!(candidates[1].header().coded_number(), 1);
    }

    #[test]
    fn ignores_sync_like_bytes_with_bad_crc_or_invalid_header() {
        let mut bad_crc = header(0);
        bad_crc[6] ^= 0x80;
        let mut invalid = header(1);
        invalid[3] |= 1;
        let mut input = vec![0x00, 0xff, 0xf9, 0x00];
        input.extend_from_slice(&bad_crc);
        input.extend_from_slice(&invalid);

        assert!(scan_frame_header_candidates(&input, stream_info()).is_empty());
    }

    #[test]
    fn ignores_short_or_header_truncated_input() {
        assert!(scan_frame_header_candidates(&[0xff, 0xf8, 0x60], stream_info()).is_empty());

        let truncated = vec![0xff, 0xf8, 0x60, 0x08, 0];
        assert!(scan_frame_header_candidates(&truncated, stream_info()).is_empty());
    }

    #[test]
    fn does_not_claim_candidate_is_a_confirmed_boundary() {
        let first = header(0);
        let second = header(1);
        let mut input = first;
        input.extend_from_slice(&second);
        // Both headers are syntactically valid, but no frame payload or CRC-16
        // is present. The scanner deliberately reports header candidates only.
        let found = scan_frame_header_candidates(&input, stream_info());
        assert_eq!(found.len(), 2);
    }
}
