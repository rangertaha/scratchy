//! The one reader of dates: what the `date` transform and a `date` prop's
//! type read a value with, and what the service's training and checks
//! compare a value a person stated with (`model::text::value`), so a date
//! training accepts is one the crawl reads, to the same instant.
//!
//! Given a `format` (`jiff`'s `strftime` syntax), a value must be in it:
//! with an offset in the format, the instant it names; without one, a time
//! of day read in the zone (UTC unless given), or a date alone read as
//! midnight there. Without a `format`, the whole text must be one of, in
//! turn:
//!
//! * RFC 3339 or ISO 8601 with an offset (`2026-09-24T08:00:00Z`,
//!   `2026-09-24 08:00+02:00`), and RFC 2822 (`Thu, 24 Sep 2026 08:00:00
//!   +0000`);
//! * a date and a time without an offset, read in the zone ([`DATE_TIMES`]:
//!   `2026-09-24T08:00`, `2026-09-24 08:00:00`);
//! * a date in numbers, year first ([`DATES`]: `2026-09-24`, `2026/09/24`,
//!   `2026.09.24`);
//! * a date with its month in words (`written_out`): `September 24,
//!   2026`, `24 Sep 2026`, `Sept 24, 2026`, `Sep. 24 2026`, `Thursday, 24th
//!   September 2026`: any case, a weekday's name, an ordinal's suffix
//!   (`24th`) and commas and dots left out, `Sept` read as `Sep`.
//!
//! Nothing guesses at an order of numbers (`09/10/2026`) that two
//! conventions read two ways, and text around a date (`Posted Sept 24,
//! 2026 by Jane`) is no date: the whole text must be one.
//!
//! A [`Reading`] is one `date` transform's `format` and zone: what a check
//! holding a value of the page to the instant a prop's transform made
//! reads that value with ([`Reading::agrees`]), at the coarser of the two
//! values' [`Precision`]s.

use jiff::civil::{Date, Time};
use jiff::fmt::temporal::Pieces;
use jiff::fmt::{rfc2822, strtime};
use jiff::tz::Offset;
use jiff::{Timestamp, ZonedDateTime};

/// Forms with an offset tried after RFC 3339 and RFC 2822, without a
/// `format`.
const ZONED: &[&str] = &[
    "%Y-%m-%dT%H:%M:%S%.f%z",
    "%Y-%m-%d %H:%M:%S%.f%z",
    "%Y-%m-%d %H:%M%z",
    "%Y-%m-%dT%H:%M:%S%.f%:z",
    "%Y-%m-%d %H:%M:%S%.f%:z",
    "%Y-%m-%d %H:%M%:z",
];

/// Date-and-time forms without an offset, read in the zone.
pub const DATE_TIMES: &[&str] = &[
    "%Y-%m-%dT%H:%M:%S%.f",
    "%Y-%m-%dT%H:%M",
    "%Y-%m-%d %H:%M:%S%.f",
    "%Y-%m-%d %H:%M",
];

/// Dates in numbers, year first, each read as midnight in the zone.
pub const DATES: &[&str] = &["%Y-%m-%d", "%Y/%m/%d", "%Y.%m.%d"];

/// The forms of a date with its month in words, once [`written_out`] has
/// made its words plain: `%b` reads a month's abbreviation, `%B` its full
/// name, in either case.
const WORDS: &[&str] = &["%b %d %Y", "%B %d %Y", "%d %b %Y", "%d %B %Y"];

/// The longest text read as a date with its month in words: one is
/// short, and the text is copied to be read.
const MAX_WRITTEN_BYTES: usize = 64;

/// Weekdays' names and abbreviations, left out of a date in words.
const WEEKDAYS: &[&str] = &[
    "mon",
    "monday",
    "tue",
    "tues",
    "tuesday",
    "wed",
    "wednesday",
    "thu",
    "thurs",
    "thursday",
    "fri",
    "friday",
    "sat",
    "saturday",
    "sun",
    "sunday",
];

/// A date read from text, as it was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dated {
    /// The day it names where it was written: `2026-09-24T23:00:00-05:00`
    /// is the 24th.
    pub day: Date,
    /// The time of day it names, if it names one (`00:00` is one); `None`
    /// for a date alone.
    pub time: Option<Time>,
    /// The instant it names: a time without an offset, or a date alone at
    /// midnight, in the zone it was read in.
    pub at: Timestamp,
    /// The offset it was written with (`Z` is UTC); `None` for a value
    /// with none, read in the zone.
    pub offset: Option<Offset>,
}

impl Dated {
    /// Whether it names a time of day, not a date alone.
    #[must_use]
    pub const fn is_timed(&self) -> bool {
        self.time.is_some()
    }

    /// How finely it names its moment, as written: a date alone, or a
    /// time of midnight, a day.
    #[must_use]
    pub fn precision(&self) -> Precision {
        self.time.map_or(Precision::Day, Precision::of)
    }

    /// The day `at` falls on where this value was written: in its offset,
    /// else in `zone`, the zone it was read in. The one rule for the day a
    /// value names, so its own [`Dated::day`] and another instant's are
    /// told in one offset: `2026-09-24T00:00:00+02:00` names the 24th, and
    /// so does its instant, `2026-09-23T22:00:00Z`, told here.
    #[must_use]
    pub fn day_of(&self, at: Timestamp, zone: Offset) -> Date {
        self.offset.unwrap_or(zone).to_datetime(at).date()
    }
}

/// How finely a value names its moment, coarsest first: two values are
/// compared at the coarser of theirs ([`Reading::agrees`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Precision {
    /// A day: a date alone, or a time of midnight.
    Day,
    /// A minute: a time whose seconds are none.
    Minute,
    /// A second, or finer.
    Second,
}

impl Precision {
    /// The precision `time` is written to: midnight a day, a whole minute
    /// a minute, anything else a second.
    #[must_use]
    pub fn of(time: Time) -> Self {
        if time == Time::midnight() {
            Self::Day
        } else if time.second() == 0 && time.subsec_nanosecond() == 0 {
            Self::Minute
        } else {
            Self::Second
        }
    }
}

/// How one `date` transform reads text: its `format`, if it has one, and
/// the zone a time without an offset is read in. The default is the
/// `date` type's own reading, no format and UTC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The one form a value must be in, if given.
    pub format: Option<String>,
    /// The offset a time without one is read in.
    pub zone: Offset,
}

impl Default for Reading {
    fn default() -> Self {
        Self {
            format: None,
            zone: Offset::UTC,
        }
    }
}

impl Reading {
    /// `text` read as this reading reads it ([`read_in`]).
    #[must_use]
    pub fn read(&self, text: &str) -> Option<Dated> {
        read_in(text, self.format.as_deref(), self.zone)
    }

    /// Whether `stated`, text another path read from the page this
    /// reading made `made` of, names `made`'s moment, compared at the
    /// coarser of the two values' precisions (`made`'s as the zone tells
    /// it, where the reading made it): by the day, the day `stated` names
    /// as written against `made`'s day, in the zone when `made` is a day
    /// (midnight there, what a date alone is made), else told where
    /// `stated` was written ([`Dated::day_of`]); by the minute or the
    /// second, the two instants. `stated` is read as this
    /// reading reads, in `format` when it is in it, else without one but
    /// in the zone: a page's structured data writes ISO 8601, not the
    /// form its text shows, but an offsetless time in it is in the site's
    /// zone as the text's is. `None` when `stated` is no date.
    ///
    /// So a `+09:00` page's `2026-09-24T08:00:00+09:00` agrees with the
    /// `2026-09-23T23:00:00Z` its prop holds, an offsetless
    /// `2026-09-24T08:00:00` with the `05:00Z` a `+03:00` reading made,
    /// seconds with a time its prop kept to the minute, and a midnight
    /// `2026-09-24T00:00:00+02:00` with the `2026-09-23T22:00:00Z` it
    /// names, which by the day in UTC is the 23rd.
    #[must_use]
    pub fn agrees(&self, stated: &str, made: Timestamp) -> Option<bool> {
        let stated = self
            .read(stated)
            .or_else(|| read_in(stated, None, self.zone))?;
        let local = self.zone.to_datetime(made);
        let made_precision = Precision::of(local.time());
        Some(match stated.precision().min(made_precision) {
            Precision::Day if made_precision == Precision::Day => stated.day == local.date(),
            Precision::Day => stated.day == stated.day_of(made, self.zone),
            Precision::Minute => {
                stated.at.as_second().div_euclid(60) == made.as_second().div_euclid(60)
            }
            Precision::Second => stated.at.as_second() == made.as_second(),
        })
    }
}

/// `text` read as a date without a format, a time or a date without an
/// offset read in UTC: see the module doc.
#[must_use]
pub fn read(text: &str) -> Option<Dated> {
    read_in(text, None, Offset::UTC)
}

/// `text` read as a date, in `format` when one is given, a time or a date
/// without an offset read in `zone`: see the module doc.
#[must_use]
pub fn read_in(text: &str, format: Option<&str>, zone: Offset) -> Option<Dated> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    match format {
        Some(format) => in_format(text, format, zone),
        None => temporal(text)
            .or_else(|| rfc2822::parse(text).ok().as_ref().map(of_zoned))
            .or_else(|| {
                ZONED
                    .iter()
                    .chain(DATE_TIMES)
                    .chain(DATES)
                    .find_map(|form| in_format(text, form, zone))
            })
            .or_else(|| written_out(text, zone)),
    }
}

/// `text` as RFC 3339 or ISO 8601 with an offset (`Z` among them).
fn temporal(text: &str) -> Option<Dated> {
    let at = text.parse::<Timestamp>().ok()?;
    let pieces = Pieces::parse(text).ok()?;
    let day = pieces.date();
    let time = pieces.time().unwrap_or_else(Time::midnight);
    // The offset is what lies between the civil time written and the
    // instant it names: `Z`, `+02:00` and `-00:00` alike.
    let civil = Offset::UTC.to_timestamp(day.to_datetime(time)).ok()?;
    let seconds = i32::try_from(civil.as_second().checked_sub(at.as_second())?).ok()?;
    Some(Dated {
        day,
        time: Some(time),
        at,
        offset: Some(Offset::from_seconds(seconds).ok()?),
    })
}

/// A zoned time as a [`Dated`] that names its time.
fn of_zoned(zoned: &ZonedDateTime) -> Dated {
    Dated {
        day: zoned.date(),
        time: Some(zoned.time()),
        at: zoned.timestamp(),
        offset: Some(zoned.offset()),
    }
}

/// `text` read in `format`: an instant when the format holds an offset, a
/// time of day or a date in `zone` when it does not.
///
/// A `%z` reads an offset with a colon (`+02:00`) as well as without one.
fn in_format(text: &str, format: &str, zone: Offset) -> Option<Dated> {
    let read = strtime::parse(format, text)
        .or_else(|err| {
            let colon = format.replace("%z", "%:z");
            if colon == format {
                Err(err)
            } else {
                strtime::parse(colon, text)
            }
        })
        .ok()?;
    let day = read.to_date().ok()?;
    let time = match read.hour() {
        Some(_) => Some(read.to_time().ok()?),
        None => None,
    };
    let at = if read.offset().is_some() {
        read.to_timestamp().ok()?
    } else {
        zone.to_timestamp(day.to_datetime(time.unwrap_or_else(Time::midnight)))
            .ok()?
    };
    Some(Dated {
        day,
        time,
        at,
        offset: read.offset(),
    })
}

/// A date with its month in words, read as midnight in `zone`: its words
/// lower-cased, commas and dots taken out, a weekday's name left out, an
/// ordinal's suffix taken off (`24th` is `24`) and `sept` read as `sep`;
/// the three words left must be a day, a month and a year in [`WORDS`].
fn written_out(text: &str, zone: Offset) -> Option<Dated> {
    if text.len() > MAX_WRITTEN_BYTES {
        return None;
    }
    let lowered = text.to_lowercase().replace([',', '.'], " ");
    let words: Vec<String> = lowered
        .split_whitespace()
        .filter(|word| !WEEKDAYS.contains(word))
        .map(|word| {
            let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
            if !digits.is_empty()
                && digits.chars().all(|c| c.is_ascii_digit())
                && matches!(&word[digits.len()..], "st" | "nd" | "rd" | "th")
            {
                digits.to_owned()
            } else if word == "sept" {
                "sep".to_owned()
            } else {
                word.to_owned()
            }
        })
        .collect();
    if words.len() != 3 {
        return None;
    }
    let date = words.join(" ");
    let day = WORDS
        .iter()
        .find_map(|format| Date::strptime(format, &date).ok())?;
    let at = zone.to_timestamp(day.to_datetime(Time::midnight())).ok()?;
    Some(Dated {
        day,
        time: None,
        at,
        offset: None,
    })
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::{Offset, Reading, read};

    /// Proves every form the module doc lists reads to its day, a date
    /// alone at midnight UTC and without a time, and text around a date,
    /// or numbers in an order two conventions read two ways, to none.
    #[test]
    fn dates_read_in_the_forms_pages_and_people_write() {
        for text in [
            "Sept 24, 2026",
            "Sep 24 2026",
            "Sep. 24 2026",
            "September 24, 2026",
            "september 24, 2026",
            "Thursday, 24th September 2026",
            "24 Sep 2026",
            "2026-09-24",
            "2026/09/24",
            "2026.09.24",
        ] {
            let read = read(text).unwrap_or_else(|| panic!("{text} is no date"));
            assert_eq!(read.day, date(2026, 9, 24), "{text}");
            assert!(!read.is_timed(), "{text}");
            assert_eq!(read.at.to_string(), "2026-09-24T00:00:00Z", "{text}");
        }
        for (text, at) in [
            ("2026-09-24T08:00:00Z", "2026-09-24T08:00:00Z"),
            ("2026-09-24 08:00", "2026-09-24T08:00:00Z"),
            ("2026-09-24T23:00:00-05:00", "2026-09-25T04:00:00Z"),
            ("Thu, 24 Sep 2026 08:00:00 +0000", "2026-09-24T08:00:00Z"),
        ] {
            let read = read(text).unwrap_or_else(|| panic!("{text} is no date"));
            assert_eq!(read.day, date(2026, 9, 24), "{text}");
            assert!(read.is_timed(), "{text}");
            assert_eq!(read.at.to_string(), at, "{text}");
        }
        for text in [
            "Quake hits coast",
            "24",
            "2026",
            "09/10/2026",
            "",
            "Posted Sept 24, 2026 by Jane",
            "2026-09-24 soon",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    /// `text`'s instant.
    fn instant(text: &str) -> jiff::Timestamp {
        text.parse()
            .unwrap_or_else(|err| panic!("{text} is no instant: {err}"))
    }

    /// Proves a stated value agrees with the instant a reading made of
    /// the same moment, whatever offset each is written in and at the
    /// coarser of their precisions, and a different moment does not.
    #[test]
    fn a_reading_holds_a_stated_value_to_the_instant_it_made() {
        let utc = Reading::default();
        let moscow = Reading {
            format: Some("%d.%m.%Y %H:%M".to_owned()),
            zone: Offset::constant(3),
        };
        for (reading, stated, made, agrees) in [
            (
                &utc,
                "2026-09-24T08:00:00+09:00",
                "2026-09-23T23:00:00Z",
                true,
            ),
            (&utc, "2026-09-24T08:00:00Z", "2026-09-24T08:00:00Z", true),
            (&moscow, "2026-09-24T08:00:00", "2026-09-24T05:00:00Z", true),
            (&moscow, "24.09.2026 08:00", "2026-09-24T05:00:00Z", true),
            (&utc, "2026-09-24T08:00:30Z", "2026-09-24T08:00:00Z", true),
            (
                &utc,
                "2026-09-24T08:00:00+09:00",
                "2026-09-24T00:00:00Z",
                true,
            ),
            (&utc, "2026-09-24T08:00:00Z", "2026-09-24T09:00:00Z", false),
            (&utc, "2026-09-24T08:00:30Z", "2026-09-24T08:00:31Z", false),
            (&utc, "2026-09-24", "2026-09-25T00:00:00Z", false),
            (
                &moscow,
                "2026-09-24T08:00:00",
                "2026-09-24T08:00:00Z",
                false,
            ),
        ] {
            assert_eq!(
                reading.agrees(stated, instant(made)),
                Some(agrees),
                "{stated} against {made} read in {reading:?}"
            );
        }
        assert_eq!(utc.agrees("Quake", instant("2026-09-24T08:00:00Z")), None);
    }

    /// Proves a stated midnight with an offset names its day where it was
    /// written, and agrees with the instant it names, however the reading's
    /// zone tells that instant's day; a timed value is held to its instant,
    /// and another day disagrees.
    ///
    /// The stated day was taken as written but the made instant's in the
    /// reading's zone: `2026-09-24T00:00:00+02:00` is `22:00Z` on the 23rd,
    /// and disagreed with itself.
    #[test]
    fn a_stated_midnight_names_its_day_in_its_offset() {
        let utc = Reading::default();
        let tokyo = Reading {
            format: None,
            zone: Offset::constant(9),
        };
        for (reading, stated, made, agrees) in [
            (
                &utc,
                "2026-09-24T00:00:00+02:00",
                "2026-09-23T22:00:00Z",
                true,
            ),
            (
                &utc,
                "2026-09-24T00:00:00-05:00",
                "2026-09-24T05:00:00Z",
                true,
            ),
            (
                &tokyo,
                "2026-09-24T00:00:00-05:00",
                "2026-09-24T05:00:00Z",
                true,
            ),
            (
                &utc,
                "2026-09-24T08:00:00+02:00",
                "2026-09-24T06:00:00Z",
                true,
            ),
            (
                &utc,
                "2026-09-24T00:00:00+02:00",
                "2026-09-24T22:00:00Z",
                false,
            ),
            (
                &utc,
                "2026-09-24T00:00:00-05:00",
                "2026-09-25T05:00:00Z",
                false,
            ),
            (
                &utc,
                "2026-09-24T08:00:00+02:00",
                "2026-09-24T08:00:00Z",
                false,
            ),
        ] {
            assert_eq!(
                reading.agrees(stated, instant(made)),
                Some(agrees),
                "{stated} against {made} read in {reading:?}"
            );
        }
        let stated = read("2026-09-24T00:00:00+02:00");
        assert_eq!(
            stated.map(|dated| (dated.day, dated.offset)),
            Some((date(2026, 9, 24), Some(Offset::constant(2))))
        );
    }
}
