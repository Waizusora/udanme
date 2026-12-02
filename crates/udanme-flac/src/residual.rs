//! FLAC residual coding method, partition geometry, and residual-value decoding.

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
    #[must_use] pub const fn coding_method(self) -> FlacResidualCodingMethod { self.method }
    /// Returns the partition order.
    #[must_use] pub const fn partition_order(self) -> u8 { self.partition_order }
    /// Returns the number of partitions.
    #[must_use] pub const fn partition_count(self) -> u16 { self.partition_count }
    /// Returns samples in each partition after the first.
    #[must_use] pub const fn samples_per_partition(self) -> u32 { self.samples_per_partition }
    /// Returns first-partition samples after predictor warm-up.
    #[must_use] pub const fn first_partition_samples(self) -> u32 { self.first_partition_samples }
    /// Returns the number of header bits consumed.
    #[must_use] pub const fn consumed_bits(self) -> usize { self.consumed_bits }
}

/// Decoded residual values and the number of input bits consumed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacResidualPartition { values: Vec<i64>, consumed_bits: usize }
impl FlacResidualPartition {
    /// Returns decoded signed residual values.
    #[must_use] pub fn values(&self) -> &[i64] { &self.values }
    /// Returns consumed bits, including the partition parameter.
    #[must_use] pub const fn consumed_bits(&self) -> usize { self.consumed_bits }
}

/// Errors produced while parsing a FLAC residual header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacResidualHeaderError {
    /// Input does not contain a complete residual header.
    TruncatedInput,
    /// Residual coding method is reserved.
    ReservedCodingMethod,
    /// Partition order cannot be represented by the block size.
    InvalidPartitionOrder,
    /// Predictor order exceeds first partition's available samples.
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

/// Errors produced while decoding a FLAC residual partition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacResidualPartitionError {
    /// Input ends before the partition is fully decoded.
    TruncatedInput,
    /// Requested sample count exceeds the implementation safety bound.
    SampleCountTooLarge,
    /// A Rice-coded value cannot be represented as a signed 64-bit residual.
    ResidualOverflow,
}
impl core::fmt::Display for FlacResidualPartitionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::TruncatedInput => "truncated FLAC residual partition",
            Self::SampleCountTooLarge => "FLAC residual partition exceeds sample limit",
            Self::ResidualOverflow => "FLAC residual value overflows signed 64-bit range",
        })
    }
}
impl std::error::Error for FlacResidualPartitionError {}

/// Parses the coding method and partition geometry at a bit offset.
///
/// The residual header consists of a 2-bit coding method followed by a
/// 4-bit partition order. The geometry accounts for predictor warm-up samples.
///
/// # Errors
/// Returns an error for reserved methods, truncated input, or incompatible geometry.
pub fn parse_residual_header(
    input: &[u8], bit_offset: usize, block_size: u32, predictor_order: u8,
) -> Result<FlacResidualHeader, FlacResidualHeaderError> {
    let mut cursor = bit_offset;
    let method = match read_header_bits(input, &mut cursor, 2)? {
        0 => FlacResidualCodingMethod::Rice4,
        1 => FlacResidualCodingMethod::Rice5,
        _ => return Err(FlacResidualHeaderError::ReservedCodingMethod),
    };
    let partition_order = read_header_bits(input, &mut cursor, 4)? as u8;
    if block_size == 0 { return Err(FlacResidualHeaderError::InvalidPartitionOrder); }
    let partition_count = 1u32 << partition_order;
    if block_size % partition_count != 0 { return Err(FlacResidualHeaderError::InvalidPartitionOrder); }
    let samples_per_partition = block_size / partition_count;
    if u32::from(predictor_order) > samples_per_partition {
        return Err(FlacResidualHeaderError::InvalidPredictorOrder);
    }
    Ok(FlacResidualHeader {
        method, partition_order, partition_count: partition_count as u16,
        samples_per_partition,
        first_partition_samples: samples_per_partition - u32::from(predictor_order),
        consumed_bits: cursor - bit_offset,
    })
}

/// Decodes one Rice4, Rice5, or escape-coded residual partition.
///
/// Rice parameters are 4 or 5 bits. The all-ones parameter selects escape
/// coding followed by a 5-bit signed raw width; width zero means all zeros.
/// Input is MSB-first and may start at a non-byte-aligned bit offset.
///
/// # Errors
/// Returns an error for truncated input, excessive sample counts, or overflow.
pub fn parse_residual_partition(
    input: &[u8], bit_offset: usize, method: FlacResidualCodingMethod, sample_count: u32,
) -> Result<FlacResidualPartition, FlacResidualPartitionError> {
    const MAX_PARTITION_SAMPLES: u32 = 65_535;
    if sample_count > MAX_PARTITION_SAMPLES {
        return Err(FlacResidualPartitionError::SampleCountTooLarge);
    }
    let parameter_bits = match method {
        FlacResidualCodingMethod::Rice4 => 4,
        FlacResidualCodingMethod::Rice5 => 5,
    };
    let escape_parameter = (1u64 << parameter_bits) - 1;
    let mut cursor = bit_offset;
    let parameter = read_partition_bits(input, &mut cursor, parameter_bits)? as u8;
    let mut values = Vec::with_capacity(sample_count as usize);

    if u64::from(parameter) == escape_parameter {
        let raw_width = read_partition_bits(input, &mut cursor, 5)? as u8;
        if raw_width == 0 {
            values.resize(sample_count as usize, 0);
        } else {
            for _ in 0..sample_count {
                let raw = read_partition_bits(input, &mut cursor, usize::from(raw_width))?;
                values.push(sign_extend(raw, raw_width));
            }
        }
    } else {
        for _ in 0..sample_count {
            let mut quotient = 0u64;
            loop {
                if read_partition_bits(input, &mut cursor, 1)? != 0 { break; }
                quotient = quotient.checked_add(1)
                    .ok_or(FlacResidualPartitionError::ResidualOverflow)?;
            }
            let remainder = read_partition_bits(input, &mut cursor, usize::from(parameter))?;
            let folded = quotient.checked_mul(1u64 << parameter)
                .and_then(|value| value.checked_add(remainder))
                .ok_or(FlacResidualPartitionError::ResidualOverflow)?;
            values.push(unfold_signed(folded));
        }
    }
    Ok(FlacResidualPartition { values, consumed_bits: cursor - bit_offset })
}

fn unfold_signed(value: u64) -> i64 {
    if value & 1 == 0 { (value / 2) as i64 } else { -((value / 2) as i64) - 1 }
}
fn sign_extend(value: u64, width: u8) -> i64 {
    let sign_bit = 1u64 << (width - 1);
    if value & sign_bit == 0 { value as i64 } else { (value as i64) - (1i64 << width) }
}
fn read_header_bits(input: &[u8], cursor: &mut usize, count: usize) -> Result<u64, FlacResidualHeaderError> {
    let mut value = 0u64;
    for _ in 0..count {
        let byte = *input.get(*cursor / 8).ok_or(FlacResidualHeaderError::TruncatedInput)?;
        let bit = 7 - (*cursor % 8);
        *cursor = cursor.checked_add(1).ok_or(FlacResidualHeaderError::TruncatedInput)?;
        value = (value << 1) | u64::from((byte >> bit) & 1);
    }
    Ok(value)
}
fn read_partition_bits(input: &[u8], cursor: &mut usize, count: usize) -> Result<u64, FlacResidualPartitionError> {
    let mut value = 0u64;
    for _ in 0..count {
        let byte = *input.get(*cursor / 8).ok_or(FlacResidualPartitionError::TruncatedInput)?;
        let bit = 7 - (*cursor % 8);
        *cursor = cursor.checked_add(1).ok_or(FlacResidualPartitionError::TruncatedInput)?;
        value = (value << 1) | u64::from((byte >> bit) & 1);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn packed(bits: &[bool]) -> Vec<u8> {
        let mut out = vec![0; bits.len().div_ceil(8)];
        for (i, bit) in bits.iter().copied().enumerate() {
            if bit { out[i / 8] |= 1 << (7 - i % 8); }
        }
        out
    }
    #[test]
    fn parses_partition_geometry() {
        let p = parse_residual_header(&[0b0000_1000], 0, 4096, 4).unwrap();
        assert_eq!(p.coding_method(), FlacResidualCodingMethod::Rice4);
        assert_eq!(p.partition_count(), 4);
        assert_eq!(p.samples_per_partition(), 1024);
        assert_eq!(p.first_partition_samples(), 1020);
        assert_eq!(p.consumed_bits(), 6);
    }
    #[test]
    fn parses_rice5_geometry_at_offset() {
        let p = parse_residual_header(&[0b1010_0100], 1, 512, 2).unwrap();
        assert_eq!(p.coding_method(), FlacResidualCodingMethod::Rice5);
        assert_eq!(p.partition_order(), 2);
        assert_eq!(p.first_partition_samples(), 126);
    }
    #[test]
    fn rejects_invalid_header_geometry() {
        assert_eq!(parse_residual_header(&[0b1000_0000],0,512,0).err(),Some(FlacResidualHeaderError::ReservedCodingMethod));
        assert_eq!(parse_residual_header(&[0],0,0,0).err(),Some(FlacResidualHeaderError::InvalidPartitionOrder));
        assert_eq!(parse_residual_header(&[0b0000_1000],0,10,0).err(),Some(FlacResidualHeaderError::InvalidPartitionOrder));
        assert_eq!(parse_residual_header(&[0],0,16,17).err(),Some(FlacResidualHeaderError::InvalidPredictorOrder));
    }
    #[test]
    fn decodes_rice4_values() {
        let input = packed(&[false,false,false,false, true, false,true, false,false,true]);
        let p = parse_residual_partition(&input,0,FlacResidualCodingMethod::Rice4,3).unwrap();
        assert_eq!(p.values(), &[0,-1,1]);
        assert_eq!(p.consumed_bits(), 10);
    }
    #[test]
    fn decodes_rice5_remainders_at_offset() {
        let input = packed(&[true, false,false,false,true,false, false,true,true,true, false,true,true,false]);
        let p = parse_residual_partition(&input,1,FlacResidualCodingMethod::Rice5,2).unwrap();
        assert_eq!(p.values(), &[-4,3]);
    }
    #[test]
    fn decodes_escape_signed_values_and_zero_width() {
        let input = packed(&[true,true,true,true, false,false,false,true,true, true,true,false, false,false,false, false,true,true]);
        let p = parse_residual_partition(&input,0,FlacResidualCodingMethod::Rice4,3).unwrap();
        assert_eq!(p.values(), &[-2,0,3]);
        let zero = packed(&[true,true,true,true, false,false,false,false,false]);
        let p = parse_residual_partition(&zero,0,FlacResidualCodingMethod::Rice4,2).unwrap();
        assert_eq!(p.values(), &[0,0]);
    }
    #[test]
    fn rejects_truncation_and_excessive_count() {
        assert_eq!(parse_residual_partition(&[],0,FlacResidualCodingMethod::Rice4,1).err(),Some(FlacResidualPartitionError::TruncatedInput));
        assert_eq!(parse_residual_partition(&[0],0,FlacResidualCodingMethod::Rice4,65_536).err(),Some(FlacResidualPartitionError::SampleCountTooLarge));
    }
    #[test]
    fn unfolds_extreme_values() {
        assert_eq!(unfold_signed(u64::MAX),i64::MIN);
        assert_eq!(unfold_signed(u64::MAX-1),i64::MAX);
    }
}
