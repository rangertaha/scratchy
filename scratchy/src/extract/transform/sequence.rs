//! The transforms of a stage's values all at once: `split`, `join`,
//! `first`, `last` and `default`.

use serde_json::Value;

use super::{Applied, Context, Entry, Params, Transform, takes_text, text_of};
use crate::extract::types::Shape;

/// `split {on}`.
pub(crate) const SPLIT: Entry = Entry {
    name: "split",
    params: &[("on", true)],
    does: "text into its parts, each a value",
    factory: |params: Params<'_>| {
        let on = params.required_text("on")?;
        if on.is_empty() {
            return Err("its `on` must not be empty".to_owned());
        }
        Ok(Box::new(Split(on.to_owned())))
    },
};

/// What `split` does: each text value into its parts, trimmed, the empty
/// ones left out.
#[derive(Debug)]
struct Split(String);

impl Transform for Split {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        takes_text(input)?;
        Ok(Shape::Text)
    }

    fn apply(&self, values: Vec<Value>, _: &Context<'_>) -> Applied {
        let mut applied = Applied::default();
        for value in values {
            let Some(text) = text_of(&value) else {
                applied.refused.push((value, "is not text"));
                continue;
            };
            applied.values.extend(
                text.split(self.0.as_str())
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(|part| Value::String(part.to_owned())),
            );
        }
        applied
    }
}

/// `join {with}`.
pub(crate) const JOIN: Entry = Entry {
    name: "join",
    params: &[("with", true)],
    does: "every value into one text",
    factory: |params: Params<'_>| Ok(Box::new(Join(params.required_text("with")?.to_owned()))),
};

/// What `join` does: every value's text, a list value's elements each,
/// joined by its text, a blank one left out (a blank value stays blank:
/// the module doc of `transform`).
#[derive(Debug)]
struct Join(String);

impl Transform for Join {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        match input {
            Shape::Dict => Err("joins text, and is given a dict"),
            _ => Ok(Shape::Text),
        }
    }

    fn whole(&self) -> bool {
        true
    }

    fn apply(&self, values: Vec<Value>, _: &Context<'_>) -> Applied {
        let mut applied = Applied::default();
        let mut parts = Vec::new();
        for value in values {
            let items = match value {
                Value::Array(items) => items,
                other => vec![other],
            };
            for item in items {
                match text_of(&item) {
                    Some(text) if text.trim().is_empty() => {}
                    Some(text) => parts.push(text),
                    None => applied.refused.push((item, "is not text")),
                }
            }
        }
        if !parts.is_empty() {
            applied.values.push(Value::String(parts.join(&self.0)));
        }
        applied
    }
}

/// `first`.
pub(crate) const FIRST: Entry = Entry {
    name: "first",
    params: &[],
    does: "the first value",
    factory: |_| Ok(Box::new(Pick { last: false })),
};

/// `last`.
pub(crate) const LAST: Entry = Entry {
    name: "last",
    params: &[],
    does: "the last value",
    factory: |_| Ok(Box::new(Pick { last: true })),
};

/// What `first` and `last` do: one value of them all, the others left.
#[derive(Debug)]
struct Pick {
    last: bool,
}

impl Transform for Pick {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        Ok(input.clone())
    }

    fn whole(&self) -> bool {
        self.last
    }

    fn apply(&self, mut values: Vec<Value>, _: &Context<'_>) -> Applied {
        let picked = if self.last {
            values.pop()
        } else {
            values.into_iter().next()
        };
        Applied {
            values: picked.into_iter().collect(),
            refused: Vec::new(),
        }
    }
}

/// `default {value}`.
pub(crate) const DEFAULT: Entry = Entry {
    name: "default",
    params: &[("value", true)],
    does: "a value when the stage found none",
    factory: |params: Params<'_>| Ok(Box::new(Fallback(params.value("value")?.clone()))),
};

/// What `default` does: its value, when there is no other.
#[derive(Debug)]
struct Fallback(Value);

impl Transform for Fallback {
    fn output(&self, input: &Shape) -> Result<Shape, &'static str> {
        let own = match &self.0 {
            Value::String(_) => Shape::Text,
            Value::Number(_) => Shape::Number,
            Value::Bool(_) => Shape::Bool,
            _ => Shape::Any,
        };
        Ok(if own == input.clone().as_text() {
            own
        } else {
            Shape::Any
        })
    }

    fn whole(&self) -> bool {
        true
    }

    fn makes_from_nothing(&self) -> bool {
        true
    }

    fn apply(&self, values: Vec<Value>, _: &Context<'_>) -> Applied {
        Applied {
            values: if values.is_empty() {
                vec![self.0.clone()]
            } else {
                values
            },
            refused: Vec::new(),
        }
    }
}
