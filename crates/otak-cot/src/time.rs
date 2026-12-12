use jiff::{SignedDuration, civil::DateTime};
use std::{fmt, str::FromStr};

// Civil arithmetic includes the archive expiry at the end of year 9999.
const EPOCH: DateTime = DateTime::constant(1970, 1, 1, 0, 0, 0, 0);

/// UTC instant with millisecond precision and a four-digit calendar year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CotTime(i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidTime;

impl fmt::Display for InvalidTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid or unrepresentable CoT time")
    }
}

impl std::error::Error for InvalidTime {}

impl CotTime {
    /// 1970-01-01T00:00:00.000Z.
    pub const UNIX_EPOCH: Self = Self(0);

    /// # Errors
    /// Returns an error outside years 0000 through 9999.
    pub fn from_unix_ms(ms: i64) -> Result<Self, InvalidTime> {
        match ms {
            -62_167_219_200_000..=253_402_300_799_999 => Ok(Self(ms)),
            _ => Err(InvalidTime),
        }
    }

    /// Current UTC time. Wasm callers pass their own time instead.
    ///
    /// # Errors
    /// Returns an error if the clock is before the epoch or out of range.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn now() -> Result<Self, InvalidTime> {
        let elapsed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| InvalidTime)?;
        Self::from_unix_ms(i64::try_from(elapsed.as_millis()).map_err(|_| InvalidTime)?)
    }

    #[must_use]
    pub const fn unix_ms(self) -> i64 {
        self.0
    }
}

impl TryFrom<u64> for CotTime {
    type Error = InvalidTime;

    fn try_from(ms: u64) -> Result<Self, InvalidTime> {
        Self::from_unix_ms(i64::try_from(ms).map_err(|_| InvalidTime)?)
    }
}

impl TryFrom<CotTime> for u64 {
    type Error = InvalidTime;

    fn try_from(time: CotTime) -> Result<Self, InvalidTime> {
        Self::try_from(time.0).map_err(|_| InvalidTime)
    }
}

impl FromStr for CotTime {
    type Err = InvalidTime;

    fn from_str(input: &str) -> Result<Self, InvalidTime> {
        let utc = input
            .strip_suffix('Z')
            .or_else(|| input.strip_suffix("+00:00"))
            .ok_or(InvalidTime)?;
        let (base, fraction) = utc.split_at_checked(19).ok_or(InvalidTime)?;
        if !fraction.is_empty() {
            let digits = fraction.strip_prefix('.').ok_or(InvalidTime)?;
            if !(1..=9).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(InvalidTime);
            }
        }
        if base.as_bytes().get(10) != Some(&b'T')
            || base.ends_with(":60")
            || !base.as_bytes()[0].is_ascii_digit()
        {
            return Err(InvalidTime);
        }
        let date = utc.parse::<DateTime>().map_err(|_| InvalidTime)?;
        let ms = date.duration_since(EPOCH).as_nanos().div_euclid(1_000_000);
        Self::from_unix_ms(i64::try_from(ms).map_err(|_| InvalidTime)?)
    }
}

impl fmt::Display for CotTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let date = EPOCH
            .checked_add(SignedDuration::from_millis(self.0))
            .map_err(|_| fmt::Error)?;
        write!(f, "{date:.3}Z")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic boundary cases, not peer captures.
    #[test]
    fn truncates_fractional_seconds_before_and_after_epoch() {
        for (input, ms, expected) in [
            (
                "1969-12-31T23:59:59.999999999Z",
                -1,
                "1969-12-31T23:59:59.999Z",
            ),
            ("1970-01-01T00:00:00+00:00", 0, "1970-01-01T00:00:00.000Z"),
            ("1970-01-01T00:00:00.1Z", 100, "1970-01-01T00:00:00.100Z"),
            (
                "1970-01-01T00:00:00.123999999Z",
                123,
                "1970-01-01T00:00:00.123Z",
            ),
            (
                "9999-12-31T23:59:59.999Z",
                253_402_300_799_999,
                "9999-12-31T23:59:59.999Z",
            ),
        ] {
            let time = input.parse::<CotTime>().unwrap();
            assert_eq!(time.unix_ms(), ms);
            assert_eq!(time.to_string(), expected);
            if ms < 0 {
                assert_eq!(u64::try_from(time), Err(InvalidTime));
            } else {
                assert_eq!(CotTime::try_from(u64::try_from(time).unwrap()), Ok(time));
            }
        }
    }

    #[test]
    fn rejects_unrepresentable_times() {
        for input in [
            "2025-02-29T00:00:00Z",
            "1970-01-01T00:00:00.1234567890Z",
            "1970-01-01T00:00:00+01:00",
            "1970-01-01T00:00:60Z",
        ] {
            assert_eq!(input.parse::<CotTime>(), Err(InvalidTime));
        }
        assert_eq!(CotTime::try_from(253_402_300_800_000_u64), Err(InvalidTime));
        assert_eq!(CotTime::try_from(u64::MAX), Err(InvalidTime));
    }
}
