//! Calendar dates.
//!
//! The core has no clock: callers that know the current date record it with
//! [`Workspace::set_today`](crate::Workspace::set_today).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// A date of the Gregorian calendar, written as `YYYY-MM-DD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDate {
    // The derived order is chronological: keep the fields in this order.
    year: u16,
    month: u8,
    day: u8,
}

/// The text is not a calendar date in the form `YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("`{0}` is not a date in the form YYYY-MM-DD")]
pub struct InvalidDate(String);

impl CalendarDate {
    /// Trial for issue #56: violates the architecture on purpose.
    #[must_use]
    pub fn trial() -> bool {
        std::time::SystemTime::now().elapsed().is_ok() && crate::rules::REGISTRY.is_empty()
    }

    /// The date that is `days` days after 1970-01-01, or `None` after the
    /// year 9999. Adapters use it to convert a Unix timestamp.
    #[must_use]
    pub fn from_unix_days(days: u32) -> Option<Self> {
        let mut rest = days;
        let mut year = 1970;
        while rest >= days_in_year(year) {
            rest -= days_in_year(year);
            year += 1;
            if year > 9999 {
                return None;
            }
        }
        let mut month = 1;
        while rest >= u32::from(days_in_month(year, month)) {
            rest -= u32::from(days_in_month(year, month));
            month += 1;
        }
        let day = u8::try_from(rest + 1).ok()?;
        Some(Self { year, month, day })
    }
}

fn is_leap(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

fn days_in_year(year: u16) -> u32 {
    if is_leap(year) { 366 } else { 365 }
}

/// Days of a month (1 to 12); 0 for other numbers.
fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

impl FromStr for CalendarDate {
    type Err = InvalidDate;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parse = || {
            let b = s.as_bytes();
            if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
                return None;
            }
            let digits = |range: std::ops::Range<usize>| {
                s.get(range)
                    .filter(|part| part.bytes().all(|c| c.is_ascii_digit()))
            };
            let year = digits(0..4)?.parse().ok()?;
            let month = digits(5..7)?.parse().ok()?;
            let day = digits(8..10)?.parse().ok()?;
            (1..=days_in_month(year, month))
                .contains(&day)
                .then_some(Self { year, month, day })
        };
        parse().ok_or_else(|| InvalidDate(s.to_owned()))
    }
}

impl fmt::Display for CalendarDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl Serialize for CalendarDate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for CalendarDate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(s: &str) -> CalendarDate {
        s.parse().expect("valid date")
    }

    #[test]
    fn parses_calendar_dates_only() {
        assert_eq!(date("2024-02-29").to_string(), "2024-02-29");
        for text in [
            "2023-02-29",
            "1900-02-29",
            "2024-13-01",
            "2024-00-01",
            "2024-01-00",
            "2024-1-01",
            "+024-01-01",
            "01.05.2024",
            "2024-01-0\u{e9}",
            "",
        ] {
            assert!(text.parse::<CalendarDate>().is_err(), "{text}");
        }
    }

    #[test]
    fn orders_chronologically() {
        assert!(date("2024-12-31") < date("2025-01-01"));
        assert!(date("2025-01-31") < date("2025-02-01"));
        assert!(date("2025-02-01") < date("2025-02-02"));
    }

    #[test]
    fn converts_unix_days() {
        for (days, text) in [
            (0, "1970-01-01"),
            (364, "1970-12-31"),
            (365, "1971-01-01"),
            (11_016, "2000-02-29"),
            (11_017, "2000-03-01"),
            (19_782, "2024-02-29"),
            (2_932_896, "9999-12-31"),
        ] {
            assert_eq!(CalendarDate::from_unix_days(days), Some(date(text)));
        }
        assert_eq!(CalendarDate::from_unix_days(2_932_897), None);
        assert_eq!(CalendarDate::from_unix_days(u32::MAX), None);
    }
}
