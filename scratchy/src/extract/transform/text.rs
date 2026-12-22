//! The transforms of one value at a time that read text: `number`, `bool`,
//! `trim`, `lower`, `upper`, `strip_html`, `absolute_url`, `replace` and
//! `truncate`.

use regex::Regex;
use serde_json::Value;

use super::{Context, Each, Entry, Params, PerValue, takes_text, text_of};
use crate::extract::MAX_VALUE_BYTES;
use crate::extract::types::{Shape, parse_number};

/// The most characters `truncate` may keep.
const MAX_CHARS: u64 = 1_000_000;

/// `number {decimal?, thousands?}`.
pub(crate) const NUMBER: Entry = Entry {
    name: "number",
    params: &[("decimal", false), ("thousands", false)],
    does: "text to a number",
    factory: |params| {
        let decimal = params.character("decimal")?.unwrap_or('.');
        let thousands = params.character("thousands")?.unwrap_or(',');
        if decimal == thousands {
            return Err("its `decimal` and `thousands` must differ".to_owned());
        }
        Ok(Box::new(PerValue(ToNumber { decimal, thousands })))
    },
};

/// What `number` does to one value.
#[derive(Debug)]
struct ToNumber {
    decimal: char,
    thousands: char,
}

impl Each for ToNumber {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        takes_text(input)?;
        match input {
            Shape::Date => Err("takes text, and is given a date"),
            _ => Ok(Shape::Number),
        }
    }

    fn each(&self, value: Value, _: &Context<'_>) -> Result<Value, &'static str> {
        match value {
            Value::Number(number) => Ok(Value::Number(number)),
            Value::String(text) => parse_number(&text, self.decimal, self.thousands)
                .map(Value::Number)
                .ok_or("holds no number"),
            _ => Err("is not text a number is read from"),
        }
    }
}

/// `bool`.
pub(crate) const BOOL: Entry = Entry {
    name: "bool",
    params: &[],
    does: "yes/no words to true or false",
    factory: |_| Ok(Box::new(PerValue(ToBool))),
};

/// What `bool` does to one value.
#[derive(Debug)]
struct ToBool;

impl Each for ToBool {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        takes_text(input)?;
        Ok(Shape::Bool)
    }

    fn each(&self, value: Value, _: &Context<'_>) -> Result<Value, &'static str> {
        let refused = "is not a yes or a no";
        match value {
            Value::Bool(flag) => Ok(Value::Bool(flag)),
            Value::Number(number) => match number.as_i64() {
                Some(1) => Ok(Value::Bool(true)),
                Some(0) => Ok(Value::Bool(false)),
                _ => Err(refused),
            },
            Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => Ok(Value::Bool(true)),
                "false" | "no" | "off" | "0" => Ok(Value::Bool(false)),
                _ => Err(refused),
            },
            _ => Err(refused),
        }
    }
}

/// A transform of text to text by a plain function: `trim`, `lower`,
/// `upper`, `strip_html`.
#[derive(Debug)]
struct TextFn(fn(&str) -> String);

impl Each for TextFn {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        takes_text(input)?;
        Ok(Shape::Text)
    }

    fn each(&self, value: Value, _: &Context<'_>) -> Result<Value, &'static str> {
        text_of(&value)
            .map(|text| Value::String((self.0)(&text)))
            .ok_or("is not text")
    }
}

/// `trim`.
pub(crate) const TRIM: Entry = Entry {
    name: "trim",
    params: &[],
    does: "the text's ends trimmed",
    factory: |_| Ok(Box::new(PerValue(TextFn(|text| text.trim().to_owned())))),
};

/// `lower`.
pub(crate) const LOWER: Entry = Entry {
    name: "lower",
    params: &[],
    does: "the text in lower case",
    factory: |_| Ok(Box::new(PerValue(TextFn(str::to_lowercase)))),
};

/// `upper`.
pub(crate) const UPPER: Entry = Entry {
    name: "upper",
    params: &[],
    does: "the text in upper case",
    factory: |_| Ok(Box::new(PerValue(TextFn(str::to_uppercase)))),
};

/// `strip_html`.
pub(crate) const STRIP_HTML: Entry = Entry {
    name: "strip_html",
    params: &[],
    does: "markup taken out of text",
    factory: |_| Ok(Box::new(PerValue(TextFn(strip_html)))),
};

/// `text` as [`crate::text::markup_to_text`] reads it: every tag taken
/// out, a bare `<` kept, every entity decoded and runs of whitespace one
/// space, trimmed.
fn strip_html(text: &str) -> String {
    crate::text::markup_to_text(text)
}

/// `absolute_url`.
pub(crate) const ABSOLUTE_URL: Entry = Entry {
    name: "absolute_url",
    params: &[],
    does: "a URL resolved against the page's base",
    factory: |_| Ok(Box::new(PerValue(Absolute))),
};

/// What `absolute_url` does to one value.
#[derive(Debug)]
struct Absolute;

impl Each for Absolute {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        takes_text(input)?;
        Ok(Shape::Text)
    }

    fn each(&self, value: Value, context: &Context<'_>) -> Result<Value, &'static str> {
        let Value::String(text) = value else {
            return Err("is not text");
        };
        let text = text.trim();
        // `#top` names a place on the page itself, not another resource:
        // resolved, it would be the page's own URL.
        if text.starts_with('#') {
            return Err("names only a place on the page itself");
        }
        crate::host::join(context.base, text)
            .map(|url| Value::String(url.to_string()))
            .map_err(|_| "is not a URL")
    }
}

/// `replace {pattern, with}`.
pub(crate) const REPLACE: Entry = Entry {
    name: "replace",
    params: &[("pattern", true), ("with", true)],
    does: "a regular expression's matches replaced",
    factory: |params: Params<'_>| {
        let pattern = crate::extract::compile::regex(params.required_text("pattern")?)
            .map_err(|why| format!("its `pattern` {why}"))?;
        let with = params.required_text("with")?.to_owned();
        Ok(Box::new(PerValue(Replace { pattern, with })))
    },
};

/// What `replace` does to one value.
#[derive(Debug)]
struct Replace {
    pattern: Regex,
    /// What each match becomes; `$1` and `$name` name its groups.
    with: String,
}

impl Each for Replace {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        takes_text(input)?;
        Ok(Shape::Text)
    }

    fn each(&self, value: Value, _: &Context<'_>) -> Result<Value, &'static str> {
        const TOO_LONG: &str = "is longer than one value may be once replaced";
        let text = text_of(&value).ok_or("is not text")?;
        // A `with` longer than its matches grows the value; it is held to
        // what one value may hold, as text read from the page is. The
        // bound is checked match by match, not on the whole once made: a
        // pattern matching at every position with a long `with` would
        // otherwise be built first, gigabytes of it.
        let mut replaced = String::new();
        let mut copied = 0;
        for captures in self.pattern.captures_iter(&text) {
            let Some(whole) = captures.get(0) else {
                continue;
            };
            replaced.push_str(&text[copied..whole.start()]);
            captures.expand(&self.with, &mut replaced);
            copied = whole.end();
            if replaced.len() > MAX_VALUE_BYTES {
                return Err(TOO_LONG);
            }
        }
        replaced.push_str(&text[copied..]);
        if replaced.len() > MAX_VALUE_BYTES {
            return Err(TOO_LONG);
        }
        Ok(Value::String(replaced))
    }
}

/// `truncate {chars}`.
pub(crate) const TRUNCATE: Entry = Entry {
    name: "truncate",
    params: &[("chars", true)],
    does: "text cut to so many characters",
    factory: |params: Params<'_>| {
        let chars = params.count("chars", MAX_CHARS)?;
        Ok(Box::new(PerValue(Truncate(chars))))
    },
};

/// What `truncate` does to one value: at most this many characters.
#[derive(Debug)]
struct Truncate(usize);

impl Each for Truncate {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        takes_text(input)?;
        Ok(Shape::Text)
    }

    fn each(&self, value: Value, _: &Context<'_>) -> Result<Value, &'static str> {
        let text = text_of(&value).ok_or("is not text")?;
        Ok(Value::String(text.chars().take(self.0).collect()))
    }
}
