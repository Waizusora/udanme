//! FLAC frame-footer CRC-16 verification.

/// Errors produced while validating a complete FLAC frame footer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacFrameCrcError {
    /// The input is too short to contain a frame header and a two-byte footer.
    TruncatedFrame,
    /// The stored big-endian footer checksum differs from the calculated CRC.
    Mismatch {
        /// The checksum stored in the final two frame bytes.
        expected: u16,
        /// The checksum calculated over all preceding frame bytes.
        calculated: u16,
    },
}

impl core::fmt::Display for FlacFrameCrcError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TruncatedFrame => f.write_str("truncated FLAC frame or missing CRC-16 footer"),
            Self::Mismatch { expected, calculated } => write!(
                f,
                "FLAC frame CRC-16 mismatch: stored {expected:#06x}, calculated {calculated:#06x}"
            ),
        }
    }
}

impl std::error::Error for FlacFrameCrcError {}

/// Verifies the CRC-16 footer of one complete, byte-aligned FLAC frame.
///
/// The final two bytes are interpreted as a big-endian checksum. The checksum
/// covers every preceding frame byte, including the sync code and frame header,
/// and uses initial value zero with polynomial 0x8005 (x^16 + x^15 + x^2 + 1).
///
/// This function validates only the checksum. It does not locate frame
/// boundaries in a stream, parse subframes, or validate subframe padding.
///
/// # Errors
/// Returns an error if the frame is too short or its stored checksum differs
/// from the calculated CRC-16.
pub fn verify_frame_crc16(frame: &[u8]) -> Result<(), FlacFrameCrcError> {
    if frame.len() < 8 {
        return Err(FlacFrameCrcError::TruncatedFrame);
    }
    let footer_offset = frame.len() - 2;
    let expected = u16::from_be_bytes([frame[footer_offset], frame[footer_offset + 1]]);
    let calculated = crc16(&frame[..footer_offset]);
    if expected != calculated {
        return Err(FlacFrameCrcError::Mismatch { expected, calculated });
    }
    Ok(())
}

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for byte in bytes {
        crc ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_flac_crc16_check_value() {
        assert_eq!(crc16(b"123456789"), 0xfee8);
    }

    #[test]
    fn verifies_big_endian_frame_footer() {
        let mut frame = b"FLAC frame test payload".to_vec();
        let checksum = crc16(&frame);
        frame.extend_from_slice(&checksum.to_be_bytes());
        assert_eq!(verify_frame_crc16(&frame), Ok(()));
    }

    #[test]
    fn rejects_corrupted_frame_and_truncated_input() {
        let mut frame = b"FLAC frame test payload".to_vec();
        let checksum = crc16(&frame);
        frame.extend_from_slice(&checksum.to_be_bytes());
        frame[3] ^= 0x20;
        assert!(matches!(
            verify_frame_crc16(&frame),
            Err(FlacFrameCrcError::Mismatch { .. })
        ));
        assert_eq!(
            verify_frame_crc16(&[0; 7]),
            Err(FlacFrameCrcError::TruncatedFrame)
        );
    }
}
