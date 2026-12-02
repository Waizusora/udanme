//! FLAC residual coding method and partition geometry parsing.

/// The residual entropy-coding method declared by a FLAC subframe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacResidualCodingMethod {
    /// Rice coding with a 4-bit partition parameter.
    Rice4,
    /// Rice coding with a 5-bit partition parameter.
    Rice5,
}

/// Validated partition geometry from a FLAC residual header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlacResidualHeader {
    method: FlacResidualCodingMethod,
    partition_order: u8,
    partition_count: u16,
    samples_per_partition: u32,
    first_partition_samples: u32,
    consumed_bits: usize,
}

impl FlacResidualHeader {
    /// Returns the residual entropy-coding method.
    #[must_use]
    pub const fn coding_method(self) -> FlacResidualCodingMethod { self.method }
    /// Returns the partition order.
    #[must_use]
    pub const fn partition_order(self) -> u8 { self.partition_order }
    /// Returns the number of partitions.
    #[must_use]
    pub const fn partition_count(self) -> u16 { self.partition_count }
    /// Returns the number of residual samples in every partition after the first.
    #[must_use]
    pub const fn samples_per_partition(self) -> u32 { self.samples_per_partition }
    /// Returns the residual sample count in the first partition after predictor warm-up samples are excluded.
    #[must_use]
    pub const fn first_partition_samples(self) -> u32 { self.first_partition_samples }
    /// Returns the number of header bits consumed.
    #[must_use]
    pub const fn consumed_bits(self) -> usize { self.consumed_bits }
}

/// Errors produced while parsing a FLAC residual header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacResidualHeaderError {
    /// The input does not contain a complete residual header.
    TruncatedInput,
    /// The residual coding method is reserved.
    ReservedCodingMethod,
    /// The partition order cannot be represented by the block size.
    InvalidPartitionOrder,
    /// The predictor order exceeds the first partition's available samples.
    InvalidPredictorOrder,
}

impl core::fmt::Display for FlacResidualHeaderError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::TruncatedInput => "truncated FLAC residual header",
            Self::ReservedCodingMethod => "reserved FLAC residual coding method",
            Self::InvalidPartitionOrder => "invalid FLAC residual partition order",
            Self::InvalidPredictorOrder => "predictor order exceeds first partition samples",
        })
    }
}

impl std::error::Error for FlacResidualHeaderError {}

/// Parses the coding method and partition geometry at a bit offset.
///
/// The residual header consists of a 2-bit coding method followed by a
/// 4-bit partition order. This function deliberately stops before partition
/// parameters and residual values: those follow each partition's encoded
/// residual payload and require a residual-value parser to advance safely.
///
/// # Errors
/// Returns an error for reserved coding methods, truncated input, or
/// partition geometry incompatible with the supplied block and predictor orders.
pub fn parse_residual_header(
    input: &[u8],
    bit_offset: usize,
    block_size: u32,
    predictor_order: u8,
) -> Result<FlacResidualHeader, FlacResidualHeaderError> {
    let mut cursor = bit_offset;
    let method_code = read_bits(input, &mut cursor, 2)? as u8;
    let method = match method_code {
        0 => FlacResidualCodingMethod::Rice4,
        1 => FlacResidualCodingMethod::Rice5,
        _ => return Err(FlacResidualHeaderError::ReservedCodingMethod),
    };
    let partition_order = read_bits(input, &mut cursor, 4)? as u8;
    if block_size == 0 {
        return Err(FlacResidualHeaderError::InvalidPartitionOrder);
    }
    let partition_count = 1u32 << partition_order;
    if block_size % partition_count != 0 {
        return Err(FlacResidualHeaderError::InvalidPartitionOrder);
    }
    let samples_per_partition = block_size / partition_count;
    if u32::from(predictor_order) > samples_per_partition {
        return Err(FlacResidualHeaderError::InvalidPredictorOrder);
    }
    let first_partition_samples = samples_per_partition - u32::from(predictor_order);

    Ok(FlacResidualHeader {
        method,
        partition_order,
        partition_count: partition_count as u16,
        samples_per_partition,
        first_partition_samples,
        consumed_bits: cursor - bit_offset,
    })
}

fn read_bits(
    input: &[u8],
    cursor: &mut usize,
    count: usize,
) -> Result<u64, FlacResidualHeaderError> {
    let mut value = 0u64;
    for _ in 0..count {
        let byte_index = *cursor / 8;
        let bit_index = 7 - (*cursor % 8);
        let byte = *input.get(byte_index).ok_or(FlacResidualHeaderError::TruncatedInput)?;
        *cursor = cursor.checked_add(1).ok_or(FlacResidualHeaderError::TruncatedInput)?;
        value = (value << 1) | u64::from((byte >> bit_index) & 1);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rice4_partition_geometry() {
        let parsed = parse_residual_header(&[0b0000_0010], 0, 4096, 4).unwrap();
        assert_eq!(parsed.coding_method(), FlacResidualCodingMethod::Rice4);
        assert_eq!(parsed.partition_order(), 2);
        assert_eq!(parsed.partition_count(), 4);
        assert_eq!(parsed.samples_per_partition(), 1024);
        assert_eq!(parsed.first_partition_samples(), 1020);
        assert_eq!(parsed.consumed_bits(), 6);
    }

    #[test]
    fn parses_rice5_at_non_aligned_offset() {
        let parsed = parse_residual_header(&[0b1010_0100], 1, 512, 2).unwrap();
        assert_eq!(parsed.coding_method(), FlacResidualCodingMethod::Rice5);
        assert_eq!(parsed.partition_order(), 2);
        assert_eq!(parsed.partition_count(), 4);
        assert_eq!(parsed.first_partition_samples(), 126);
        assert_eq!(parsed.consumed_bits(), 6);
    }

    #[test]
    fn allows_empty_first_partition_after_predictor_warmup() {
        let parsed = parse_residual_header(&[0], 0, 16, 16).unwrap();
        assert_eq!(parsed.first_partition_samples(), 0);
    }

    #[test]
    fn rejects_reserved_methods_and_invalid_geometry() {
        assert_eq!(
            parse_residual_header(&[0b1000_0000], 0, 512, 0).err(),
            Some(FlacResidualHeaderError::ReservedCodingMethod),
        );
        assert_eq!(
            parse_residual_header(&[0], 0, 0, 0).err(),
            Some(FlacResidualHeaderError::InvalidPartitionOrder),
        );
        assert_eq!(
            parse_residual_header(&[0b0001_0000], 0, 512, 0).err(),
            Some(FlacResidualHeaderError::InvalidPartitionOrder),
        );
        assert_eq!(
            parse_residual_header(&[0], 0, 16, 17).err(),
            Some(FlacResidualHeaderError::InvalidPredictorOrder),
        );
    }

    #[test]
    fn rejects_truncated_input() {
        assert_eq!(
            parse_residual_header(&[], 0, 512, 0).err(),
            Some(FlacResidualHeaderError::TruncatedInput),
        );
    }
}
