//! A prop's type expression, [`PropType`], and what fits it: at crawl time
//! a value ([`PropType::fit`]), and before any page is read the shape a
//! chain of stages and transforms is known to make ([`Shape::fits`]).
//!
//! # The grammar
//!
//! ```text
//! type   = scalar | "list" "(" type ")"
//! scalar = "string" | "number" | "bool" | "date" | "object" | "dict"
//! ```
//!
//! Spaces are allowed around each part (`list( string )`), and lists nest
//! at most [`MAX_TYPE_DEPTH`] deep. Anything else does not parse, and an
//! extractor holding it is refused when it is written.

use std::fmt;

use serde_json::{Map, Number, Value};

/// How deeply `list(...)` may nest in one type expression: an extractor is
/// untrusted input, and `list(list(list(...)))` a thousand deep is no type
/// anyone means.
pub const MAX_TYPE_DEPTH: usize = 4;

/// What a prop's value is, parsed from its type expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropType {
    /// Text, trimmed; a number or a bool found where text is wanted is
    /// written as its text.
    String,
    /// A JSON number, parsed from text where text is found (`1,234` is
    /// 1234).
    Number,
    /// `true` or `false`, from a JSON bool or the words `true`/`false`.
    Bool,
    /// An instant, stored as RFC 3339 text in UTC
    /// (`2026-10-28T10:00:00Z`), parsed from text in RFC 3339, RFC 2822 or
    /// one of the common forms the `date` transform lists.
    Date,
    /// An object: a JSON-LD node, or the fields a prop's field selectors
    /// fill.
    Object,
    /// A map of names to text: a regular expression's named groups
    /// (`(?P<city>...)`), or an object whose values are all scalars.
    Dict,
    /// Every value found, each of the inner type.
    List(Box<PropType>),
}

/// Why a type expression does not parse. Fixed words: never the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeError(&'static str);

impl TypeError {
    /// Its words, fixed.
    #[must_use]
    pub fn words(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for TypeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for TypeError {}

/// What [`PropType::parse`] answers for a name it does not know.
const UNKNOWN: TypeError =
    TypeError("is not a type: one of string, number, bool, date, object, dict, or list(<type>)");

impl PropType {
    /// `text` parsed as a type expression; see the module doc.
    ///
    /// # Errors
    ///
    /// [`TypeError`] for text that is not one, or nests deeper than
    /// [`MAX_TYPE_DEPTH`].
    pub fn parse(text: &str) -> Result<Self, TypeError> {
        let mut rest = text.trim();
        let mut depth = 0;
        while let Some(after) = rest.strip_prefix("list") {
            let inner = after
                .trim_start()
                .strip_prefix('(')
                .and_then(|inner| inner.trim_end().strip_suffix(')'))
                .ok_or(TypeError("is not a type: a list is written list(<type>)"))?;
            depth += 1;
            if depth > MAX_TYPE_DEPTH {
                return Err(TypeError("nests lists more than four deep"));
            }
            rest = inner.trim();
        }
        let mut parsed = match rest {
            "string" => Self::String,
            "number" => Self::Number,
            "bool" => Self::Bool,
            "date" => Self::Date,
            "object" => Self::Object,
            "dict" => Self::Dict,
            _ => return Err(UNKNOWN),
        };
        for _ in 0..depth {
            parsed = Self::List(Box::new(parsed));
        }
        Ok(parsed)
    }

    /// Whether a prop of this type keeps every value, as a list.
    #[must_use]
    pub fn is_list(&self) -> bool {
        matches!(self, Self::List(_))
    }

    /// What one value is: the element type of a list, else the type itself.
    #[must_use]
    pub fn item(&self) -> &Self {
        match self {
            Self::List(inner) => inner,
            other => other,
        }
    }

    /// Whether its values are objects whose fields a prop's field
    /// selectors may fill: `object` and `list(object)`.
    #[must_use]
    pub fn holds_objects(&self) -> bool {
        *self.item() == Self::Object
    }

    /// `value` as one value of this type, or why it is not one: what a
    /// value found at crawl time is held to before it is kept. A list type
    /// takes an array, each element fitting its inner type.
    ///
    /// # Errors
    ///
    /// [`Unfit::Empty`] for what holds nothing (empty text, an empty
    /// object, `null`), which is no value rather than a wrong one, and
    /// [`Unfit::Refused`] for a value of another type.
    pub fn fit(&self, value: Value) -> Result<Value, Unfit> {
        match (self, value) {
            (_, Value::Null) => Err(Unfit::Empty),
            (Self::List(inner), Value::Array(items)) => {
                let mut fitted = Vec::with_capacity(items.len());
                for item in items {
                    match inner.fit(item) {
                        Ok(kept) => fitted.push(kept),
                        Err(Unfit::Empty) => {}
                        Err(Unfit::Refused(_)) => {
                            return Err(Unfit::Refused("holds a value its list type cannot"));
                        }
                    }
                }
                if fitted.is_empty() {
                    Err(Unfit::Empty)
                } else {
                    Ok(Value::Array(fitted))
                }
            }
            (Self::List(_), _) => Err(Unfit::Refused("is not a list")),
            (Self::String, value) => fit_text(value),
            (Self::Number, value) => fit_number(value),
            (Self::Bool, value) => fit_bool(value),
            (Self::Date, Value::String(text)) => {
                if text.trim().is_empty() {
                    return Err(Unfit::Empty);
                }
                super::transform::date::parse(&text, &super::date::Reading::default())
                    .map(Value::String)
                    .ok_or(Unfit::Refused("is not a date"))
            }
            (Self::Date, _) => Err(Unfit::Refused("is not a date")),
            (Self::Object, Value::Object(map)) if map.is_empty() => Err(Unfit::Empty),
            (Self::Object, Value::Object(map)) => Ok(Value::Object(map)),
            (Self::Object, _) => Err(Unfit::Refused("is not an object")),
            (Self::Dict, Value::Object(map)) => fit_dict(map),
            (Self::Dict, _) => Err(Unfit::Refused("is not a dict")),
        }
    }
}

impl fmt::Display for PropType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String => f.write_str("string"),
            Self::Number => f.write_str("number"),
            Self::Bool => f.write_str("bool"),
            Self::Date => f.write_str("date"),
            Self::Object => f.write_str("object"),
            Self::Dict => f.write_str("dict"),
            Self::List(inner) => write!(f, "list({inner})"),
        }
    }
}

/// Why [`PropType::fit`] did not keep a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfit {
    /// It holds nothing: no value, and nothing to count.
    Empty,
    /// It is a value of another type: dropped and counted, for these
    /// words.
    Refused(&'static str),
}

/// `value` as text: a string trimmed, a number or bool as its JSON text.
fn fit_text(value: Value) -> Result<Value, Unfit> {
    match value {
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Err(Unfit::Empty)
            } else if trimmed.len() == text.len() {
                Ok(Value::String(text))
            } else {
                Ok(Value::String(trimmed.to_owned()))
            }
        }
        Value::Number(number) => Ok(Value::String(number.to_string())),
        Value::Bool(flag) => Ok(Value::String(flag.to_string())),
        Value::Array(_) => Err(Unfit::Refused("is a list, not text")),
        Value::Object(_) => Err(Unfit::Refused("is an object, not text")),
        Value::Null => Err(Unfit::Empty),
    }
}

/// `value` as a number: a JSON number, or text holding one.
fn fit_number(value: Value) -> Result<Value, Unfit> {
    match value {
        Value::Number(number) => Ok(Value::Number(number)),
        Value::String(text) if text.trim().is_empty() => Err(Unfit::Empty),
        Value::String(text) => parse_number(&text, '.', ',')
            .map(Value::Number)
            .ok_or(Unfit::Refused("is not a number")),
        _ => Err(Unfit::Refused("is not a number")),
    }
}

/// `value` as a bool: a JSON bool, or the words `true`/`false`.
fn fit_bool(value: Value) -> Result<Value, Unfit> {
    match value {
        Value::Bool(flag) => Ok(Value::Bool(flag)),
        Value::String(text) if text.trim().is_empty() => Err(Unfit::Empty),
        Value::String(text) if text.trim().eq_ignore_ascii_case("true") => Ok(Value::Bool(true)),
        Value::String(text) if text.trim().eq_ignore_ascii_case("false") => Ok(Value::Bool(false)),
        _ => Err(Unfit::Refused("is not true or false")),
    }
}

/// `map` as a dict: every value a string, a number or bool as its text.
fn fit_dict(map: Map<String, Value>) -> Result<Value, Unfit> {
    if map.is_empty() {
        return Err(Unfit::Empty);
    }
    let mut dict = Map::new();
    for (key, value) in map {
        match fit_text(value) {
            Ok(text) => {
                dict.insert(key, text);
            }
            Err(Unfit::Empty) => {}
            Err(Unfit::Refused(_)) => {
                return Err(Unfit::Refused(
                    "holds a list or an object, which a dict cannot",
                ));
            }
        }
    }
    if dict.is_empty() {
        Err(Unfit::Empty)
    } else {
        Ok(Value::Object(dict))
    }
}

/// Currency symbols a minus sign may follow: `-$5` and `$-5` are both -5.
const CURRENCIES: &[char] = &[
    '$', '€', '£', '¥', '₹', '₩', '₽', '¢', '₺', '₴', '₪', '₫', '₦',
];

/// The digit groups of a number's whole part, as [`parse_number`] reads
/// them: a `thousands` separator stands after a first group of one to
/// three digits and between groups of exactly three, so `1,234,567` is
/// grouped and `4,5`, `3,99` and `1,2,3` (a decimal comma, a list) are no
/// number in a reading whose separator is `,`.
#[derive(Debug, Default)]
struct DigitGroups {
    /// Digits since the number began or since the last separator.
    digits: usize,
    /// Whether a separator was met.
    grouped: bool,
}

impl DigitGroups {
    /// One more digit of the whole part.
    fn digit(&mut self) {
        self.digits += 1;
    }

    /// A separator: `None` when the group before it is not one it may
    /// close.
    fn separator(&mut self) -> Option<()> {
        let fits = if self.grouped {
            self.digits == 3
        } else {
            (1..=3).contains(&self.digits)
        };
        self.grouped = true;
        self.digits = 0;
        fits.then_some(())
    }

    /// The whole part's end: `None` when the last group of a grouped
    /// number is not three digits.
    fn end(&self) -> Option<()> {
        (!self.grouped || self.digits == 3).then_some(())
    }
}

/// The first number in `text`: its digits, a `thousands` separator only
/// between two digits and in groups of three ([`DigitGroups`]: otherwise no
/// number), and one `decimal` mark followed by a digit, read as
/// the point (`$1,234.50` is 1234.5, `4.5 out of 5` is 4.5). A `decimal`
/// mark just before the first digit starts the number, read as `0.`,
/// unless a letter comes before the mark (`.5` is 0.5, `$.99` is 0.99,
/// `(.5)` is 0.5, but `No.5` is 5 and `v.2.1` is 2.1: an abbreviation's
/// dot). A `-` before the number (before that
/// mark, where it starts it) is its sign only at the start of the text or
/// next to a currency symbol (`-3`, `$-3`, `-.5`, `$-.5`), so `Item-42` is
/// 42, `COVID-19` is 19 and `Item-.5` is 0.5; white space ends it (`2 3` is
/// 2). A whole number is a JSON integer.
pub(crate) fn parse_number(text: &str, decimal: char, thousands: char) -> Option<Number> {
    let chars: Vec<char> = text.trim().chars().collect();
    let first_digit = chars.iter().position(char::is_ascii_digit)?;
    let start = match first_digit.checked_sub(1) {
        Some(mark)
            if chars[mark] == decimal
                && !mark
                    .checked_sub(1)
                    .is_some_and(|before| chars[before].is_alphanumeric()) =>
        {
            mark
        }
        _ => first_digit,
    };
    let signed = match &chars[..start] {
        ['-'] => true,
        [.., symbol, '-'] | ['-', symbol] => CURRENCIES.contains(symbol),
        _ => false,
    };
    let digit_at = |at: usize| chars.get(at).is_some_and(char::is_ascii_digit);
    let mut number = String::from(if signed { "-" } else { "" });
    let mut point = false;
    let mut groups = DigitGroups::default();
    let mut at = start;
    while at < chars.len() {
        let c = chars[at];
        if c.is_ascii_digit() {
            number.push(c);
            if !point {
                groups.digit();
            }
        } else if c == thousands
            && at.checked_sub(1).is_some_and(digit_at)
            && digit_at(at + 1)
            && !point
        {
            // A separator between digits of the whole part: left out.
            groups.separator()?;
        } else if c == decimal && !point && digit_at(at + 1) {
            groups.end()?;
            point = true;
            if at == start {
                number.push('0');
            }
            number.push('.');
        } else {
            break;
        }
        at += 1;
    }
    if !point {
        groups.end()?;
    }
    if !point && let Ok(whole) = number.parse::<i64>() {
        return Some(Number::from(whole));
    }
    number.parse::<f64>().ok().and_then(Number::from_f64)
}

/// What a chain of stages and transforms is known to make, before a page
/// is read: what validation holds to a prop's type ([`Shape::fits`]) and
/// what a transform says it takes ([`super::Transform::output`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    /// Not known before a page is read: a `JSONPath` match may be
    /// anything. Held to the type at crawl time instead.
    Any,
    /// Elements, which a nested `css` or `attr` stage reads; text once the
    /// chain ends.
    Element,
    /// Text.
    Text,
    /// A number.
    Number,
    /// A bool.
    Bool,
    /// A date, as RFC 3339 text.
    Date,
    /// A map of names to values: a regular expression's named groups.
    Dict,
    /// A list per value: a regular expression's unnamed groups.
    List(Box<Shape>),
}

impl Shape {
    /// Whether a value of this shape can be held by `ty`, perhaps once
    /// parsed (text into a number or a date): `false` is a validation
    /// finding.
    #[must_use]
    pub fn fits(&self, ty: &PropType) -> bool {
        match (self, ty) {
            (Self::Any, _) => true,
            // An array value in a list of scalars is flattened, element by
            // element; in a list of lists it is one element.
            (Self::List(inner), PropType::List(item)) => inner.fits(item),
            (Self::List(_), _) => false,
            (shape, PropType::List(item)) => shape.fits(item),
            (Self::Element | Self::Text, scalar) => {
                !matches!(scalar, PropType::Object | PropType::Dict)
            }
            (Self::Number, scalar) => matches!(scalar, PropType::Number | PropType::String),
            (Self::Bool, scalar) => matches!(scalar, PropType::Bool | PropType::String),
            (Self::Date, scalar) => matches!(scalar, PropType::Date | PropType::String),
            (Self::Dict, scalar) => matches!(scalar, PropType::Dict | PropType::Object),
        }
    }

    /// This shape as a finding names it: `yields a date`.
    #[must_use]
    pub fn named(&self) -> String {
        match self {
            Self::Any => "any value".to_owned(),
            Self::Element => "elements".to_owned(),
            Self::Text => "text".to_owned(),
            Self::Number => "a number".to_owned(),
            Self::Bool => "a bool".to_owned(),
            Self::Date => "a date".to_owned(),
            Self::Dict => "a dict".to_owned(),
            Self::List(inner) => format!("a list of {}", inner.named()),
        }
    }

    /// What a stage reading this shape reads as text: an element's text.
    #[must_use]
    pub fn as_text(self) -> Self {
        match self {
            Self::Element => Self::Text,
            other => other,
        }
    }
}
