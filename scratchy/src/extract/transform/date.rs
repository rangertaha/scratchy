//! The `date` transform: text read by the one date reader,
//! [`crate::extract::date`], in the transform's `format` and `timezone`
//! when given, and written as RFC 3339 in UTC, `2026-10-28T10:00:00Z`, its
//! fraction of a second as short as it can be written. A `date` prop's
//! type reads text no transform turned into one the same way ([`parse`]).

use jiff::Timestamp;
use jiff::fmt::strtime;
use jiff::tz::Offset;
use serde_json::Value;

use super::{Context, Each, Entry, Params, PerValue, Transform, takes_text};
use crate::extract::date;
use crate::extract::types::Shape;

/// The `date` transform in the catalogue.
pub(crate) const ENTRY: Entry = Entry {
    name: "date",
    params: &[("format", false), ("timezone", false)],
    does: "text to an RFC 3339 instant",
    factory,
};

/// `date {format?, timezone?}`, built.
fn factory(params: Params<'_>) -> Result<Box<dyn Transform>, String> {
    let format = params.text("format")?.map(ToOwned::to_owned);
    if let Some(format) = &format
        && !reads_a_date(format)
    {
        return Err("its `format` is not a strftime format a date is read in".to_owned());
    }
    let zone = match params.text("timezone")? {
        None => Offset::UTC,
        Some(zone) => offset(zone).ok_or("its `timezone` is not an offset such as +02:00")?,
    };
    Ok(Box::new(PerValue(ToDate(date::Reading { format, zone }))))
}

/// Whether `format` is one a date can be read in: a fixed instant written
/// in it reads back, with its day. An unknown or a format-only directive
/// (`%c`, `%Z`), or a format with no day in it (`%H:%M`, `%Q`), is not.
fn reads_a_date(format: &str) -> bool {
    let sample =
        Timestamp::constant(1_793_183_445, 0).to_zoned_datetime(Offset::UTC.to_time_zone());
    !format.trim().is_empty()
        && strtime::format(format, &sample)
            .and_then(|written| strtime::parse(format, written))
            .and_then(|read| read.to_date())
            .is_ok()
}

/// `text` as an offset: `Z`, `UTC`, or `+02:00`/`-0500`/`+02`.
fn offset(text: &str) -> Option<Offset> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("z") || text.eq_ignore_ascii_case("utc") {
        return Some(Offset::UTC);
    }
    ["%:::z", "%z"]
        .iter()
        .find_map(|form| strtime::parse(form, text).ok()?.offset())
}

/// What `date` does to one value: its text read as its reading reads.
#[derive(Debug)]
struct ToDate(date::Reading);

impl Each for ToDate {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        takes_text(input)?;
        match input {
            Shape::Number | Shape::Bool => Err("takes text, and is given a number or a bool"),
            _ => Ok(Shape::Date),
        }
    }

    fn each(&self, value: Value, _: &Context<'_>) -> Result<Value, &'static str> {
        let Value::String(text) = value else {
            return Err("is not text a date is read from");
        };
        parse(&text, &self.0)
            .map(Value::String)
            .ok_or(if self.0.format.is_some() {
                "is not a date in the format given"
            } else {
                "is not a date"
            })
    }

    fn reads_dates(&self) -> Option<&date::Reading> {
        Some(&self.0)
    }
}

/// `text` as an RFC 3339 instant in UTC, read by `reading`, or `None`
/// when it is no date.
#[must_use]
pub(crate) fn parse(text: &str, reading: &date::Reading) -> Option<String> {
    reading.read(text).map(|read| read.at.to_string())
}
