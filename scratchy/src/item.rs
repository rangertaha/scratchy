//! Scraped items: JSON-shaped values produced by spiders and consumed by
//! pipelines.
//!
//! # Where this fits in the crawl
//!
//! A spider callback returns `Output`s (see `spider.rs`); those that are
//! items are handed to the `ItemPipeline` chain (see `pipeline`), which can
//! validate, enrich or drop them, and then to the exporters (see `export`).
//! Every pipeline and exporter sees the same `Item` type, so the framework
//! never needs to know a spider's own structs.
//!
//! # Why a JSON value
//!
//! Scrapy items are dict-like, and a `serde_json::Value` is the closest Rust
//! equivalent: any serialisable struct converts into one with `Item::new`,
//! pipelines can inspect fields by name without knowing the type, and
//! exporters can write it out directly. A spider that wants its typed struct
//! back in a pipeline calls `Item::deserialize`.
//!
//! # Read next
//!
//! `pipeline` for how items are processed, `signals.rs` for the
//! `ItemScraped` and `ItemDropped` events that carry items to extensions.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Result;

/// A scraped item. Internally a JSON value so that pipelines and exporters can
/// handle any shape; spiders usually build one from their own `Serialize`
/// type with [`Item::new`].
///
/// This is a "newtype": a tuple struct with one field, `Item(Value)`. It
/// costs nothing at runtime and lets the crate attach its own methods and
/// trait impls to what is otherwise a foreign type. `#[serde(transparent)]`
/// makes the wrapper invisible to serde, so an `Item` serialises as the bare
/// JSON value, not as `{"0": ...}`. `PartialEq` and `Eq` are derived so tests
/// can compare items directly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Item(Value);

impl Item {
    /// Serialises `value` into an item.
    ///
    /// `T: Serialize + ?Sized` accepts unsized types such as `str` and `[T]`
    /// behind a reference, which the default implicit `Sized` bound would
    /// reject. Taking `&T` rather than `T` avoids moving the caller's value.
    pub fn new<T: Serialize + ?Sized>(value: &T) -> Result<Self> {
        // Serialisation can fail (for example a map with non-string keys),
        // hence the `Result`; `?` converts the serde error to `Error::Serde`.
        Ok(Self(serde_json::to_value(value)?))
    }

    /// Wraps an existing JSON value.
    #[must_use]
    pub fn from_value(value: Value) -> Self {
        Self(value)
    }

    /// Borrows the underlying JSON value.
    ///
    /// `&self.0` borrows field `0` of the tuple struct; the returned reference
    /// cannot outlive the item.
    #[must_use]
    pub fn value(&self) -> &Value {
        &self.0
    }

    /// Unwraps into the underlying JSON value.
    ///
    /// Takes `self` by value, consuming the item: after this call the `Item`
    /// no longer exists and the caller owns the `Value` outright.
    #[must_use]
    pub fn into_value(self) -> Value {
        self.0
    }

    /// Reads a field of an object item.
    ///
    /// Returns `None` when the item is not an object or the key is missing.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// Sets a field, converting the item into an object if it is not one.
    ///
    /// A scalar or array item is replaced by an empty object first, because
    /// a field can only live inside an object. `impl Into<Value>` accepts
    /// numbers, strings, booleans, and anything else `serde_json` converts.
    pub fn insert(&mut self, key: &str, value: impl Into<Value>) {
        if !self.0.is_object() {
            self.0 = Value::Object(serde_json::Map::new());
        }
        // `as_object_mut` returns `Some` here because of the check above;
        // the `if let` handles the `Option` without a panic-prone unwrap.
        if let Some(map) = self.0.as_object_mut() {
            map.insert(key.to_owned(), value.into());
        }
    }

    /// Deserialises the item into a concrete type.
    ///
    /// Fails when the JSON shape does not match `T`.
    pub fn deserialize<T: DeserializeOwned>(&self) -> Result<T> {
        // `from_value` consumes its argument, so the value is cloned to
        // leave the item intact for later pipelines.
        Ok(serde_json::from_value(self.0.clone())?)
    }

    /// Serialises the item as compact JSON.
    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string(&self.0)?)
    }
}

/// Lets a `Value` be converted with `.into()` or `Item::from`, so functions
/// taking `impl Into<Item>` accept raw JSON values as well.
impl From<Value> for Item {
    fn from(value: Value) -> Self {
        Self(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny user-defined item type, as a spider would declare it.
    ///
    /// `PartialEq` is derived so the test can `assert_eq!` the round-tripped
    /// struct against the original; `Eq` is not, because `f64` has no total
    /// equality (`NaN != NaN`).
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Product {
        /// Display name, becomes the `"name"` key of the JSON object.
        name: String,
        /// Unit price, becomes the `"price"` key as a JSON number.
        price: f64,
    }

    /// Proves that a struct converts into an item whose fields are readable
    /// by name, and converts back into the identical struct.
    #[test]
    fn round_trips_a_struct() -> Result<()> {
        let product = Product {
            name: "pen".into(),
            price: 1.5,
        };
        let item = Item::new(&product)?;
        assert_eq!(item.get("name"), Some(&Value::from("pen")));
        assert_eq!(item.deserialize::<Product>()?, product);
        Ok(())
    }

    /// Proves an item's keys are written in the order the item holds them, in
    /// every build: a struct's fields as declared, then inserted fields as
    /// inserted.
    ///
    /// The item's JSON is an outward surface. Its key order came from
    /// `serde_json`'s `preserve_order` feature, which a database dependency
    /// once turned on through one of its own, so the released binary kept the
    /// order while a library build without it sorted the keys. No two
    /// adjacent keys here are in alphabetical order, so sorting cannot pass.
    #[test]
    fn keys_are_written_in_the_order_the_item_holds_them() -> Result<()> {
        /// A page as a spider might declare it, fields not in sorted order.
        #[derive(Serialize)]
        struct Page {
            /// The first key written.
            url: &'static str,
            /// The second.
            title: &'static str,
        }
        let mut item = Item::new(&Page {
            url: "https://example.com/",
            title: "Home",
        })?;
        item.insert("status", 200);
        item.insert("links", 3);
        assert_eq!(
            item.to_json()?,
            r#"{"url":"https://example.com/","title":"Home","status":200,"links":3}"#,
            "keys must come out in the order the item holds them, not sorted: `scratchy` must \
             enable serde_json's `preserve_order` itself rather than rely on a dependency to"
        );
        Ok(())
    }

    /// Proves that `insert` on a non-object item replaces it with an object
    /// rather than failing or being silently ignored.
    #[test]
    fn insert_upgrades_scalars_to_objects() {
        let mut item = Item::from_value(Value::from(1));
        item.insert("a", 2);
        assert_eq!(item.get("a"), Some(&Value::from(2)));
    }
}
