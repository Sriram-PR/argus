//! Moments in time and the local clock, on jiff. Times are saved as RFC 3339 text; files written by
//! earlier versions (local time with an offset, such as `2026-12-31T18:51:22+11:00`) read the same.

use jiff::{tz::TimeZone, SignedDuration, Timestamp};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Time(Timestamp);

/// A length of time, possibly negative.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Dur(SignedDuration);

pub type Date = jiff::civil::Date;

impl Time {
    pub fn now() -> Self {
        Time(Timestamp::now())
    }

    pub fn parse(s: &str) -> Option<Self> {
        s.trim().parse::<Timestamp>().ok().map(Time)
    }

    pub fn from_system(t: std::time::SystemTime) -> Option<Self> {
        Timestamp::try_from(t).ok().map(Time)
    }

    /// A moment on this PC's clock.
    #[cfg(test)]
    pub fn local(year: i16, month: i8, day: i8, hour: i8, minute: i8, second: i8) -> Self {
        Self::try_local(year, month, day, hour, minute, second).expect("a valid local time")
    }

    /// A moment on this PC's clock, or None for a date that doesn't exist, such as 31 February.
    pub fn try_local(year: i16, month: i8, day: i8, hour: i8, minute: i8, second: i8) -> Option<Self> {
        let d = jiff::civil::Date::new(year, month, day).ok()?;
        let t = jiff::civil::Time::new(hour, minute, second, 0).ok()?;
        d.to_datetime(t).to_zoned_datetime(TimeZone::system()).ok().map(|z| Time(z.timestamp()))
    }

    fn zoned(&self) -> jiff::ZonedDateTime {
        self.0.to_zoned_datetime(TimeZone::system())
    }

    /// Local time in strftime form, such as `%d %b %H:%M`.
    pub fn format(&self, f: &str) -> String {
        let z = self.zoned();
        let mut out = String::new();
        if write!(out, "{}", z.strftime(f)).is_err() {
            out = z.to_string();
        }
        out
    }

    pub fn date(&self) -> Date {
        self.zoned().date()
    }
}

impl Dur {
    pub const ZERO: Dur = Dur(SignedDuration::ZERO);
    pub fn milliseconds(n: i64) -> Self {
        Dur(SignedDuration::from_millis(n))
    }
    pub fn seconds(n: i64) -> Self {
        Dur(SignedDuration::from_secs(n))
    }
    pub fn minutes(n: i64) -> Self {
        Dur(SignedDuration::from_mins(n))
    }
    pub fn hours(n: i64) -> Self {
        Dur(SignedDuration::from_hours(n))
    }
    pub fn days(n: i64) -> Self {
        Dur(SignedDuration::from_hours(n * 24))
    }
    pub fn num_minutes(&self) -> i64 {
        self.0.as_mins()
    }
    pub fn num_hours(&self) -> i64 {
        self.0.as_hours()
    }
    pub fn num_days(&self) -> i64 {
        self.0.as_hours() / 24
    }
}

impl std::ops::Add<Dur> for Time {
    type Output = Time;
    fn add(self, d: Dur) -> Time {
        Time(self.0.checked_add(d.0).unwrap_or(if d.0.is_negative() { Timestamp::MIN } else { Timestamp::MAX }))
    }
}

impl std::ops::Sub<Dur> for Time {
    type Output = Time;
    fn sub(self, d: Dur) -> Time {
        self + Dur(-d.0)
    }
}

impl std::ops::Sub<Time> for Time {
    type Output = Dur;
    fn sub(self, other: Time) -> Dur {
        Dur(self.0.duration_since(other.0))
    }
}

impl Serialize for Time {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0.to_string())
    }
}

impl<'de> Deserialize<'de> for Time {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Time::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("not a time: {s}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_chrono_wrote() {
        let t = Time::parse("2026-12-31T18:51:22.157601800+11:00").unwrap();
        assert_eq!(t, Time::parse("2026-12-31T07:51:22.1576018Z").unwrap());
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Time>(&json).unwrap(), t);
        assert!(Time::parse("yesterday").is_none());
    }

    #[test]
    fn arithmetic_and_formats() {
        let t = Time::local(2027, 1, 5, 9, 7, 3);
        assert_eq!((t + Dur::hours(50) - t).num_days(), 2);
        assert_eq!((t - (t + Dur::minutes(90))).num_minutes(), -90);
        assert_eq!(t.format("%d %b %H:%M"), "05 Jan 09:07");
        assert_eq!(t.format("%a %d %b %H:%M"), "Tue 05 Jan 09:07");
        assert_eq!(t.format("%Y%m%d-%H%M%S"), "20270105-090703");
        assert_eq!(t.format("%Y-%m-%dT%H:%M:%S"), "2027-01-05T09:07:03");
        assert_eq!(t.format("%d %b %Y %H:%M:%S"), "05 Jan 2027 09:07:03");
        assert_eq!(t.format("%H:%M:%S%.3f"), "09:07:03.000");
        assert_eq!(t.date().to_string(), "2027-01-05");
    }

    #[test]
    fn reads_the_formats_argus_meets() {
        let utc = Time::parse("2026-12-31T07:51:22Z").unwrap();
        for same in ["2026-12-31T18:51:22+11:00", "2026-12-31T02:51:22-05:00", "2026-12-31T07:51:22.000Z", " 2026-12-31T07:51:22Z\n", "2026-12-31T07:51:22+00:00"] {
            assert_eq!(Time::parse(same), Some(utc), "{same}");
        }
        assert!(Time::parse("2026-12-31T07:51:22.5Z").unwrap() > utc);
        // Without an offset the moment is unknown, so it isn't guessed.
        for bad in ["", "2026-12-31", "2026-12-31T07:51:22", "2026-13-01T00:00:00Z", "31 Dec 2026"] {
            assert!(Time::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn saved_as_utc_text() {
        let t = Time::parse("2026-12-31T18:51:22.5+11:00").unwrap();
        assert_eq!(serde_json::to_string(&t).unwrap(), "\"2026-12-31T07:51:22.5Z\"");
        assert!(serde_json::from_str::<Time>("\"soon\"").unwrap_err().to_string().contains("not a time: soon"));
        assert_eq!(serde_json::from_str::<Option<Time>>("null").unwrap(), None);
    }

    #[test]
    fn extremes_saturate_instead_of_panicking() {
        let t = Time::parse("2027-01-01T00:00:00Z").unwrap();
        assert!(t + Dur::days(10_000_000) > t);
        assert!(t - Dur::days(10_000_000) < t);
        assert_eq!((t - Dur::hours(50) - t).num_days(), -2);
        assert!(!t.format("%Q").is_empty(), "a bad format falls back to plain text");
    }
}
