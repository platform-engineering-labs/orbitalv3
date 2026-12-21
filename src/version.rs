//! Versions: a semantic version and, for a build, the time it was built.

use crate::{Error, Result};
use std::{cmp::Ordering, fmt, str::FromStr};

/// A version: `1.2.3`, `1.2.3-rc.1`, `1.2.3_20261221T093000Z`.
///
/// The derived order is the one in `Design.md`: by release, then build time,
/// then build metadata. Use [`Version::cmp_release`] to compare releases only.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// The pre-release identifiers, joined by dots. Empty for none.
    pre: String,
    /// The build metadata identifiers, joined by dots. Empty for none.
    build: String,
    /// When this build was made. A version without one stands for a release.
    pub build_time: Option<BuildTime>,
}

impl Version {
    /// A release version with no pre-release, build metadata or build time.
    pub fn new(major: u64, minor: u64, patch: u64) -> Version {
        Version {
            major,
            minor,
            patch,
            pre: String::new(),
            build: String::new(),
            build_time: None,
        }
    }

    /// The pre-release, like `rc.1`. Empty for none.
    pub fn pre_release(&self) -> &str {
        &self.pre
    }

    /// The build metadata, like `build.42`. Empty for none.
    pub fn build_metadata(&self) -> &str {
        &self.build
    }

    /// This version as a build made at `time`.
    pub fn at(mut self, time: BuildTime) -> Version {
        self.build_time = Some(time);
        self
    }

    /// The semantic version alone, without the build time: `1.2.3-rc.1+build.42`.
    pub fn semver(&self) -> String {
        let mut out = format!("{}.{}.{}", self.major, self.minor, self.patch);
        if !self.pre.is_empty() {
            out.push('-');
            out.push_str(&self.pre);
        }
        if !self.build.is_empty() {
            out.push('+');
            out.push_str(&self.build);
        }
        out
    }

    /// Compare the releases of two versions: major, minor, patch and
    /// pre-release, without regard to build time or build metadata.
    pub fn cmp_release(&self, other: &Version) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| cmp_pre(&self.pre, &other.pre))
    }

    /// Whether two versions are the same release.
    pub fn same_release(&self, other: &Version) -> bool {
        self.cmp_release(other) == Ordering::Equal
    }

    /// Whether two versions are the same build: the same release, built at the
    /// same time. Two versions without a build time are not builds at all.
    pub fn same_build(&self, other: &Version) -> bool {
        self.same_release(other) && self.build_time.is_some() && self.build_time == other.build_time
    }

    /// Compare by release and then build time, without regard to build metadata.
    pub(crate) fn cmp_build(&self, other: &Version) -> Ordering {
        self.cmp_release(other)
            .then_with(|| self.build_time.cmp(&other.build_time))
    }
}

/// Compare two pre-releases. None is after any.
fn cmp_pre(a: &str, b: &str) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        (false, false) => {}
    }
    let (mut left, mut right) = (a.split('.'), b.split('.'));
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (numeric(x), numeric(y)) {
                    // both are digits without leading zeros: the longer is the larger
                    (true, true) => x.len().cmp(&y.len()).then_with(|| x.cmp(y)),
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    (false, false) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

fn numeric(identifier: &str) -> bool {
    identifier.bytes().all(|b| b.is_ascii_digit())
}

impl Ord for Version {
    fn cmp(&self, other: &Version) -> Ordering {
        self.cmp_build(other)
            // only to make the order total: build metadata says nothing about which is newer
            .then_with(|| self.build.cmp(&other.build))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Version) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl FromStr for Version {
    type Err = Error;

    fn from_str(text: &str) -> Result<Version> {
        let bad = |why| Error::InvalidVersion(text.to_string(), why);

        let (semver, build_time) = match text.split_once('_') {
            Some((semver, time)) => {
                let time = BuildTime::parse(time)
                    .ok_or_else(|| bad("the build time must be YYYYMMDDTHHMMSSZ"))?;
                (semver, Some(time))
            }
            None => (text, None),
        };
        let (rest, build) = match semver.split_once('+') {
            Some((rest, build)) => (rest, build),
            None => (semver, ""),
        };
        let (core, pre) = match rest.split_once('-') {
            Some((core, pre)) => (core, pre),
            None => (rest, ""),
        };
        // an empty pre-release or build metadata after its sign is not "none"
        if semver.contains('+') && build.is_empty() || rest.contains('-') && pre.is_empty() {
            return Err(bad("an empty pre-release or build metadata"));
        }

        let mut numbers = core.split('.');
        let mut number = || -> Result<u64> {
            let part = numbers
                .next()
                .ok_or_else(|| bad("must be major.minor.patch"))?;
            if part.is_empty() || !numeric(part) {
                return Err(bad("major, minor and patch must be digits"));
            }
            if part.len() > 1 && part.starts_with('0') {
                return Err(bad("a number has a leading zero"));
            }
            part.parse().map_err(|_| bad("a number is too large"))
        };
        let (major, minor, patch) = (number()?, number()?, number()?);
        if numbers.next().is_some() {
            return Err(bad("must be major.minor.patch"));
        }

        let identifiers = |list: &str, leading_zeros: bool| {
            list.split('.').all(|identifier| {
                !identifier.is_empty()
                    && identifier
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    && (leading_zeros
                        || !(numeric(identifier)
                            && identifier.len() > 1
                            && identifier.starts_with('0')))
            })
        };
        if !pre.is_empty() && !identifiers(pre, false) {
            return Err(bad("a pre-release identifier is not valid"));
        }
        if !build.is_empty() && !identifiers(build, true) {
            return Err(bad("a build metadata identifier is not valid"));
        }

        Ok(Version {
            major,
            minor,
            patch,
            pre: pre.to_string(),
            build: build.to_string(),
            build_time,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.semver())?;
        if let Some(time) = &self.build_time {
            write!(f, "_{time}")?;
        }
        Ok(())
    }
}

/// When a build was made, in UTC to the second: `20261221T093000Z`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BuildTime {
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
}

impl BuildTime {
    /// A build time from its parts, or `None` if they are not a real date and
    /// time: the year at most 9999, the hour below 24, the minute and second
    /// below 60.
    pub fn new(
        year: u16,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
    ) -> Option<BuildTime> {
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        if year > 9999 || day == 0 || day > days || hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        Some(BuildTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        })
    }

    /// The build time for a count of seconds since 1970-01-01T00:00:00Z, or
    /// `None` outside the years 0 to 9999.
    pub fn from_unix_seconds(seconds: i64) -> Option<BuildTime> {
        let days = seconds.div_euclid(86_400);
        let in_day = seconds.rem_euclid(86_400);

        // days since 0000-03-01, then the civil date; after Howard Hinnant's
        // "chrono-Compatible Low-Level Date Algorithms"
        let shifted = days.checked_add(719_468)?;
        let era = shifted.div_euclid(146_097);
        let day_of_era = shifted.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);

        BuildTime::new(
            u16::try_from(year).ok()?,
            month as u8,
            day as u8,
            (in_day / 3_600) as u8,
            (in_day % 3_600 / 60) as u8,
            (in_day % 60) as u8,
        )
    }

    fn parse(text: &str) -> Option<BuildTime> {
        let bytes = text.as_bytes();
        if bytes.len() != 16 || bytes[8] != b'T' || bytes[15] != b'Z' {
            return None;
        }
        let number = |range: std::ops::Range<usize>| -> Option<u16> {
            let digits = &text.as_bytes()[range];
            if !digits.iter().all(u8::is_ascii_digit) {
                return None;
            }
            Some(
                digits
                    .iter()
                    .fold(0u16, |n, digit| n * 10 + u16::from(digit - b'0')),
            )
        };
        BuildTime::new(
            number(0..4)?,
            number(4..6)? as u8,
            number(6..8)? as u8,
            number(9..11)? as u8,
            number(11..13)? as u8,
            number(13..15)? as u8,
        )
    }
}

impl FromStr for BuildTime {
    type Err = Error;

    fn from_str(text: &str) -> Result<BuildTime> {
        BuildTime::parse(text).ok_or_else(|| {
            Error::InvalidVersion(text.to_string(), "the build time must be YYYYMMDDTHHMMSSZ")
        })
    }
}

impl fmt::Display for BuildTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_seconds_are_civil_dates() {
        for (seconds, want) in [
            (0, "19700101T000000Z"),
            (-1, "19691231T235959Z"),
            (951_782_400, "20000229T000000Z"),
            (1_798_018_200, "20261223T093000Z"),
            (253_402_300_799, "99991231T235959Z"),
            (-62_167_219_200, "00000101T000000Z"),
        ] {
            assert_eq!(
                BuildTime::from_unix_seconds(seconds).unwrap().to_string(),
                want
            );
        }
        assert!(BuildTime::from_unix_seconds(253_402_300_800).is_none());
        assert!(BuildTime::from_unix_seconds(-62_167_219_201).is_none());
        assert!(BuildTime::from_unix_seconds(i64::MAX).is_none());
        assert!(BuildTime::from_unix_seconds(i64::MIN).is_none());
    }
}
