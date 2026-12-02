//! Rational media timestamps and durations.

use core::cmp::Ordering;

use crate::{MediaError, Result};

/// A rational media time represented as value divided by timescale seconds.
///
/// The value is normalized when constructed, so equivalent fractions have
/// the same representation. A negative value is valid for timestamps; use
/// BufferMetadata to validate durations.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct MediaTime {
    value: i64,
    timescale: u32,
}

impl MediaTime {
    /// Zero seconds.
    pub const ZERO: Self = Self {
        value: 0,
        timescale: 1,
    };

    /// Creates a normalized media time.
    ///
    /// # Errors
    ///
    /// Returns InvalidTimeScale when timescale is zero.
    #[must_use]
    pub fn new(value: i64, timescale: u32) -> Result<Self> {
        if timescale == 0 {
            return Err(MediaError::InvalidTimeScale);
        }

        let divisor = greatest_common_divisor(value.unsigned_abs(), u64::from(timescale));
        let numerator_reduction = i64::try_from(divisor).map_err(|_| MediaError::TimeOverflow)?;
        let scale_reduction = u32::try_from(divisor).map_err(|_| MediaError::TimeOverflow)?;

        Ok(Self {
            value: value / numerator_reduction,
            timescale: timescale / scale_reduction,
        })
    }

    /// Returns the signed numerator.
    #[must_use]
    pub const fn value(self) -> i64 {
        self.value
    }

    /// Returns the denominator, expressed as ticks per second.
    #[must_use]
    pub const fn timescale(self) -> u32 {
        self.timescale
    }

    /// Converts this time to another time scale.
    ///
    /// The conversion truncates fractional ticks toward zero.
    ///
    /// # Errors
    ///
    /// Returns InvalidTimeScale for a zero target scale, or TimeOverflow when
    /// the converted value cannot be represented by a signed 64-bit integer.
    #[must_use]
    pub fn checked_rescale(self, target_timescale: u32) -> Result<i64> {
        if target_timescale == 0 {
            return Err(MediaError::InvalidTimeScale);
        }

        let scaled = i128::from(self.value) * i128::from(target_timescale);
        let result = scaled / i128::from(self.timescale);
        i64::try_from(result).map_err(|_| MediaError::TimeOverflow)
    }

    /// Adds two media times without silently losing precision.
    ///
    /// # Errors
    ///
    /// Returns TimeOverflow if the exact result cannot be represented.
    #[must_use]
    pub fn checked_add(self, other: Self) -> Result<Self> {
        self.checked_combine(other, false)
    }

    /// Subtracts two media times without silently losing precision.
    ///
    /// # Errors
    ///
    /// Returns TimeOverflow if the exact result cannot be represented.
    #[must_use]
    pub fn checked_sub(self, other: Self) -> Result<Self> {
        self.checked_combine(other, true)
    }

    fn checked_combine(self, other: Self, subtract: bool) -> Result<Self> {
        let common = greatest_common_divisor(
            u64::from(self.timescale),
            u64::from(other.timescale),
        );
        let left_factor = u64::from(other.timescale) / common;
        let right_factor = u64::from(self.timescale) / common;
        let denominator = u64::from(self.timescale)
            .checked_mul(left_factor)
            .ok_or(MediaError::TimeOverflow)?;

        let left = i128::from(self.value) * i128::from(left_factor);
        let right = i128::from(other.value) * i128::from(right_factor);
        let numerator = if subtract { left - right } else { left + right };

        Self::from_fraction(numerator, denominator)
    }

    fn from_fraction(numerator: i128, denominator: u64) -> Result<Self> {
        if numerator == 0 {
            return Ok(Self::ZERO);
        }

        let divisor = greatest_common_divisor_u128(numerator.unsigned_abs(), u128::from(denominator));
        let reduced_numerator = numerator / i128::try_from(divisor).map_err(|_| MediaError::TimeOverflow)?;
        let reduced_denominator = u128::from(denominator) / divisor;

        Ok(Self {
            value: i64::try_from(reduced_numerator).map_err(|_| MediaError::TimeOverflow)?,
            timescale: u32::try_from(reduced_denominator)
                .map_err(|_| MediaError::TimeOverflow)?,
        })
    }
}

impl Ord for MediaTime {
    fn cmp(&self, other: &Self) -> Ordering {
        let left = i128::from(self.value) * i128::from(other.timescale);
        let right = i128::from(other.value) * i128::from(self.timescale);
        left.cmp(&right)
    }
}

impl PartialOrd for MediaTime {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn greatest_common_divisor(mut left: u64, mut right: u64) -> u64 {
    while right != 0 {
        let remainder = left % right;
        left = right;
        right = remainder;
    }
    left
}

fn greatest_common_divisor_u128(mut left: u128, mut right: u128) -> u128 {
    while right != 0 {
        let remainder = left % right;
        left = right;
        right = remainder;
    }
    left
}

#[cfg(test)]
mod tests {
    use super::MediaTime;
    use crate::MediaError;

    #[test]
    fn normalizes_equivalent_times() {
        assert_eq!(MediaTime::new(2, 4), MediaTime::new(1, 2));
    }

    #[test]
    fn rejects_zero_timescale() {
        assert_eq!(MediaTime::new(1, 0), Err(MediaError::InvalidTimeScale));
    }

    #[test]
    fn rescales_with_truncation_toward_zero() {
        let time = MediaTime::new(-1, 3).expect("valid time");
        assert_eq!(time.checked_rescale(10), Ok(-3));
    }

    #[test]
    fn adds_and_subtracts_rational_times() {
        let one_half = MediaTime::new(1, 2).expect("valid time");
        let one_third = MediaTime::new(1, 3).expect("valid time");
        assert_eq!(one_half.checked_add(one_third), MediaTime::new(5, 6));
        assert_eq!(one_half.checked_sub(one_third), MediaTime::new(1, 6));
    }

    #[test]
    fn compares_times_with_different_scales() {
        let earlier = MediaTime::new(2, 5).expect("valid time");
        let later = MediaTime::new(1, 2).expect("valid time");
        assert!(earlier < later);
    }
}
