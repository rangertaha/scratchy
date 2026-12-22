//! Formats: how one item becomes bytes.
//!
//! # The problem this half solves
//!
//! Before this split there was one exporter, `JsonLinesExporter`, that knew
//! both how to serialise an item *and* how to open a file, truncate it,
//! buffer it and flush it. Adding CSV meant writing the file handling a
//! second time; adding XML a third; Google Cloud Storage and NATS a fourth,
//! fifth and sixth. The file handling is the part that is hard to get right
//! (append versus truncate, flushing, latching a dead destination), and
//! copying it is how the copies drift.
//!
//! So a format is only a serialiser. It never opens anything, never writes
//! anything, and has no idea where its bytes go. It is handed an [`Item`]
//! and returns bytes. [`super::storage`] holds the other half.
//!
//! # Why a format is stateful
//!
//! `encode` takes `&mut self`, not `&self`, because two of the three formats
//! carry state between items:
//!
//! * CSV has to remember the column order it chose, or the second row would
//!   not line up with the first.
//! * XML has to know whether it has already written its prologue and opening
//!   root element.
//!
//! Making that state explicit in the trait is what lets [`super::FeedExporter`]
//! hold the format and the writer under **one** lock, which in turn is what
//! guarantees that a CSV header can never appear after the row it describes.
//!
//! # The one place format and storage are not independent
//!
//! [`ItemFormat::begin`] is handed the start of whatever document is already
//! at the other end ([`ExistingDocument`]), and that is the whole coupling
//! between the two halves. Only the storage can read it and only the format
//! can understand it: JSON Lines does not care, CSV reads the header there so
//! its rows go under the right headings, and XML cannot be appended to at
//! all. Everything else stays independent, so a new format costs one file and
//! no changes to storage.
//!
//! It used to be a `resumed` flag. A flag said that a header existed without
//! saying what it was, so CSV trusted declared columns blindly and wrote rows
//! under an earlier run's headings in a different order.
//!
//! # Rust notes for newcomers
//!
//! * `Box<dyn ItemFormat>` is a heap-allocated value of *some* type that
//!   implements the trait; the concrete type is forgotten, which is what lets
//!   one exporter struct hold any format.
//! * The trait needs only `Send` (movable between threads), not `Sync`,
//!   because it is always reached through a mutex that provides the
//!   synchronisation itself.
//! * `serde_json::Value` is an enum over the six JSON shapes; matching on it
//!   is how the CSV and XML writers decide what a field looks like.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use tracing::warn;

use super::storage::ExistingDocument;
use crate::error::{Error, Result};
use crate::item::Item;
use crate::shown::shown;

/// Turns items into bytes, in one concrete wire format.
///
/// Implement this to add a format. You get no I/O and no configuration of
/// the destination, which is deliberate: the same format then works over
/// standard output, a file, or any sink added later, with no change.
///
/// The writing methods are called in this order, exactly once each per
/// document except `encode`: `begin` at open, `encode` per item, `finish` at
/// close.
pub trait ItemFormat: Send {
    /// Name used in logs and in the exporter's own name.
    fn name(&self) -> &str;

    /// Bytes that must precede the first item, such as an XML prologue.
    ///
    /// `existing` is the start of the document already at the destination,
    /// when this one is being added to it (an append to a non-empty file),
    /// and `None` otherwise. `Option<&ExistingDocument>` lends it: the format
    /// may read it but does not keep it, which is all it needs.
    ///
    /// A format that cannot be added to what is there says so by returning
    /// an error, which fails the crawl before a single page is fetched rather
    /// than leaving a corrupt file behind; nothing has been written to the
    /// destination at that point. The default is "nothing to write, and
    /// appending is fine".
    ///
    /// What this returns is written just before the first item, or at close
    /// when there is none, not at open: a crawl that fails to start writes
    /// none of it. See `FeedExporter::open`.
    fn begin(&mut self, existing: Option<&ExistingDocument>) -> Result<Vec<u8>> {
        let _ = existing;
        Ok(Vec::new())
    }

    /// Whether this format's records are lines: each one ends with a line
    /// feed, so a document ends with one exactly when its last record is
    /// complete.
    ///
    /// # What it is for
    ///
    /// Appending writes straight after whatever the existing document ends
    /// with. A crash can leave a file whose last line has no line feed, and
    /// the first new record would then join that fragment on one line,
    /// corrupting both. So when a line-framed format is appended to a
    /// document whose last byte ([`ExistingDocument::last_byte`]) is not a
    /// line feed, [`super::FeedExporter`] writes one before anything else.
    ///
    /// The storage knows how the document ends and the format knows whether
    /// that matters. The exporter holds both, so it is the one place the rule
    /// lives, and JSON Lines, CSV and a line-framed format of your own share
    /// it instead of each carrying a copy.
    ///
    /// The default is `false`, because a byte added to a document is only
    /// harmless in a format whose records are lines. A line-framed format of
    /// your own that keeps the default appends exactly as it did before.
    fn line_framed(&self) -> bool {
        false
    }

    /// Encodes one item.
    ///
    /// Returning `Err` concerns this item alone: the destination is still
    /// healthy, the crawl continues, and the engine records one
    /// `exporter/errors`. Use it for an item this format cannot represent.
    fn encode(&mut self, item: &Item) -> Result<Vec<u8>>;

    /// Bytes that close the document, such as a closing root element.
    ///
    /// Written at close, before the sink is flushed. A format with no
    /// trailer keeps the default.
    fn finish(&mut self) -> Result<Vec<u8>> {
        Ok(Vec::new())
    }
}

/// One compact JSON object per line, the `.jsonl` format.
///
/// The usual default for a crawler's output because it streams: a reader can act on line
/// one without waiting for the crawl to end, a crash loses only the tail
/// rather than the file, and a resumed crawl can append to it safely. There
/// is no prologue and no trailer, which is exactly what makes those three
/// properties hold.
#[derive(Debug, Default, Clone, Copy)]
pub struct JsonLinesFormat;

impl JsonLinesFormat {
    /// Creates the format.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl ItemFormat for JsonLinesFormat {
    fn name(&self) -> &str {
        "jsonlines"
    }

    fn encode(&mut self, item: &Item) -> Result<Vec<u8>> {
        // `to_json` is the compact form; the newline is what makes the file
        // line-oriented and therefore streamable and appendable.
        let mut line = item.to_json()?;
        line.push('\n');
        Ok(line.into_bytes())
    }

    /// Every record is one line, by definition of the format.
    fn line_framed(&self) -> bool {
        true
    }
}

/// Comma-separated rows with a header.
///
/// # How the header is decided, and why it matters
///
/// A CSV file has one header and every row must agree with it, but items are
/// loosely typed JSON objects that need not all have the same fields. Two
/// ways out, and this format offers both:
///
/// * [`CsvFormat::new`] infers the columns from the **first item** it is
///   given. Convenient, and right when a spider yields one item type.
/// * [`CsvFormat::with_columns`] declares them **up front**. Use this when
///   the first item might be missing an optional field, or when the column
///   order matters to whatever reads the file.
///
/// Inference is not a guess about later items: once chosen, the columns are
/// the file's contract for the whole run.
///
/// # Appending to a file that already has a header
///
/// The file's header wins, because it is what every row already in the file
/// was written under. The header is read from the file when the exporter
/// opens, as a CSV record (so a quoted column name holding a comma or a line
/// break is read correctly), and then:
///
/// * with no declared columns, the file's header is **adopted** as the
///   columns, in the file's order;
/// * with declared columns, they must **equal** the file's header, name for
///   name and in order, or the append is refused before anything is written.
///   Declared columns in a different order are exactly how rows used to land
///   under the wrong headings, so they are never reordered to fit.
///
/// A file that is empty, or holds nothing but whitespace, has no header yet
/// and is treated as a fresh file: the header is written before the first
/// row. An append is also refused when the file's first record:
///
/// * does not end within [`ExistingDocument::HEAD_LIMIT`] bytes, which is as
///   far as the file is read;
/// * is not a plausible CSV header, meaning its bytes are not exactly what a
///   CSV writer would write for the names read from it, quoting either only
///   where needed or everywhere, or they are not UTF-8. JSON fails this at
///   once, because a CSV writer would have doubled every quote in it;
/// * names a column twice, since a row's cells could not then be matched to
///   their headings;
/// * is one column holding a tab or a semicolon, and no columns are declared.
///   The file is most likely separated by one of those rather than by commas,
///   and adopted, its whole header would be one column no field is named
///   like. Declared columns equal to it are accepted, for a file that really
///   has one such column.
///
/// No refusal quotes the file. It says which column position differs and how
/// many columns each side has, never what the names are, because the file may
/// hold anything, a secret pasted into the wrong file among it.
///
/// A UTF-8 byte-order mark before the header is skipped, as every CSV reader
/// does, and so are blank lines before it. A file holding nothing but the mark
/// has no header yet; the header is written straight after the mark, and no
/// second mark is written.
///
/// # An item with no field under any column
///
/// It fails, and nothing is written for it: its row would hold nothing but
/// empty cells. Such an item used to be written that way and counted as
/// written, which is how a header the format could not have been meant for
/// went unnoticed. The error concerns that item alone, so the crawl goes on,
/// and the engine counts it under `exporter/errors`. An empty object is such
/// an item, and it does not fix inferred columns as none: they are inferred
/// from the first item that has fields.
///
/// # What happens to a field the header does not have
///
/// It is **dropped**, and logged once per field name, never once per item.
///
/// The first 64 names are each logged once. Past them, one warning says more
/// are being dropped, and when the feed closes a last warning says how many
/// values were dropped under names not logged. Each name is remembered so it
/// is logged once, and items whose keys differ record by record used to grow
/// that memory for the life of the feed.
///
/// The alternatives are worse. Widening the header mid-file produces rows of
/// two different widths, which no CSV reader will parse, so the loss would
/// be the whole file rather than one field. Failing the item would turn one
/// spider that sometimes adds a field into a crawl that reports thousands of
/// errors. Logging per item is the defect fixed in the exporter's own
/// destination latch: a per-item message for a condition that holds for the
/// rest of the run buries every other line in the log.
///
/// A missing field is the symmetric case and is written as an empty cell,
/// which is what a CSV reader expects.
///
/// If neither loss is acceptable, use JSON Lines: it has no fixed schema.
pub struct CsvFormat {
    /// The columns, in order. `None` until the first item is seen when they
    /// are being inferred.
    columns: Option<Vec<String>>,
    /// Whether the header row has already been written (or already exists at
    /// the destination, when appending).
    header_written: bool,
    /// Field names already reported as not in the header, so each is logged
    /// once rather than once per item: at most [`UNKNOWN_FIELDS_NAMED`].
    warned: BTreeSet<String>,
    /// Whether the warning that further names go unlogged has been given.
    unnamed_warned: bool,
    /// Values dropped under a name not in `warned`, once it is full, logged
    /// when the feed closes.
    unnamed_dropped: u64,
}

/// How many names of fields that are not CSV columns a [`CsvFormat`] logs,
/// each once. Past this it logs that more are dropped, and counts them.
const UNKNOWN_FIELDS_NAMED: usize = 64;

impl CsvFormat {
    /// Infers the columns from the first item.
    #[must_use]
    pub fn new() -> Self {
        Self {
            columns: None,
            header_written: false,
            warned: BTreeSet::new(),
            unnamed_warned: false,
            unnamed_dropped: 0,
        }
    }

    /// Declares the columns up front, in the order they appear in the file.
    ///
    /// `IntoIterator<Item = impl Into<String>>` accepts an array of `&str`,
    /// a `Vec<String>`, or anything else that yields something string-like,
    /// so the caller does not have to convert.
    #[must_use]
    pub fn with_columns<I, S>(columns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            columns: Some(columns.into_iter().map(Into::into).collect()),
            header_written: false,
            warned: BTreeSet::new(),
            unnamed_warned: false,
            unnamed_dropped: 0,
        }
    }

    /// Encodes one row of already-flattened cells.
    ///
    /// The `csv` crate does the quoting: a cell containing a comma, a quote
    /// or a newline is wrapped and escaped by the rules readers expect.
    /// Hand-rolled quoting is a classic source of files that look fine until
    /// one page has a comma in its title.
    fn row(fields: &[String]) -> Result<Vec<u8>> {
        Self::record(fields, csv::QuoteStyle::Necessary)
    }

    /// Encodes one record with the given quoting style.
    ///
    /// Rows are always written with `Necessary`, the crate's default. The
    /// style is a parameter only so that reading an existing header can ask
    /// how a writer that quotes everything would have spelled it too; see
    /// [`existing_header`].
    fn record(fields: &[String], style: csv::QuoteStyle) -> Result<Vec<u8>> {
        // `has_headers(false)` because this writer is used for one record at
        // a time and the header is just another record; left on, the crate
        // would treat the first record as a header of its own.
        let mut writer = csv::WriterBuilder::new()
            .has_headers(false)
            .quote_style(style)
            .from_writer(Vec::new());
        writer
            .write_record(fields)
            .map_err(|err| Error::other(format!("writing a CSV row failed: {}", shown(&err))))?;
        // `into_inner` flushes and hands back the `Vec<u8>` that was written
        // into; it can only fail if the flush failed, which for a vector it
        // cannot, but the type still says it might.
        writer.into_inner().map_err(|err| {
            Error::other(format!(
                "finishing a CSV row failed: {}",
                shown(err.error())
            ))
        })
    }

    /// Takes the header of the file being appended to as the columns, or
    /// checks it against the declared ones.
    ///
    /// The error type is [`AppendRefusal`], which holds no text, so nothing
    /// read from the file can reach a message from here.
    fn adopt_or_check(&mut self, header: Vec<String>) -> std::result::Result<(), AppendRefusal> {
        if let Some(declared) = &self.columns {
            // Equal as sequences: same names, same count, same order. A set
            // comparison would accept `url,title` over `title,url`, which is
            // the corruption this check exists to stop.
            if *declared != header {
                // The first position whose names differ, counting from one,
                // and one past the shorter list when that list is the other's
                // start. `zip` stops at the shorter of the two.
                let same = declared
                    .iter()
                    .zip(&header)
                    .take_while(|(declared, found)| declared == found)
                    .count();
                return Err(AppendRefusal::ColumnsDiffer {
                    declared: declared.len(),
                    found: header.len(),
                    at: same + 1,
                });
            }
        } else {
            // One column holding a tab or a semicolon is a header separated
            // by one of those rather than by commas. Adopted, no item field
            // would be named like it, and every row would be refused.
            // Declared columns equal to it are accepted above, for a file that
            // really has one such column.
            if matches!(header.as_slice(), [only] if only.contains(['\t', ';'])) {
                return Err(AppendRefusal::SeparatedOtherwise);
            }
            // Adopted: every row this run writes lines up with the rows an
            // earlier run wrote, whatever order this run would have inferred.
            self.columns = Some(header);
        }
        Ok(())
    }

    /// Renders one JSON value as a single cell.
    ///
    /// Arrays and objects have no flat CSV rendering. They are written as
    /// compact JSON inside the cell, which keeps the data (the reader can
    /// parse it back) rather than dropping it.
    fn cell(value: Option<&Value>) -> String {
        match value {
            // Absent and null are both the empty cell: CSV has no way to
            // tell them apart, and pretending otherwise would be a lie.
            None | Some(Value::Null) => String::new(),
            // Not `to_string()`, which would wrap the text in JSON quotes on
            // top of the quoting the CSV writer does.
            Some(Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
        }
    }
}

impl Default for CsvFormat {
    fn default() -> Self {
        Self::new()
    }
}

impl ItemFormat for CsvFormat {
    fn name(&self) -> &str {
        "csv"
    }

    /// Reads the header of the file being appended to, and writes rows under
    /// it or refuses; see "Appending to a file that already has a header" on
    /// [`CsvFormat`].
    ///
    /// # Why the file's header is read rather than trusted
    ///
    /// This used to trust declared columns without looking. A first run that
    /// inferred `title,url` (in a build where a JSON object's keys come out
    /// sorted) and a resumed run that declared `url,title` wrote each new
    /// row's URL under the `title` heading: a file that parses and is wrong.
    /// Only the header's own bytes can say what the rows already there mean.
    fn begin(&mut self, existing: Option<&ExistingDocument>) -> Result<Vec<u8>> {
        // `let ... else` binds when the pattern matches and otherwise runs
        // the block, which must leave the function. Nothing is there: the
        // header is written before the first row, as for any fresh file.
        let Some(existing) = existing else {
            return Ok(Vec::new());
        };
        // Nothing but whitespace: a fresh file as far as CSV is concerned, so
        // the header is still to be written, before the first row.
        //
        // Nothing here starts that header, or the next row, on a line of its
        // own when the document stops partway through a line. This format
        // used to, for a header or whitespace that was the whole file. The
        // exporter now does it for every line-framed format and every
        // document, however large (see `ItemFormat::line_framed`), so doing it
        // here as well would write two line breaks.
        //
        // `?` turns an `AppendRefusal` into the crate's error, through the one
        // `From` impl that does it; see `AppendRefusal`.
        if let Some(header) = existing_header(existing)? {
            self.adopt_or_check(header)?;
            // The header is already in the file; writing it again would put a
            // heading row in the middle of the data.
            self.header_written = true;
        }
        Ok(Vec::new())
    }

    /// Every record ends with a line terminator, the header included.
    ///
    /// One case this cannot help: a crash inside a quoted cell whose text
    /// holds a line break can leave a document that ends with a line feed
    /// inside the quotes. No separator repairs that, and nothing short of
    /// reading the whole file could see it.
    fn line_framed(&self) -> bool {
        true
    }

    fn encode(&mut self, item: &Item) -> Result<Vec<u8>> {
        let Some(object) = item.value().as_object() else {
            return Err(Error::other(format!(
                "the CSV format needs object items, and this one is {}",
                shape_of(item.value())
            )));
        };
        // A row with no field in it is refused before anything is chosen or
        // written: see "An item with no field under any column" on
        // `CsvFormat`. With no columns yet, the item's own keys would become
        // them, so only an empty object has none.
        let maps_a_field = match &self.columns {
            Some(columns) => object.keys().any(|key| columns.contains(key)),
            None => !object.is_empty(),
        };
        if !maps_a_field && object.is_empty() {
            return Err(Error::other(
                "this item has no fields, so its CSV row would hold nothing; it was not written",
            ));
        }
        if !maps_a_field {
            return Err(Error::other(format!(
                "none of its {} fields is a column of the CSV header, so its row would hold \
                 nothing; it was not written. Check that the header names this spider's fields, \
                 or export JSON lines to keep every field",
                object.len()
            )));
        }
        // First item with no declared columns: its keys become the file's
        // contract. `serde_json`'s default map is ordered, so the same items
        // give the same column order on every run.
        let columns = self
            .columns
            .get_or_insert_with(|| object.keys().cloned().collect());

        let mut out = Vec::new();
        if !self.header_written {
            out.extend(Self::row(columns)?);
            self.header_written = true;
        }
        // A field the header does not have is dropped. Reported once per
        // name, because the condition holds for every later item too, for the
        // first `UNKNOWN_FIELDS_NAMED` names; past them, counted.
        for key in object.keys() {
            if columns.contains(key) || self.warned.contains(key) {
                continue;
            }
            if self.warned.len() < UNKNOWN_FIELDS_NAMED {
                self.warned.insert(key.clone());
                // The advice does not suggest declaring columns: when
                // appending, the columns are the file's header and declaring
                // different ones is refused, so it would not help.
                warn!(
                    field = key.as_str(),
                    "this field is not a CSV column and is being dropped from every row; \
                     the columns are fixed once chosen, so export JSON lines to keep every field"
                );
                continue;
            }
            self.unnamed_dropped = self.unnamed_dropped.saturating_add(1);
            if !self.unnamed_warned {
                self.unnamed_warned = true;
                warn!(
                    named = UNKNOWN_FIELDS_NAMED,
                    "more fields that are not CSV columns are being dropped than are named; \
                     the rest are not named, and how many values were dropped is logged when \
                     the feed closes"
                );
            }
        }
        let cells: Vec<String> = columns
            .iter()
            .map(|column| Self::cell(object.get(column)))
            .collect();
        out.extend(Self::row(&cells)?);
        Ok(out)
    }

    /// Writes nothing, and logs how many values were dropped under names past
    /// the ones already logged, if any were.
    fn finish(&mut self) -> Result<Vec<u8>> {
        if self.unnamed_dropped > 0 {
            warn!(
                dropped = self.unnamed_dropped,
                named = UNKNOWN_FIELDS_NAMED,
                "values of fields that are not CSV columns were dropped under names not logged"
            );
        }
        Ok(Vec::new())
    }
}

/// One XML document: a root element with one element per item.
///
/// # What it cannot do
///
/// An XML document has a single root, so it must be closed. That makes this
/// the one format that is **not** appendable and the one where a crawl killed
/// without closing leaves a file no parser will accept — the closing
/// `</items>` is written by `finish`, at close. Both are the price of the
/// format, not a defect; JSON Lines exists for the cases where they matter.
pub struct XmlFormat {
    /// The document element's tag.
    root: String,
    /// The tag wrapping each item.
    item: String,
}

impl XmlFormat {
    /// Creates the format with `<items>` and `<item>`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            root: "items".to_owned(),
            item: "item".to_owned(),
        }
    }

    /// Appends one `<tag>` element for `value`, indented by `depth` levels.
    ///
    /// Recursive, because XML is: an object becomes nested elements, and an
    /// array becomes its tag holding one `<value>` per element, as Scrapy's
    /// XML exporter writes a list. Written as the tag repeated, an empty list
    /// left no element at all, so the field vanished, a list of lists read
    /// back as one flat list, and a one-element list as a scalar.
    fn write_value(out: &mut String, tag: &str, value: &Value, depth: usize) {
        // `indent` is the two-space padding for this nesting level, written
        // by hand rather than by `format!` so nothing allocates per element.
        let indent = |out: &mut String| {
            for _ in 0..depth {
                out.push_str("  ");
            }
        };
        // The element with `body` as its text content, or an empty element
        // when there is no content.
        let element = |out: &mut String, body: Option<&str>| {
            indent(out);
            out.push('<');
            out.push_str(tag);
            match body {
                // An empty element rather than `<tag></tag>`: shorter, and
                // the two mean the same thing to every parser.
                None => out.push_str("/>\n"),
                Some(body) => {
                    out.push('>');
                    out.push_str(body);
                    out.push_str("</");
                    out.push_str(tag);
                    out.push_str(">\n");
                }
            }
        };
        match value {
            Value::Null => element(out, None),
            Value::Array(values) if values.is_empty() => element(out, None),
            Value::Array(values) => {
                indent(out);
                out.push('<');
                out.push_str(tag);
                out.push_str(">\n");
                for value in values {
                    Self::write_value(out, "value", value, depth + 1);
                }
                indent(out);
                out.push_str("</");
                out.push_str(tag);
                out.push_str(">\n");
            }
            Value::Object(fields) => {
                indent(out);
                out.push('<');
                out.push_str(tag);
                out.push_str(">\n");
                for (key, value) in fields {
                    Self::write_value(out, &xml_name(key), value, depth + 1);
                }
                indent(out);
                out.push_str("</");
                out.push_str(tag);
                out.push_str(">\n");
            }
            Value::String(text) => element(out, Some(&escape(text))),
            // Numbers and booleans have no characters that need escaping, but
            // they go through the same path so there is one rule.
            other => element(out, Some(&escape(&other.to_string()))),
        }
    }
}

impl Default for XmlFormat {
    fn default() -> Self {
        Self::new()
    }
}

impl ItemFormat for XmlFormat {
    fn name(&self) -> &str {
        "xml"
    }

    fn begin(&mut self, existing: Option<&ExistingDocument>) -> Result<Vec<u8>> {
        if existing.is_some() {
            // Appending would put a second prologue and a second root element
            // into one file, which is not an XML document at all. Better to
            // say so before the crawl starts than to produce one.
            return Err(AppendRefusal::Xml.into());
        }
        Ok(format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<{}>\n",
            self.root
        )
        .into_bytes())
    }

    fn encode(&mut self, item: &Item) -> Result<Vec<u8>> {
        let mut out = String::new();
        // An item that is not an object has no field names to become tags,
        // so it is wrapped in one `<value>` element rather than rejected;
        // XML, unlike CSV, can represent it.
        let value = if item.value().is_object() {
            item.value().clone()
        } else {
            serde_json::json!({ "value": item.value().clone() })
        };
        Self::write_value(&mut out, &self.item, &value, 1);
        Ok(out.into_bytes())
    }

    fn finish(&mut self) -> Result<Vec<u8>> {
        Ok(format!("</{}>\n", self.root).into_bytes())
    }
}

/// Escapes the five characters XML reserves, and replaces the ones it cannot
/// hold at all.
///
/// Only `&`, `<` and `>` can break a text node, but quotes are escaped too so
/// the same function is safe if a caller ever puts the result in an
/// attribute. Getting this wrong produces a file that parses until the first
/// page title containing an ampersand.
///
/// Escaping is not enough on its own. XML 1.0 section 2.2 limits a whole
/// document to its `Char` production, which leaves out every C0 control
/// character except tab, line feed and carriage return, and leaves out
/// U+FFFE and U+FFFF. Unlike `<`, those have no escaped spelling: `&#12;` is
/// rejected as firmly as a raw form feed. Scraped text carries them more
/// often than you would think (a form feed from a PDF's text layer, a stray
/// U+0001 from a page decoded with the wrong charset), so each one is
/// replaced with U+FFFD, the Unicode replacement character.
///
/// Replaced rather than dropped, because a replacement leaves the damage
/// visible where it happened. A dropped character silently joins the text
/// either side of it, and nobody reading the file can tell the value was
/// changed. Refusing the whole item would lose every other field for one
/// invisible character.
///
/// A carriage return is legal but is written as the reference `&#xD;`. A
/// parser turns a raw one, or a CR LF pair, into a single line feed (section
/// 2.11), so written raw it would not come back out as what went in.
///
/// Two things are deliberately not checked. The surrogates U+D800 to U+DFFF
/// are outside `Char` too, but a Rust `str` is valid UTF-8 and cannot hold
/// one. C1 controls and noncharacters such as U+FDD0 are inside `Char`; the
/// specification discourages them, but every parser accepts them, so
/// replacing them would change data for no gain.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            // `&` first in the match is not enough on its own; what matters
            // is that the replacements themselves contain `&`, so the input
            // is scanned once and never re-escaped.
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\r' => out.push_str("&#xD;"),
            // `other if ...` is a match guard: the arm is taken only when
            // the pattern matches *and* the condition holds.
            other if is_xml_char(other) => out.push(other),
            _ => out.push(char::REPLACEMENT_CHARACTER),
        }
    }
    out
}

/// Whether XML 1.0 allows `character` anywhere in a document: the `Char`
/// production of section 2.2,
/// <https://www.w3.org/TR/2008/REC-xml-20081126/#NT-Char>.
fn is_xml_char(character: char) -> bool {
    // `matches!` tests a value against a pattern and yields a `bool`; `a..=b`
    // is a range pattern that includes both ends.
    matches!(
        character,
        '\t' | '\n'
            | '\r'
            | '\u{20}'..='\u{D7FF}'
            | '\u{E000}'..='\u{FFFD}'
            | '\u{10000}'..='\u{10FFFF}'
    )
}

/// Turns an item's field name into a legal XML element name.
///
/// Item keys come from whatever a spider put in a JSON object, so they may
/// contain spaces, start with a digit, be empty, or hold characters such as
/// `²` or `µ` that Unicode counts as alphanumeric and XML does not allow in a
/// name. Any of those yields a document that will not parse. A character
/// that may not appear in a name becomes `_`. A name that is empty, or whose
/// first character may appear in a name but not start one (a digit, `-`,
/// `.`, `·` or a combining accent), is prefixed with `_`.
///
/// What counts as legal is the `NameStartChar` and `NameChar` productions of
/// XML 1.0, fifth edition, section 2.3, range for range. This used to test
/// `char::is_alphanumeric`, a Unicode category test that agrees with XML on
/// ASCII and disagrees with it on hundreds of other characters.
///
/// Two further decisions:
///
/// - `:` is legal in an XML 1.0 name, but it becomes `_` here. The Namespaces
///   in XML recommendation reads `a:b` as the name `b` in whatever namespace
///   the prefix `a` is declared to mean, and a document that never declares
///   `a` is rejected by every namespace-aware parser, which is most of them.
/// - Names beginning with `xml`, in any mix of case, are reserved by section
///   2.3 for future versions of XML, but they are kept as they are. The
///   reservation is not a well-formedness rule and parsers accept such names
///   (expat, libxml2 and roxmltree all do), while renaming them would change
///   ordinary fields such as `xmlUrl`, the attribute every OPML feed list
///   uses, to avoid a clash with a standard nobody has written.
///
/// The fifth edition's names are wider than the fourth edition's, which
/// were drawn from Unicode 2.0's letter categories. A parser still on the
/// fourth edition's tables rejects some names this keeps, an emoji for
/// instance; expat, behind Python's `xml.etree`, is one such parser.
fn xml_name(key: &str) -> String {
    // One byte of headroom for the `_` a bad first character adds.
    let mut name = String::with_capacity(key.len() + 1);
    for character in key.chars() {
        if is_name_char(character) && character != ':' {
            name.push(character);
        } else {
            name.push('_');
        }
    }
    match name.chars().next() {
        Some(first) if is_name_start_char(first) => name,
        _ => format!("_{name}"),
    }
}

/// Whether `character` may begin an XML name: `NameStartChar` in XML 1.0,
/// fifth edition, section 2.3,
/// <https://www.w3.org/TR/2008/REC-xml-20081126/#NT-NameStartChar>.
///
/// The ranges are the specification's own, in its order, so the two can be
/// compared line by line. `:` is here because the specification lists it;
/// `xml_name` excludes it separately, for the namespace reason given there.
fn is_name_start_char(character: char) -> bool {
    matches!(
        character,
        ':' | 'A'..='Z'
            | '_'
            | 'a'..='z'
            | '\u{C0}'..='\u{D6}'
            | '\u{D8}'..='\u{F6}'
            | '\u{F8}'..='\u{2FF}'
            | '\u{370}'..='\u{37D}'
            | '\u{37F}'..='\u{1FFF}'
            | '\u{200C}'..='\u{200D}'
            | '\u{2070}'..='\u{218F}'
            | '\u{2C00}'..='\u{2FEF}'
            | '\u{3001}'..='\u{D7FF}'
            | '\u{F900}'..='\u{FDCF}'
            | '\u{FDF0}'..='\u{FFFD}'
            | '\u{10000}'..='\u{EFFFF}'
    )
}

/// Whether `character` may appear in an XML name after the first position:
/// `NameChar` in XML 1.0, fifth edition, section 2.3,
/// <https://www.w3.org/TR/2008/REC-xml-20081126/#NT-NameChar>.
///
/// Everything that may start a name, plus digits, `-`, `.`, the middle dot,
/// the combining diacritical marks and the two undertie characters, none of
/// which may come first.
fn is_name_char(character: char) -> bool {
    is_name_start_char(character)
        || matches!(
            character,
            '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}'
        )
}

/// The byte-order mark some writers, Excel among them, put before UTF-8 text.
///
/// Shared with the exporter, which needs it to tell a document holding
/// nothing but the mark from one whose last line is incomplete.
pub(super) const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// Why a format refused to add to the document already at the destination.
///
/// # Why it holds no text
///
/// **A refusal never quotes the document it refuses.** The file belongs to
/// whoever wrote it, and what it holds is not this crate's to repeat: the
/// "header" of a file of credentials given the wrong name, or an API key
/// pasted into the wrong file, would otherwise be printed by the program
/// running the crawl, kept by whatever collects its standard error, and logged by the engine
/// when the crawl fails to open.
///
/// The refusals used to be `format!` strings, and the rule lived in a comment
/// beside one of them. Three others quoted the file anyway: the header's
/// names beside the declared columns, a preview of a first record that was
/// not a header, and a column named twice. So the rule now lives in the type.
/// `AppendRefusal` is `Copy`, and a `Copy` type cannot hold a `String`: a
/// variant that carried text from the file would not compile. It holds counts,
/// positions and fixed reasons, which are enough to act on. Whoever may read
/// the file can open it and look at column 3. `uri.rs` settled the same rule
/// the same way for destination URIs, and `message_scan.rs` reads this file
/// for any message that interpolates something not listed as safe to show.
///
/// Everything that refuses an append in this file returns it, and the one
/// `From` impl below is the only way it becomes the crate's error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppendRefusal {
    /// XML has one root element, so a document cannot be added to.
    Xml,
    /// Everything read from the start of the file is blank, and the file runs
    /// on past it.
    BlankHead,
    /// The first record does not end within what is read of the file.
    RecordTooLong,
    /// The first record is not a CSV header, for the reason given.
    NotAHeader(NotAHeader),
    /// The header names one column twice, at these positions, counting from
    /// one.
    RepeatedColumn {
        /// Where the name first appears.
        first: usize,
        /// Where it appears again.
        again: usize,
    },
    /// The header is one column holding a tab or a semicolon, and no columns
    /// were declared.
    SeparatedOtherwise,
    /// The declared columns are not the header's.
    ColumnsDiffer {
        /// How many columns were declared.
        declared: usize,
        /// How many the header has.
        found: usize,
        /// The first position, counting from one, whose names differ, or one
        /// past the shorter list when it is the start of the other.
        at: usize,
    },
}

/// Why a first record is not a CSV header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotAHeader {
    /// No record could be read. Not reached through a file: see
    /// `existing_header`, where it is kept for a reader that fails anyway.
    NoRecord,
    /// A name in it is not UTF-8.
    NotUtf8,
    /// A CSV writer would not have written its names as they are written.
    NotAsWritten,
}

impl std::fmt::Display for AppendRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let limit = ExistingDocument::HEAD_LIMIT;
        match *self {
            Self::Xml => formatter.write_str(
                "an XML document cannot be appended to: it has one root element, so a second run \
                 would have to reopen it; use JSON lines instead",
            ),
            Self::BlankHead => write!(
                formatter,
                "cannot append CSV to the existing file: its first {limit} bytes are blank, which \
                 is as far as the file is read, so its header is out of reach"
            ),
            Self::RecordTooLong => write!(
                formatter,
                "cannot append CSV to the existing file: its first record does not end within the \
                 first {limit} bytes, which is as far as the file is read; no CSV header is that \
                 long, so the file is not one this format can add to"
            ),
            Self::NotAHeader(why) => {
                let why = match why {
                    NotAHeader::NoRecord => "no record could be read",
                    NotAHeader::NotUtf8 => "it is not UTF-8",
                    NotAHeader::NotAsWritten => {
                        "a CSV writer would not have written its names that way"
                    }
                };
                write!(
                    formatter,
                    "cannot append CSV to the existing file: its first record is not a CSV header \
                     ({why}); the file may be in another format, such as JSON lines"
                )
            }
            Self::RepeatedColumn { first, again } => write!(
                formatter,
                "cannot append CSV to the existing file: its header names the same column at \
                 positions {first} and {again}, so a row's cells could not be matched to their \
                 headings"
            ),
            Self::SeparatedOtherwise => formatter.write_str(
                "cannot append CSV to the existing file: its header reads as a single column that \
                 holds a tab or a semicolon, so the file is most likely separated by one of those \
                 rather than by commas, and comma-separated rows would not line up with it; write \
                 to another file, or declare that one column (CsvFormat::with_columns) if the \
                 file really has a single column",
            ),
            Self::ColumnsDiffer {
                declared,
                found,
                at,
            } => write!(
                formatter,
                "cannot append CSV to the existing file: the declared columns do not match its \
                 header ({declared} declared, {found} in the header, first differing at column \
                 {at}); the columns must equal the file's header, name for name and in the same \
                 order, or be left undeclared (CsvFormat::new) so that the file's header is used"
            ),
        }
    }
}

/// The one way an [`AppendRefusal`] becomes the crate's error.
///
/// `?` calls this, so a method returning [`Result`] can use `?` on a
/// `Result<_, AppendRefusal>`.
impl From<AppendRefusal> for Error {
    fn from(refusal: AppendRefusal) -> Self {
        Self::other(refusal.to_string())
    }
}

/// Reads the CSV header at the start of an existing document, or refuses.
///
/// Returns the header's column names in the file's order, or `None` when the
/// document holds nothing but whitespace and so has no header yet.
///
/// # How the header is found
///
/// A UTF-8 byte-order mark is skipped, and so are whole lines of whitespace;
/// if nothing else is there and `whole` says there is nothing more, the
/// document is blank. Otherwise the header is the first record after them,
/// read with the `csv` crate, the same machinery the rows are written with.
/// That is what makes it a record rather than a line: a quoted name may hold
/// a comma or a line break, and splitting on either would misread it.
///
/// A record the reader stopped only because the bytes ran out is not
/// trusted unless the bytes were the whole document. Otherwise the cap may
/// have cut it, and a cut header is a wrong header.
///
/// # How a header is judged plausible
///
/// The names read from the record are written back out with the `csv`
/// crate, once quoting only where needed (what this format writes, and what
/// most writers do) and once quoting every name (the other common style).
/// The header is plausible only if one of those is byte for byte the record
/// in the file. A CSV reader is lenient and will make columns out of almost
/// anything, so reading alone proves nothing; what cannot be faked is that a
/// CSV writer would produce these exact bytes. JSON fails at once, because a
/// CSV writer doubles every quote inside a name and wraps it, and so does
/// anything with a stray quote. Names that are not UTF-8 fail too: item
/// fields are Rust strings, so no row could ever have a cell for one.
///
/// # What a refusal says
///
/// The error type is [`AppendRefusal`], so a refusal can say where in the
/// header the problem is and never what the header says.
fn existing_header(
    existing: &ExistingDocument,
) -> std::result::Result<Option<Vec<String>>, AppendRefusal> {
    // `strip_prefix` returns what follows the prefix when the slice starts
    // with it, and `None` when it does not.
    let head = existing
        .head
        .strip_prefix(UTF8_BOM)
        .unwrap_or(&existing.head);

    // `position` is the index of the first byte the closure accepts, or
    // `None` when it accepts none.
    let Some(first_text) = head.iter().position(|byte| !byte.is_ascii_whitespace()) else {
        if !existing.whole {
            return Err(AppendRefusal::BlankHead);
        }
        return Ok(None);
    };
    // Back up from the first visible byte to the start of its line, so a
    // header whose first name begins with a space keeps the space. The
    // blank lines before it are dropped.
    let (blank, _) = head.split_at(first_text);
    let line_start = blank
        .iter()
        .rposition(|byte| matches!(byte, b'\n' | b'\r'))
        .map_or(0, |at| at + 1);
    let (_, rest) = head.split_at(line_start);

    // `&[u8]` implements `std::io::Read`, so the reader can be pointed
    // straight at the bytes. `has_headers(false)` because the point is to
    // get the header back as an ordinary record.
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(rest);
    let mut record = csv::ByteRecord::new();
    // Neither this failing nor finding no record is expected: the bytes are
    // already in memory, so there is no I/O to fail; a first record sets the
    // row width rather than breaking it; and `rest` starts with a visible
    // byte, so it holds a record. Both are refused anyway rather than
    // unwrapped, and the reader's own message is not passed on, since what it
    // says is not this module's to vouch for.
    let found = reader
        .read_byte_record(&mut record)
        .map_err(|_| AppendRefusal::NotAHeader(NotAHeader::NoRecord))?;
    // Where the next record would start: the header's end, terminator
    // included. `try_from` rather than `as`, which would silently truncate
    // on a platform where `usize` is narrower than `u64`.
    let end = usize::try_from(reader.position().byte())
        .unwrap_or(usize::MAX)
        .min(rest.len());
    if !existing.whole && end == rest.len() {
        return Err(AppendRefusal::RecordTooLong);
    }

    let (terminated, _) = rest.split_at(end);
    let raw = terminated.strip_suffix(b"\n").unwrap_or(terminated);
    let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
    if !found {
        return Err(AppendRefusal::NotAHeader(NotAHeader::NoRecord));
    }
    // `collect` into `Result<Vec<_>, _>` stops at the first name that is not
    // UTF-8 and returns its error, instead of a vector of results.
    let names = record
        .iter()
        .map(|name| std::str::from_utf8(name).map(str::to_owned))
        .collect::<std::result::Result<Vec<String>, _>>()
        .map_err(|_| AppendRefusal::NotAHeader(NotAHeader::NotUtf8))?;
    let written_as = |style| {
        CsvFormat::record(&names, style).is_ok_and(|bytes| bytes.strip_suffix(b"\n") == Some(raw))
    };
    if !(written_as(csv::QuoteStyle::Necessary) || written_as(csv::QuoteStyle::Always)) {
        return Err(AppendRefusal::NotAHeader(NotAHeader::NotAsWritten));
    }

    // `insert` hands back the value a key already had, which here is the
    // position the name was first seen at, so the first repeat stops the
    // loop with both positions.
    let mut seen = BTreeMap::new();
    for (index, name) in names.iter().enumerate() {
        if let Some(first) = seen.insert(name.as_str(), index) {
            return Err(AppendRefusal::RepeatedColumn {
                first: first + 1,
                again: index + 1,
            });
        }
    }
    Ok(Some(names))
}

/// Names a JSON value's shape for an error message.
fn shape_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds an item from a JSON literal.
    fn item(value: serde_json::Value) -> Item {
        Item::from_value(value)
    }

    /// The bytes a format produces, as text.
    fn text(bytes: &[u8]) -> String {
        String::from_utf8_lossy(bytes).into_owned()
    }

    /// Proves JSON lines is one compact object per line, which is the whole
    /// contract a crawler piping into `jq` and every resumed crawl depend on.
    #[test]
    fn json_lines_writes_one_compact_object_per_line() -> Result<()> {
        let mut format = JsonLinesFormat::new();
        let encoded = text(&format.encode(&item(serde_json::json!({ "n": 1 })))?);
        assert_eq!(
            encoded, "{\"n\":1}\n",
            "one line, no spaces, one trailing newline"
        );
        Ok(())
    }

    /// Proves the header is written once, before the first row, and that the
    /// second item does not get one.
    ///
    /// A header emitted per item, or after the row it describes, makes a file
    /// no reader can use; both are a single mis-ordered statement away.
    #[test]
    fn csv_writes_the_header_once_and_first() -> Result<()> {
        let mut format = CsvFormat::new();
        let first = text(&format.encode(&item(serde_json::json!({ "a": 1, "b": 2 })))?);
        assert_eq!(
            first, "a,b\n1,2\n",
            "the header must precede the first row it describes"
        );
        let second = text(&format.encode(&item(serde_json::json!({ "a": 3, "b": 4 })))?);
        assert_eq!(second, "3,4\n", "only the first item carries a header");
        Ok(())
    }

    /// Proves the header, once chosen, is the file's contract: a later item
    /// with an extra field loses that field rather than widening the row, and
    /// one missing a field gets an empty cell rather than a short row.
    ///
    /// Either kind of ragged row makes the file unparseable, which would lose
    /// every item rather than one field.
    #[test]
    fn csv_keeps_every_row_the_width_of_the_header() -> Result<()> {
        let mut format = CsvFormat::new();
        let _ = format.encode(&item(serde_json::json!({ "a": 1, "b": 2 })))?;
        let extra = text(&format.encode(&item(serde_json::json!({ "a": 3, "b": 4, "c": 5 })))?);
        assert_eq!(
            extra, "3,4\n",
            "a field the header does not have is dropped, not appended"
        );
        let missing = text(&format.encode(&item(serde_json::json!({ "a": 6 })))?);
        assert_eq!(
            missing, "6,\n",
            "a field the item does not have is an empty cell, not a short row"
        );
        Ok(())
    }

    /// Proves declared columns beat the first item, in both membership and
    /// order, so a file's shape does not depend on which page answered first.
    #[test]
    fn csv_declared_columns_fix_the_order() -> Result<()> {
        let mut format = CsvFormat::with_columns(["b", "a"]);
        let row = text(&format.encode(&item(serde_json::json!({ "a": 1, "b": 2 })))?);
        assert_eq!(row, "b,a\n2,1\n", "the declared order wins over the item's");
        Ok(())
    }

    /// Proves a cell containing the delimiter is quoted. Without this a
    /// single page title with a comma in it shifts every later column of that
    /// row, and the file still looks like a CSV.
    #[test]
    fn csv_quotes_a_cell_containing_a_comma() -> Result<()> {
        let mut format = CsvFormat::new();
        let row = text(&format.encode(&item(serde_json::json!({ "title": "a, b" })))?);
        assert_eq!(
            row, "title\n\"a, b\"\n",
            "a cell with the delimiter in it must be quoted"
        );
        Ok(())
    }

    /// An existing document holding exactly `text`, the whole of it.
    ///
    /// Never called with an empty `text`, which would be no document; the
    /// fallback only keeps `unwrap`, which the lints deny, out of a helper.
    fn existing(text: &str) -> ExistingDocument {
        ExistingDocument {
            head: text.as_bytes().to_vec(),
            whole: true,
            last_byte: text.as_bytes().last().copied().unwrap_or(b'\n'),
        }
    }

    /// Proves appending a CSV whose columns were never declared uses the
    /// file's own header, in the file's order, rather than guessing one.
    ///
    /// This test used to prove the opposite: that such an append was
    /// refused, with advice to declare the columns. The refusal was right
    /// that inferring would misalign rows, but the file's header was never
    /// read, so the advice led to declaring columns in whatever order the
    /// spider used, which misaligned them just the same. Now the header is
    /// read, and adopting it is the one choice that cannot disagree with it.
    #[test]
    fn csv_adopts_the_file_header_when_columns_are_not_declared() -> Result<()> {
        let mut format = CsvFormat::new();
        format.begin(Some(&existing("b,a\n2,1\n")))?;
        let row = text(&format.encode(&item(serde_json::json!({ "a": 3, "b": 4 })))?);
        assert_eq!(
            row, "4,3\n",
            "the row must follow the file's b,a, not the a,b inference would choose"
        );
        Ok(())
    }

    /// Proves declared columns are checked against the file's header, and
    /// refused when they differ only in order.
    #[test]
    fn csv_declared_columns_must_equal_the_file_header() {
        let Err(err) = CsvFormat::with_columns(["a", "b"]).begin(Some(&existing("b,a\n"))) else {
            panic!("declaring a,b over a file headed b,a must be refused");
        };
        assert!(
            err.to_string().contains("must equal the file's header"),
            "the message must say what the columns have to match: {err}"
        );
        let same = CsvFormat::with_columns(["b", "a"]).begin(Some(&existing("b,a\n")));
        assert!(same.is_ok(), "columns equal to the header append: {same:?}");
    }

    /// Proves a resumed CSV does not repeat the header row.
    #[test]
    fn csv_does_not_repeat_the_header_when_appending() -> Result<()> {
        let mut format = CsvFormat::with_columns(["a"]);
        format.begin(Some(&existing("a\n")))?;
        let row = text(&format.encode(&item(serde_json::json!({ "a": 1 })))?);
        assert_eq!(row, "1\n", "the file already has its header");
        Ok(())
    }

    /// Proves the header is found past a byte-order mark and blank lines, and
    /// that a header written with every name quoted is accepted as well as
    /// one quoted only where needed.
    #[test]
    fn csv_finds_the_header_past_a_bom_and_blank_lines() -> Result<()> {
        let mut format = CsvFormat::new();
        format.begin(Some(&existing(
            "\u{feff}\r\n  \r\n\"url\",\"title\"\r\n/a,A\r\n",
        )))?;
        let row = text(&format.encode(&item(serde_json::json!({ "title": "B", "url": "/b" })))?);
        assert_eq!(
            row, "/b,B\n",
            "the header is url,title, read past the mark and blank lines"
        );
        Ok(())
    }

    /// Proves an item with no field under any column fails, writes nothing,
    /// and does not fix the columns, so the next item is written normally.
    ///
    /// Such an item used to become a row of empty cells, counted as written,
    /// and an empty first item fixed the columns as none at all, so every
    /// later row was empty too.
    #[test]
    fn csv_refuses_an_item_with_no_field_under_any_column() -> Result<()> {
        let mut declared = CsvFormat::with_columns(["a"]);
        let Err(err) = declared.encode(&item(serde_json::json!({ "b": 1 }))) else {
            panic!("an item whose only field has no column must fail");
        };
        assert!(
            err.to_string().contains("none of its 1 fields is a column"),
            "the message must say no field has a column: {err}"
        );
        let row = text(&declared.encode(&item(serde_json::json!({ "a": 1 })))?);
        assert_eq!(
            row, "a\n1\n",
            "the failed item wrote no header, so the next item writes it"
        );

        let mut inferred = CsvFormat::new();
        assert!(
            inferred.encode(&item(serde_json::json!({}))).is_err(),
            "an empty object has no field to put in a row"
        );
        let row = text(&inferred.encode(&item(serde_json::json!({ "a": 1 })))?);
        assert_eq!(
            row, "a\n1\n",
            "the columns are inferred from the first item that has fields"
        );
        Ok(())
    }

    /// Proves the names of fields that are not columns are remembered, so each
    /// is logged once, only up to `UNKNOWN_FIELDS_NAMED`: items whose keys
    /// differ record by record fill the memory to the cap and no further,
    /// every row is still written the width of the header, and the values
    /// dropped past the cap are counted, a name already remembered not among
    /// them.
    ///
    /// Every such name used to be remembered for the life of the feed.
    #[test]
    fn csv_remembers_a_bounded_number_of_dropped_field_names() -> Result<()> {
        let record = |key: &str| {
            let mut fields = serde_json::Map::new();
            fields.insert("url".to_owned(), "u".into());
            fields.insert(key.to_owned(), 1.into());
            item(serde_json::Value::Object(fields))
        };
        let mut format = CsvFormat::with_columns(["url"]);
        let records = UNKNOWN_FIELDS_NAMED * 3;
        for index in 0..records {
            let row = text(&format.encode(&record(&format!("field{index}")))?);
            assert!(
                row.ends_with("\nu\n") || row == "u\n",
                "every row must be the width of the header: {row:?}"
            );
        }
        assert_eq!(
            format.warned.len(),
            UNKNOWN_FIELDS_NAMED,
            "the names remembered must stop at the cap"
        );
        assert!(
            format.unnamed_warned,
            "past the cap, the warning that more are dropped must have been given"
        );
        let past = u64::try_from(records - UNKNOWN_FIELDS_NAMED)
            .map_err(|err| Error::other(err.to_string()))?;
        assert_eq!(format.unnamed_dropped, past);
        format.encode(&record("field0"))?;
        assert_eq!(
            format.unnamed_dropped, past,
            "a name already logged is not counted again"
        );
        assert!(format.finish()?.is_empty(), "CSV has no trailer");
        Ok(())
    }

    /// Proves an item CSV cannot represent fails that item alone, with a
    /// message that says what arrived.
    #[test]
    fn csv_rejects_an_item_that_is_not_an_object() {
        let Err(err) = CsvFormat::new().encode(&item(serde_json::json!(7))) else {
            panic!("a scalar item has no columns and must be refused");
        };
        assert!(
            err.to_string().contains("a number"),
            "the message must say what the item was: {err}"
        );
    }

    /// Proves the XML document is well formed end to end: prologue, root,
    /// one element per item, closing root.
    #[test]
    fn xml_wraps_items_in_one_document() -> Result<()> {
        let mut format = XmlFormat::new();
        let mut document = text(&format.begin(None)?);
        document.push_str(&text(&format.encode(&item(serde_json::json!({ "n": 1 })))?));
        document.push_str(&text(&format.finish()?));
        assert_eq!(
            document,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<items>\n  <item>\n    <n>1</n>\n  </item>\n</items>\n"
        );
        Ok(())
    }

    /// Proves a list keeps its shape: each element a `<value>` inside the
    /// field's tag, a list inside a list nested the same way, and an empty
    /// list still an element.
    #[test]
    fn xml_writes_a_list_as_values_in_its_field() -> Result<()> {
        let mut format = XmlFormat::new();
        let encoded = text(&format.encode(&item(serde_json::json!({
            "tags": ["a", "b"],
            "grid": [[1, 2], [3]],
            "none": [],
        })))?);
        assert_eq!(
            encoded,
            "  <item>\n    <tags>\n      <value>a</value>\n      <value>b</value>\n    </tags>\n    \
             <grid>\n      <value>\n        <value>1</value>\n        <value>2</value>\n      \
             </value>\n      <value>\n        <value>3</value>\n      </value>\n    </grid>\n    \
             <none/>\n  </item>\n"
        );
        Ok(())
    }

    /// Proves the characters that would end an element early are escaped.
    ///
    /// One page title containing `&` or `<` is enough to make the whole
    /// document unparseable, and the crawl would report success over it.
    #[test]
    fn xml_escapes_text_that_would_break_the_document() -> Result<()> {
        let mut format = XmlFormat::new();
        let encoded = text(&format.encode(&item(serde_json::json!({ "t": "a & b <c>" })))?);
        assert!(
            encoded.contains("a &amp; b &lt;c&gt;"),
            "reserved characters must be escaped: {encoded}"
        );
        Ok(())
    }

    /// Proves a field name that is not a legal XML name is made into one, and
    /// that the document holding it parses.
    ///
    /// Item keys are whatever a spider put in a JSON object; `content type`
    /// or `2nd` would otherwise produce a document no parser accepts.
    #[test]
    fn xml_makes_field_names_legal() -> Result<()> {
        let value = serde_json::json!({ "content type": 1, "2nd": 2 });
        let mut format = XmlFormat::new();
        let encoded = text(&format.encode(&item(value.clone()))?);
        assert!(
            encoded.contains("<content_type>") && encoded.contains("<_2nd>"),
            "illegal names must be repaired, not emitted: {encoded}"
        );
        parse_xml(&xml_document(&mut XmlFormat::new(), &[value])?);
        Ok(())
    }

    /// Writes a whole XML document for `values`: prologue, one element per
    /// item, closing root.
    fn xml_document(format: &mut XmlFormat, values: &[serde_json::Value]) -> Result<String> {
        let mut document = text(&format.begin(None)?);
        for value in values {
            document.push_str(&text(&format.encode(&item(value.clone()))?));
        }
        document.push_str(&text(&format.finish()?));
        Ok(document)
    }

    /// Parses `document`, failing the test with the parser's message and the
    /// document itself if it is not well-formed XML.
    ///
    /// Looking for substrings of the output is what let names XML does not
    /// allow go unnoticed: `<price_per_m²>` contains every substring a test
    /// would think to look for. Only a parser checks the whole grammar.
    /// roxmltree is used because it checks names and characters against the
    /// XML 1.0 productions; quick-xml, tried first, accepted a raw form feed.
    fn parse_xml(document: &str) -> roxmltree::Document<'_> {
        // `Document<'_>` borrows from `document`: the parsed tree points into
        // the string rather than copying it, so it cannot outlive it.
        match roxmltree::Document::parse(document) {
            Ok(parsed) => parsed,
            Err(err) => {
                panic!("the exporter wrote a document no XML parser accepts ({err}):\n{document}")
            }
        }
    }

    /// Proves a document built from hostile field names and values is
    /// well-formed XML, and that the repair changes only what XML forbids.
    ///
    /// Every input here either broke the exporter or plausibly could: each C0
    /// control, U+FFFE and U+FFFF in text; `²` and `µ`, which Unicode calls
    /// alphanumeric and XML does not allow in a name; `·`, a combining accent,
    /// a digit, a hyphen, a colon or nothing at the start of a name. Emoji,
    /// Hebrew, Arabic and names starting `xml` are legal and must come
    /// through unchanged, so a fix that replaced everything unfamiliar would
    /// fail too.
    #[test]
    fn xml_survives_hostile_names_and_text() -> Result<()> {
        let all_c0: String = ('\u{0}'..='\u{1F}').collect();
        // Every C0 control, the two characters XML excludes above U+FFFD,
        // then characters it allows that must survive as they are.
        let hostile_text: String = all_c0
            .chars()
            .chain([
                '\u{FFFE}', '\u{FFFF}', '²', 'µ', '·', '😀', 'ש', 'م', '\u{200F}',
            ])
            .collect();
        // Worked out by hand from the `Char` production rather than by
        // calling the code under test: tab, line feed and carriage return
        // stay, every other control and the two noncharacters become U+FFFD.
        let expected_text: String = hostile_text
            .chars()
            .map(|character| match character {
                '\t' | '\n' | '\r' => character,
                '\u{0}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => '\u{FFFD}',
                other => other,
            })
            .collect();
        let controls_key = format!("k{all_c0}");
        let controls_name = format!("k{}", "_".repeat(0x20));

        // (field name as the spider wrote it, the element name it must become)
        let mut names = vec![
            ("title", "title"),
            ("price_usd", "price_usd"),
            ("text", "text"),
            ("price_per_m²", "price_per_m_"),
            ("µm", "_m"),
            ("a·b", "a·b"),
            ("·dot", "_·dot"),
            ("\u{301}accent", "_\u{301}accent"),
            ("", "_"),
            ("123", "_123"),
            ("-x", "_-x"),
            ("a:b", "a_b"),
            ("😀", "😀"),
            ("שלום", "שלום"),
            ("مرحبا", "مرحبا"),
            ("rtl\u{200F}mark", "rtl_mark"),
            ("xml", "xml"),
            ("XMLfeed", "XMLfeed"),
            ("\u{FFFE}", "_"),
            (controls_key.as_str(), controls_name.as_str()),
        ];
        // The object is filled in sorted order, so the expected element order
        // is the same whether it iterates as inserted (serde_json's
        // `preserve_order`, which `scratchy` enables) or sorted.
        names.sort_unstable();
        let mut fields = serde_json::Map::new();
        for (key, _) in &names {
            let value = if *key == "text" {
                serde_json::json!(hostile_text)
            } else {
                serde_json::json!(1)
            };
            fields.insert((*key).to_owned(), value);
        }

        let document = xml_document(&mut XmlFormat::new(), &[serde_json::Value::Object(fields)])?;
        let parsed = parse_xml(&document);
        let Some(written) = parsed.root_element().first_element_child() else {
            panic!("the document must hold the item's element:\n{document}");
        };
        let tags: Vec<&str> = written
            .children()
            .filter(roxmltree::Node::is_element)
            .map(|node| node.tag_name().name())
            .collect();
        let expected_tags: Vec<&str> = names.iter().map(|(_, name)| *name).collect();
        assert_eq!(
            tags, expected_tags,
            "each field name must be repaired where XML forbids it and kept \
             where XML allows it"
        );
        let text_field = written.children().find(|node| node.has_tag_name("text"));
        assert_eq!(
            text_field.and_then(|node| node.text()),
            Some(expected_text.as_str()),
            "text must come back out of a parser as it went in, except for the \
             characters XML cannot hold, which must read as U+FFFD"
        );
        Ok(())
    }

    /// The characters worth asking a parser about: every one up to U+02FF,
    /// which takes in ASCII, `²`, `µ` and `·`, and then the character on
    /// each side of, and at, every endpoint of the ranges in XML 1.0's
    /// `Char`, `NameStartChar` and `NameChar` productions.
    ///
    /// Probing all 1.1 million characters took eleven seconds in a debug
    /// build. An endpoint typed one off is caught by its neighbours just as
    /// surely, in a fraction of the time.
    fn characters_to_probe() -> Vec<char> {
        // Endpoints below U+0300 are left out, because every character there
        // is probed anyway.
        const ENDPOINTS: [u32; 25] = [
            0x2FF, 0x300, 0x36F, 0x370, 0x37D, 0x37F, 0x1FFF, 0x200C, 0x200D, 0x203F, 0x2040,
            0x2070, 0x218F, 0x2C00, 0x2FEF, 0x3001, 0xD7FF, 0xE000, 0xF900, 0xFDCF, 0xFDF0, 0xFFFD,
            0x1_0000, 0xE_FFFF, 0x10_FFFF,
        ];
        let neighbours = ENDPOINTS
            .iter()
            .flat_map(|&endpoint| [endpoint - 1, endpoint, endpoint + 1]);
        // `char::from_u32` returns `None` for a surrogate or anything past
        // U+10FFFF, and `filter_map` drops those, since no `char` holds them.
        (0..=0x2FF)
            .chain(neighbours)
            .filter_map(char::from_u32)
            .collect()
    }

    /// Proves `xml_name` keeps exactly the characters a conforming parser
    /// accepts in a name, in first place and after it, and that what it
    /// writes always parses.
    ///
    /// roxmltree's name tables were written from the same specification by
    /// someone else, which is what makes it a check on these rather than a
    /// copy of them. A key is legal when a parser reads `<key/>` back with
    /// that exact name; a trailing space, say, parses but reads as a
    /// shorter name.
    #[test]
    fn xml_name_agrees_with_a_parser_on_every_range_boundary() {
        for character in characters_to_probe() {
            for key in [character.to_string(), format!("a{character}")] {
                let name = xml_name(&key);
                let written = format!("<{name}/>");
                assert_eq!(
                    parse_xml(&written).root_element().tag_name().name(),
                    name,
                    "the name written for {key:?} must read back unchanged"
                );
                let legal = roxmltree::Document::parse(&format!("<{key}/>"))
                    .is_ok_and(|document| document.root_element().tag_name().name() == key);
                assert_eq!(
                    name == key,
                    legal,
                    "{key:?} (U+{:04X}) must be kept if and only if XML allows it \
                     there; it was written as {name:?}",
                    u32::from(character)
                );
            }
        }
    }

    /// Proves `escape` keeps exactly the characters a conforming parser
    /// accepts in text, replaces the rest with U+FFFD, and always writes
    /// text that parses back to what it meant.
    ///
    /// A character reference is a character's spelling that cannot collide
    /// with markup, so a parser accepting `&#x..;` is the plainest statement
    /// that XML allows the character at all.
    #[test]
    fn xml_text_agrees_with_a_parser_on_every_range_boundary() {
        for character in characters_to_probe() {
            let written = format!("<t>{}</t>", escape(&character.to_string()));
            let allowed =
                roxmltree::Document::parse(&format!("<t>&#x{:X};</t>", u32::from(character)))
                    .is_ok();
            let expected = if allowed {
                character
            } else {
                char::REPLACEMENT_CHARACTER
            };
            assert_eq!(
                parse_xml(&written).root_element().text(),
                Some(expected.to_string().as_str()),
                "U+{:04X} must read back as itself if XML allows it and as U+FFFD \
                 if not",
                u32::from(character)
            );
        }
    }

    /// Proves XML refuses to append rather than writing a second prologue
    /// and a second root into one file.
    #[test]
    fn xml_refuses_to_append() {
        let Err(err) = XmlFormat::new().begin(Some(&existing("<items/>\n"))) else {
            panic!("an XML document cannot be appended to");
        };
        assert!(
            err.to_string().contains("one root element"),
            "the message must say why: {err}"
        );
    }
}
