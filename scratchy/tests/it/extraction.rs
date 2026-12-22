//! `scratchy::extract` on fixed pages: type expressions, each transform on
//! fixed inputs, stages nested over list and dict parents, a regular
//! expression's shape following its pattern, a list prop against a scalar
//! one, what is dropped and counted, and what compiling a schema finds
//! wrong.

use std::fmt::Write as _;

use anyhow::{Context as _, Result, ensure};
use scratchy::extract::date::Reading;
use scratchy::extract::transform::{self, Context, TransformSpec};
use scratchy::extract::{
    Drop, Extracted, Extractor, Fill, Level, MAX_NODE_VISITS, MAX_NODES, MAX_RECORD_DEPTH,
    MAX_THEN_DEPTH, Page, PropType, Schema,
};
use scratchy::prelude::*;
use scratchy::reexports::serde_json::{self, Value, json};
use scratchy::reexports::{bytes::Bytes, http, scraper::Html};

/// A response for `https://news.example/a/1`, with no body of its own.
fn response() -> Result<Response> {
    Ok(Response::new(
        Request::get("https://news.example/a/1")?,
        Url::parse("https://news.example/a/1")?,
        http::StatusCode::OK,
        http::HeaderMap::new(),
        Bytes::new(),
    ))
}

/// The schema `props` (JSON, as an extractor writes them) names.
fn schema(props: Value) -> Result<Schema> {
    let mut schema = json!({"name": "k"});
    schema["props"] = props;
    serde_json::from_value(schema).context("a schema")
}

/// What a schema without a root found on a page: its one record, or an
/// empty one, and what was dropped.
#[derive(Debug)]
struct One {
    value: serde_json::Map<String, Value>,
    fill: Fill,
    dropped: Vec<Drop>,
}

impl One {
    /// `found`'s one record, of a schema declaring `declared` props.
    fn of(found: Extracted, declared: usize) -> Self {
        let record = found.records.into_iter().next();
        Self {
            fill: record.as_ref().map_or(
                Fill {
                    filled: 0,
                    declared,
                },
                |record| record.fill,
            ),
            value: record.map(|record| record.value).unwrap_or_default(),
            dropped: found.dropped,
        }
    }
}

/// What the schema of `props` finds on the HTML page `body`.
fn extract(props: Value, body: &str) -> Result<One> {
    let declared = props.as_array().map_or(0, Vec::len);
    let mut schema = json!({"name": "k"});
    schema["props"] = props;
    Ok(One::of(records(schema, body)?, declared))
}

/// What the schema `schema` (JSON) finds on the HTML page `body`, every
/// record.
fn records(schema: Value, body: &str) -> Result<Extracted> {
    let response = response()?;
    let doc = Html::parse_document(body);
    let schema: Schema = serde_json::from_value(schema).context("a schema")?;
    Ok(Extractor::new(&schema).apply(&Page::html(&response, &doc)))
}

/// The paths and levels compiling the schema of `props` finds wrong.
fn problems(props: Value) -> Result<Vec<(String, Level)>> {
    Ok(Extractor::check(&schema(props)?)
        .into_iter()
        .map(|problem| (problem.path, problem.level))
        .collect())
}

/// What the transform `spec` makes of `values`, the values kept and the
/// refusals' count.
fn apply(spec: &TransformSpec, values: Vec<Value>) -> Result<(Vec<Value>, usize)> {
    let built = transform::build(spec).map_err(anyhow::Error::msg)?;
    let base = Url::parse("https://news.example/a/1")?;
    let applied = built.apply(values, &Context { base: &base });
    Ok((applied.values, applied.refused.len()))
}

/// Proves every type expression the grammar has parses and prints back
/// the same, and what is not one does not parse.
#[test]
fn type_expressions_parse_and_print_back() -> Result<()> {
    for text in [
        "string",
        "number",
        "bool",
        "date",
        "object",
        "dict",
        "list(string)",
        "list(dict)",
        "list(list(number))",
    ] {
        let parsed = PropType::parse(text).map_err(anyhow::Error::msg)?;
        ensure!(parsed.to_string() == text, "{text} printed {parsed}");
    }
    ensure!(PropType::parse(" list( string ) ")? == PropType::List(Box::new(PropType::String)));
    for text in [
        "",
        "text",
        "list",
        "list()",
        "list(string",
        "list(string))",
        "lists(string)",
        "String",
        "list(list(list(list(list(string)))))",
    ] {
        ensure!(PropType::parse(text).is_err(), "{text:?} parsed");
    }
    Ok(())
}

/// Proves each transform does what the catalogue says on fixed inputs.
#[test]
fn each_transform_on_fixed_inputs() -> Result<()> {
    let one = |spec: TransformSpec, input: Value| -> Result<Value> {
        let (values, refused) = apply(&spec, vec![input])?;
        ensure!(refused == 0, "{spec:?} refused");
        values.into_iter().next().context("no value")
    };
    let date = TransformSpec::new("date");
    ensure!(
        one(date.clone(), json!("2026-10-28T12:00:00+02:00"))? == json!("2026-10-28T10:00:00Z")
    );
    ensure!(
        one(date.clone(), json!("Wed, 28 Oct 2026 10:00:00 +0000"))?
            == json!("2026-10-28T10:00:00Z")
    );
    ensure!(one(date.clone(), json!("October 28, 2026"))? == json!("2026-10-28T00:00:00Z"));
    let formatted = TransformSpec::new("date")
        .with("format", "%d.%m.%Y %H:%M")
        .with("timezone", "+01:00");
    ensure!(one(formatted.clone(), json!("28.10.2026 11:30"))? == json!("2026-10-28T10:30:00Z"));
    ensure!(
        apply(&formatted, vec![json!("2026-10-28")])?.1 == 1,
        "a format is strict"
    );
    let rfc = TransformSpec::new("date").with("format", "%Y-%m-%dT%H:%M:%S%.f%z");
    for (text, instant) in [
        ("2026-10-28T12:00:00+02:00", "2026-10-28T10:00:00Z"),
        ("2026-10-28T12:00:00.5+0200", "2026-10-28T10:00:00.5Z"),
    ] {
        ensure!(one(rfc.clone(), json!(text))? == json!(instant), "{text}");
    }

    ensure!(one(TransformSpec::new("number"), json!("$1,234.50"))? == json!(1234.5));
    ensure!(one(TransformSpec::new("number"), json!("4 out of 5"))? == json!(4));
    let european = TransformSpec::new("number")
        .with("decimal", ",")
        .with("thousands", ".");
    ensure!(one(european.clone(), json!("1.234,5"))? == json!(1234.5));
    ensure!(one(european.clone(), json!(",5"))? == json!(0.5));
    ensure!(one(european.clone(), json!("-,5 €"))? == json!(-0.5));
    ensure!(one(european.clone(), json!("Nr,5"))? == json!(5));
    ensure!(one(european, json!(".5"))? == json!(5));
    ensure!(apply(&TransformSpec::new("number"), vec![json!("none")])?.1 == 1);

    ensure!(one(TransformSpec::new("bool"), json!("Yes"))? == json!(true));
    ensure!(one(TransformSpec::new("bool"), json!("off"))? == json!(false));
    ensure!(one(TransformSpec::new("trim"), json!("  a b  "))? == json!("a b"));
    ensure!(one(TransformSpec::new("lower"), json!("AbC"))? == json!("abc"));
    ensure!(one(TransformSpec::new("upper"), json!("AbC"))? == json!("ABC"));
    ensure!(
        one(
            TransformSpec::new("strip_html"),
            json!("<p>Fish &amp; <b>chips</b></p>")
        )? == json!("Fish & chips")
    );
    // A `<` opens a tag only before a letter, `/`, `!` or `?`: any other
    // is text, and the text after it is kept.
    for (marked, text) in [
        (
            "5 < 10 analysts expected <b>a cut</b>",
            "5 < 10 analysts expected a cut",
        ),
        ("Heart <3 this recipe", "Heart <3 this recipe"),
        ("a<b", "a"),
        ("x <= y</p>", "x <= y"),
        ("<!-- note -->kept<?php ?>", "kept"),
        ("1 &lt; 2 <", "1 < 2 <"),
    ] {
        let stripped = one(TransformSpec::new("strip_html"), json!(marked))?;
        ensure!(stripped == json!(text), "{marked:?} made {stripped}");
    }
    ensure!(
        one(TransformSpec::new("absolute_url"), json!("../b/2"))?
            == json!("https://news.example/b/2")
    );
    let replace = TransformSpec::new("replace")
        .with("pattern", r"(\d+) min")
        .with("with", "PT${1}M");
    ensure!(one(replace, json!("25 min"))? == json!("PT25M"));
    ensure!(
        one(
            TransformSpec::new("truncate").with("chars", 3),
            json!("héllo")
        )? == json!("hél")
    );

    let split = TransformSpec::new("split").with("on", ",");
    ensure!(apply(&split, vec![json!("a, b,,c")])?.0 == [json!("a"), json!("b"), json!("c")]);
    let join = TransformSpec::new("join").with("with", " ");
    ensure!(apply(&join, vec![json!("a"), json!("b")])?.0 == [json!("a b")]);
    ensure!(apply(&TransformSpec::new("first"), vec![json!(1), json!(2)])?.0 == [json!(1)]);
    ensure!(apply(&TransformSpec::new("last"), vec![json!(1), json!(2)])?.0 == [json!(2)]);
    let default = TransformSpec::new("default").with("value", "none");
    ensure!(apply(&default, Vec::new())?.0 == [json!("none")]);
    ensure!(apply(&default, vec![json!("x")])?.0 == [json!("x")]);
    Ok(())
}

/// Whether `value` holds nothing but blank text: empty or white space, or
/// a list or dict of nothing else.
fn all_blank(value: &Value) -> bool {
    match value {
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.iter().all(all_blank),
        Value::Object(map) => map.values().all(all_blank),
        _ => false,
    }
}

/// Proves no transform the catalogue lists makes a value of a blank one
/// (empty or white space text, alone, in a list or in a dict), each built
/// with the parameters most likely to: `absolute_url` made the page's own
/// URL of `content=""`, and a scalar prop kept it before its next
/// selector. `default` makes a value of none, never of a blank one. A
/// transform added to the catalogue without parameters here fails.
#[test]
fn no_transform_makes_a_value_of_a_blank_one() -> Result<()> {
    let built = [
        TransformSpec::new("absolute_url"),
        TransformSpec::new("bool"),
        TransformSpec::new("date").with("format", "%Y-%m-%d"),
        TransformSpec::new("default").with("value", "made"),
        TransformSpec::new("first"),
        TransformSpec::new("join").with("with", ","),
        TransformSpec::new("last"),
        TransformSpec::new("lower"),
        TransformSpec::new("number"),
        TransformSpec::new("replace")
            .with("pattern", r"^\s*$")
            .with("with", "made"),
        TransformSpec::new("split").with("on", ","),
        TransformSpec::new("strip_html"),
        TransformSpec::new("trim"),
        TransformSpec::new("truncate").with("chars", 3),
        TransformSpec::new("upper"),
    ];
    let listed: Vec<&str> = transform::catalogue().map(|entry| entry.name).collect();
    let tried: Vec<&str> = built.iter().map(|spec| spec.name.as_str()).collect();
    ensure!(listed == tried, "the catalogue {listed:?}, tried {tried:?}");
    for spec in &built {
        for blank in [
            json!(""),
            json!("  \n"),
            json!(["", " "]),
            json!({"a": "", "b": "\t"}),
        ] {
            let (made, _) = apply(spec, vec![blank.clone(), blank.clone()])?;
            ensure!(
                made.iter().all(all_blank),
                "{} made {made:?} of {blank}",
                spec.name
            );
        }
    }
    Ok(())
}

/// Proves an `og:image` with an empty `content`, or a fragment alone, is
/// no image: the prop's next selector is read, not the page's own URL,
/// and a lazy-loaded `src=""` is passed over for the next element's.
#[test]
fn a_blank_url_is_no_value_and_the_next_selector_is_read() -> Result<()> {
    let absolute = json!([{"name": "absolute_url"}]);
    let props = json!([
        {"name": "image", "selectors": [
            {"kind": "attr", "value": "meta[property='og:image']@content",
             "priority": 2, "transforms": absolute},
            {"kind": "attr", "value": "meta[name='twitter:image']@content",
             "priority": 1, "transforms": absolute},
        ]},
        {"name": "lead", "selectors": [
            {"kind": "attr", "value": "img@src", "transforms": absolute},
        ]},
    ]);
    for og in ["", "  ", "#", "#top"] {
        let page = format!(
            r#"<html><head><meta property="og:image" content="{og}">
               <meta name="twitter:image" content="/t.jpg"></head>
               <body><img src=""><img src="/lead.jpg"></body></html>"#
        );
        let found = extract(props.clone(), &page)?;
        ensure!(
            found.value.get("image") == Some(&json!("https://news.example/t.jpg")),
            "{og:?}: {found:?}"
        );
        ensure!(
            found.value.get("lead") == Some(&json!("https://news.example/lead.jpg")),
            "{og:?}: {found:?}"
        );
    }
    Ok(())
}

/// Proves an unknown transform, an unknown or missing parameter and a bad
/// one are each refused when the transform is built.
#[test]
fn a_transform_is_refused_for_its_name_or_its_parameters() {
    for spec in [
        TransformSpec::new("datetime"),
        TransformSpec::new("trim").with("chars", 1),
        TransformSpec::new("replace").with("pattern", "a"),
        TransformSpec::new("replace")
            .with("pattern", "(")
            .with("with", ""),
        TransformSpec::new("date").with("format", "%Q"),
        TransformSpec::new("date").with("timezone", "Mars/Olympus"),
        TransformSpec::new("number")
            .with("decimal", ",")
            .with("thousands", ","),
        TransformSpec::new("truncate").with("chars", 0),
        TransformSpec::new("split").with("on", ""),
        TransformSpec::new("default"),
    ] {
        assert!(transform::build(&spec).is_err(), "{spec:?} was built");
    }
}

/// Proves a `css` stage's elements each feed its nested stages: an `attr`
/// naming the attribute alone, and a `regex` on each row's text, the
/// results collected in order and a row the regex refuses dropped and
/// counted.
#[test]
fn nested_stages_run_on_each_element_a_list_parent_yields() -> Result<()> {
    let found = extract(
        json!([
            {"name": "published", "kind": "date", "selectors": [
                {"kind": "css", "value": "time", "then": [{"kind": "attr", "value": "datetime"}]}
            ]},
            {"name": "prices", "kind": "list(number)", "selectors": [
                {"kind": "css", "value": "li", "then": [{"kind": "regex", "value": r"(\d+) EUR"}]}
            ]},
        ]),
        r#"<time datetime="2026-10-28T12:00:00+02:00">today</time>
           <ul><li>Tea 3 EUR</li><li>Sold out</li><li>Cake 5 EUR</li></ul>"#,
    )?;
    ensure!(
        found.value["published"] == json!("2026-10-28T10:00:00Z"),
        "{found:?}"
    );
    ensure!(found.value["prices"] == json!([3, 5]), "{found:?}");
    ensure!(found.dropped.len() == 1, "{:?}", found.dropped);
    let drop = &found.dropped[0];
    ensure!(
        drop.prop == "prices"
            && drop.stage == "selectors[0].then[0]"
            && drop.value == "Sold out"
            && drop.reason == "matched nothing",
        "{drop:?}"
    );
    Ok(())
}

/// Proves a regular expression's shape follows its pattern: named groups
/// a dict per match, one group its text, no group the whole match,
/// several unnamed groups a list of their texts.
#[test]
fn a_regex_stage_shape_follows_its_pattern() -> Result<()> {
    let page = "<p>Paris 75001, Lyon 69001</p>";
    let found = extract(
        json!([
            {"name": "place", "kind": "dict", "selectors": [
                {"kind": "regex", "value": r"(?P<city>[A-Z][a-z]+) (?P<zip>\d+)"}
            ]},
            {"name": "places", "kind": "list(dict)", "selectors": [
                {"kind": "regex", "value": r"(?P<city>[A-Z][a-z]+) (?P<zip>\d+)"}
            ]},
            {"name": "zip", "kind": "string", "selectors": [{"kind": "regex", "value": r"[A-Z][a-z]+ (\d+)"}]},
            {"name": "whole", "kind": "string", "selectors": [{"kind": "regex", "value": r"[A-Z][a-z]+ \d+"}]},
            {"name": "pairs", "kind": "list(string)", "selectors": [
                {"kind": "regex", "value": r"([A-Z][a-z]+) (\d+)"}
            ]},
        ]),
        page,
    )?;
    ensure!(
        found.value["place"] == json!({"city": "Paris", "zip": "75001"}),
        "{found:?}"
    );
    ensure!(
        found.value["places"]
            == json!([{"city": "Paris", "zip": "75001"}, {"city": "Lyon", "zip": "69001"}])
    );
    ensure!(found.value["zip"] == json!("75001"));
    ensure!(found.value["whole"] == json!("Paris 75001"));
    ensure!(found.value["pairs"] == json!(["Paris", "75001", "Lyon", "69001"]));
    ensure!(found.dropped.is_empty(), "{:?}", found.dropped);
    Ok(())
}

/// Proves a dict parent's nested stages run on each of its values, key by
/// key, and that `field` narrows one to that key.
#[test]
fn nested_stages_run_on_each_value_a_dict_parent_yields() -> Result<()> {
    let found = extract(
        json!([
            {"name": "place", "kind": "dict", "selectors": [{
                "kind": "regex", "value": r"(?P<city>[a-z]+) (?P<zip>\d+)",
                "then": [{"kind": "regex", "field": "zip", "value": r"^(\d\d)"}],
                "transforms": [{"name": "upper"}]
            }]},
        ]),
        "<p>paris 75001</p>",
    )?;
    ensure!(
        found.value["place"] == json!({"city": "PARIS", "zip": "75"}),
        "{found:?}"
    );
    Ok(())
}

/// Proves a list prop keeps every value and a scalar one the first by
/// priority, and that a value which does not fit the type is dropped and
/// counted at `kind` while a later one fills the prop.
#[test]
fn a_list_prop_keeps_every_value_and_a_scalar_the_first() -> Result<()> {
    let page = r#"<span class="n">many</span><span class="n">12</span><span class="n">30</span>
                  <h1>Low</h1><h2>High</h2>"#;
    let found = extract(
        json!([
            {"name": "all", "kind": "list(string)", "selectors": [{"kind": "css", "value": ".n"}]},
            {"name": "count", "kind": "number", "selectors": [{"kind": "css", "value": ".n"}]},
            {"name": "title", "selectors": [
                {"kind": "css", "value": "h1"},
                {"kind": "css", "value": "h2", "priority": 1}
            ]},
        ]),
        page,
    )?;
    ensure!(
        found.value["all"] == json!(["many", "12", "30"]),
        "{found:?}"
    );
    ensure!(found.value["count"] == json!(12), "{found:?}");
    ensure!(found.value["title"] == json!("High"), "{found:?}");
    ensure!(found.fill.filled == 3 && found.fill.declared == 3);
    ensure!(
        found.dropped.len() == 1
            && found.dropped[0].stage == "kind"
            && found.dropped[0].value == "many"
            && found.dropped[0].reason == "is not a number",
        "{:?}",
        found.dropped
    );
    Ok(())
}

/// Proves a transform's refusal is dropped and counted at its path, and a
/// prop nothing is found for is no drop.
#[test]
fn a_transform_refusal_is_dropped_and_counted_at_its_path() -> Result<()> {
    let found = extract(
        json!([
            {"name": "when", "kind": "list(date)", "selectors": [{
                "kind": "css", "value": "time",
                "transforms": [{"name": "date", "params": {"format": "%Y-%m-%d"}}]
            }]},
            {"name": "absent", "selectors": [{"kind": "css", "value": "nav"}]},
        ]),
        "<time>2026-10-28</time><time>soon</time><time>2026-10-29</time>",
    )?;
    ensure!(
        found.value["when"] == json!(["2026-10-28T00:00:00Z", "2026-10-29T00:00:00Z"]),
        "{found:?}"
    );
    ensure!(!found.value.contains_key("absent"));
    ensure!(found.fill.filled == 1 && found.fill.declared == 2);
    ensure!(
        found.dropped.len() == 1
            && found.dropped[0].stage == "selectors[0].transforms[0]"
            && found.dropped[0].value == "soon",
        "{:?}",
        found.dropped
    );
    Ok(())
}

/// Proves an object prop's field stages read within each object its base
/// stage finds: `JSONPath` fields within a JSON-LD node, `css` fields
/// within an element.
#[test]
fn an_object_props_fields_read_within_each_object() -> Result<()> {
    let found = extract(
        json!([
            {"name": "author", "kind": "list(object)", "selectors": [
                {"kind": "jsonld", "value": "$[*].author[*]"},
                {"kind": "jsonld", "field": "name", "value": "$.name"},
                {"kind": "jsonld", "field": "url", "value": "$.url"}
            ]},
            {"name": "rows", "kind": "list(object)", "selectors": [
                {"kind": "css", "value": "tr"},
                {"kind": "css", "field": "item", "value": "td.item"},
                {"kind": "css", "field": "price", "value": "td.price",
                 "transforms": [{"name": "number"}]}
            ]},
        ]),
        r#"<script type="application/ld+json">
             {"@type": "Article", "author": [{"name": "Ann", "url": "/ann"}, {"name": "Bo"}]}
           </script>
           <table><tr><td class="item">Tea</td><td class="price">3</td></tr>
                  <tr><td class="item">Cake</td><td class="price">5.5</td></tr></table>"#,
    )?;
    ensure!(
        found.value["author"] == json!([{"name": "Ann", "url": "/ann"}, {"name": "Bo"}]),
        "{found:?}"
    );
    ensure!(
        found.value["rows"] == json!([{"item": "Tea", "price": 3}, {"item": "Cake", "price": 5.5}]),
        "{found:?}"
    );
    Ok(())
}

/// Proves a `<template>`'s contents are no part of the page a stage
/// reads.
#[test]
fn template_contents_are_not_read() -> Result<()> {
    let found = extract(
        json!([
            {"name": "titles", "kind": "list(string)", "selectors": [{"kind": "css", "value": "h1"}]},
            {"name": "text", "selectors": [{"kind": "css", "value": "p"}]},
        ]),
        "<template><h1>Hidden</h1></template><h1>Kept</h1><p>Kept<template>Hidden</template></p>",
    )?;
    ensure!(found.value["titles"] == json!(["Kept"]), "{found:?}");
    ensure!(found.value["text"] == json!("Kept"), "{found:?}");
    Ok(())
}

/// Proves compiling a schema finds each problem at its path: a type that
/// does not parse, an unknown transform, a bad parameter, a transform's
/// output the type cannot hold, named groups into a number, a nested stage
/// that cannot read its parent's values, and a stage that does not
/// compile; and finds nothing in a schema that is right.
#[test]
fn compiling_a_schema_finds_each_problem_at_its_path() -> Result<()> {
    let error = |path: &str| (path.to_owned(), Level::Error);
    ensure!(
        problems(
            json!([{"name": "p", "kind": "text", "selectors": [{"kind": "css", "value": "h1"}]}])
        )? == [error("props[p].kind")]
    );
    ensure!(
        problems(json!([{"name": "p", "selectors": [
            {"kind": "css", "value": "h1", "transforms": [{"name": "nope"}]}
        ]}]))?
            == [error("props[p].selectors[0].transforms[0]")]
    );
    ensure!(
        problems(json!([{"name": "p", "selectors": [
            {"kind": "css", "value": "h1", "transforms": [{"name": "truncate", "params": {"chars": "x"}}]}
        ]}]))?
            == [error("props[p].selectors[0].transforms[0]")]
    );
    ensure!(
        problems(
            json!([{"name": "published", "kind": "number", "selectors": [
                {"kind": "css", "value": "time", "transforms": [{"name": "date"}]}
            ]}])
        )? == [error("props[published].selectors[0].transforms[0]")]
    );
    ensure!(
        problems(json!([{"name": "p", "kind": "number", "selectors": [
            {"kind": "regex", "value": r"(?P<a>\d+)"}
        ]}]))?
            == [error("props[p].selectors[0]")]
    );
    ensure!(
        problems(json!([{"name": "p", "selectors": [
            {"kind": "regex", "value": r"\d+", "then": [{"kind": "css", "value": "a"}]}
        ]}]))?
            == [error("props[p].selectors[0].then[0]")]
    );
    ensure!(
        problems(json!([{"name": "p", "selectors": [{"kind": "attr", "value": "time"}]}]))?
            == [error("props[p].selectors[0]")]
    );
    ensure!(
        problems(json!([{"name": "p", "selectors": [{"kind": "xpath", "value": "//h1"}]}]))?
            == [("props[p].selectors[0]".to_owned(), Level::Warning)]
    );
    ensure!(
        problems(json!([
            {"name": "published", "kind": "date", "selectors": [{
                "kind": "css", "value": "time",
                "then": [{"kind": "attr", "value": "datetime"}],
                "transforms": [{"name": "date", "params": {"format": "%Y-%m-%dT%H:%M:%S%z"}}]
            }]},
            {"name": "place", "kind": "list(dict)", "selectors": [{"kind": "regex", "value": "(?P<a>x)"}]},
            {"name": "author", "kind": "object", "selectors": [
                {"kind": "jsonld", "value": "$[*].author"},
                {"kind": "jsonld", "field": "name", "value": "$.name"}
            ]},
        ]))?
        .is_empty()
    );
    Ok(())
}

/// Proves a value nested stages refuse after the page's node allowance is
/// spent is counted once as `budget`, and that three `css div` stages
/// nested in each other over 511 nested `<div>`s, which made some twenty
/// million nodes, stop at the allowance: what they make never exceeds
/// `MAX_NODES`, whatever the page multiplies, so the time and memory a
/// page costs are bounded by it, not by the page.
#[test]
fn nested_stages_are_bounded_on_a_hostile_page() -> Result<()> {
    let body = format!("{}x{}", "<div>".repeat(511), "</div>".repeat(511));
    let response = response()?;
    let doc = Html::parse_document(&body);
    let div = || json!({"kind": "css", "value": "div"});
    let mut nested = div();
    nested["then"] = json!([{"kind": "css", "value": "div", "then": [div()]}]);
    let extractor = Extractor::new(&schema(json!([
        {"name": "divs", "kind": "list(string)", "selectors": [nested]}
    ]))?);
    let page = Page::html(&response, &doc);
    let found = One::of(extractor.apply(&page), 1);
    ensure!(
        page.budget().nodes_left() == 0,
        "the allowance is what stopped it"
    );
    let kept = found.value["divs"].as_array().map_or(0, Vec::len);
    ensure!(kept <= MAX_NODES, "{kept} values");
    let budget: Vec<_> = found
        .dropped
        .iter()
        .filter(|drop| drop.stage == "budget")
        .collect();
    ensure!(budget.len() == 1, "{budget:?}");
    Ok(())
}

/// Proves a nested stage's selector walks are charged to the page's walk
/// allowance: over 600 nested `<div>`s, each holding 30 `<i>`s, a `css div`
/// stage matches every `<div>` and a nested `css span` stage walks each
/// one's subtree for a `<span>` there is none of, some 5.6 million elements
/// walked in all, though the nested stage finds nothing, so no node it
/// makes counts them. The walks stop at `MAX_NODE_VISITS`, the page's
/// allowance, and its spending is counted once as `budget`.
#[test]
fn nested_selector_walks_are_charged_to_the_page() -> Result<()> {
    let depth = 600;
    let level = format!("<div>{}", "<i></i>".repeat(30));
    let body = format!("{}{}", level.repeat(depth), "</div>".repeat(depth));
    let response = response()?;
    let doc = Html::parse_document(&body);
    let extractor = Extractor::new(&schema(json!([
        {"name": "spans", "kind": "list(string)", "selectors": [
            {"kind": "css", "value": "div", "then": [{"kind": "css", "value": "span"}]}
        ]}
    ]))?);
    let page = Page::html(&response, &doc);
    let found = One::of(extractor.apply(&page), 1);
    ensure!(
        page.budget().visits_left() == 0,
        "the walks stop at the page's allowance: {} of {MAX_NODE_VISITS} left",
        page.budget().visits_left()
    );
    let budget = found
        .dropped
        .iter()
        .filter(|drop| drop.stage == "budget")
        .count();
    ensure!(budget == 1, "{:?}", found.dropped.len());
    Ok(())
}

/// Proves `then` stages nest at most `MAX_THEN_DEPTH` (four) deep: a fifth
/// is a problem at its path, a fourth is none.
#[test]
fn a_then_nested_five_deep_is_a_problem() -> Result<()> {
    let nest = |depth: usize| {
        let mut stage = json!({"kind": "regex", "value": "a"});
        for _ in 0..depth {
            stage = json!({"kind": "regex", "value": "a", "then": [stage]});
        }
        json!([{"name": "p", "selectors": [stage]}])
    };
    ensure!(problems(nest(MAX_THEN_DEPTH))?.is_empty());
    ensure!(
        problems(nest(MAX_THEN_DEPTH + 1))?
            == [(
                "props[p].selectors[0].then[0].then[0].then[0].then[0].then[0]".to_owned(),
                Level::Error
            )]
    );
    Ok(())
}

/// Proves `default` on a nested stage supplies its value for an element
/// the stage matched nothing in, which is then no drop.
#[test]
fn default_fires_on_a_nested_stage_that_matched_nothing() -> Result<()> {
    let found = extract(
        json!([{"name": "prices", "kind": "list(string)", "selectors": [{
            "kind": "css", "value": "li",
            "then": [{"kind": "regex", "value": r"(\d+) EUR",
                      "transforms": [{"name": "default", "params": {"value": "0"}}]}]
        }]}]),
        "<ul><li>Tea 3 EUR</li><li>Sold out</li><li>Cake 5 EUR</li></ul>",
    )?;
    ensure!(found.value["prices"] == json!(["3", "0", "5"]), "{found:?}");
    ensure!(found.dropped.is_empty(), "{:?}", found.dropped);
    Ok(())
}

/// Proves `default` on a stage reading JSON-LD gives its value on a page
/// with no JSON-LD at all, as on one whose JSON-LD holds nothing the stage
/// finds: what the stage found decides it, not the page's other markup.
#[test]
fn default_fires_on_a_page_with_nothing_the_stage_reads() -> Result<()> {
    let props = json!([{"name": "type", "kind": "string", "selectors": [{
        "kind": "jsonld", "value": "$[*]['@type']",
        "transforms": [{"name": "default", "params": {"value": "article"}}]
    }]}]);
    for body in [
        r#"<script type="application/ld+json">{"name": "x"}</script><p>x</p>"#,
        "<p>x</p>",
    ] {
        let found = extract(props.clone(), body)?;
        ensure!(
            found.value.get("type") == Some(&json!("article")),
            "{body}: {found:?}"
        );
    }
    Ok(())
}

/// Proves a number is the first in the text, a `-` its sign only at the
/// start or next to a currency symbol, and white space ends it; and that a
/// decimal mark just before the first digit starts the number, its sign
/// read before the mark.
///
/// The number started at its first digit, so the mark before it was
/// dropped: `.5` was 5, `$.99` was 99 and `-.5` was 5.
#[test]
fn a_number_is_the_first_in_the_text_and_a_hyphen_is_no_sign() -> Result<()> {
    for (text, number) in [
        ("Item-42", json!(42)),
        ("COVID-19", json!(19)),
        ("2 3", json!(2)),
        ("-3", json!(-3)),
        ("$-3", json!(-3)),
        ("-$3.5", json!(-3.5)),
        ("$1,234.50", json!(1234.5)),
        ("1,234 points", json!(1234)),
        ("version 2.", json!(2)),
        (".5", json!(0.5)),
        ("$.99", json!(0.99)),
        ("-.5", json!(-0.5)),
        ("$-.5", json!(-0.5)),
        ("-$.5", json!(-0.5)),
        ("Item-.5", json!(0.5)),
        ("(.5)", json!(0.5)),
        ("No.5", json!(5)),
        ("Vol.3", json!(3)),
        ("p.12", json!(12)),
        ("v.2.1", json!(2.1)),
        ("1.2.3", json!(1.2)),
    ] {
        let (values, refused) = apply(&TransformSpec::new("number"), vec![json!(text)])?;
        ensure!(
            refused == 0 && values == [number.clone()],
            "{text}: {values:?}, wanted {number}"
        );
    }
    Ok(())
}

/// Proves a thousands separator stands only between groups of three
/// digits after a first group of one to three, in either convention, and
/// a number grouped otherwise is refused, dropped and counted: by the
/// `number` transform, and by a `number` prop's type.
///
/// A separator between any two digits was left out: `4,5` was 45, `3,99 €`
/// was 399 and `1,2,3` was 123.
#[test]
fn a_thousands_separator_stands_between_groups_of_three() -> Result<()> {
    let english = TransformSpec::new("number");
    let european = TransformSpec::new("number")
        .with("decimal", ",")
        .with("thousands", ".");
    for (spec, text, number) in [
        (&english, "1,234", json!(1234)),
        (&english, "12,345.5", json!(12345.5)),
        (&english, "$1,234,567", json!(1_234_567)),
        (&english, "999,000 views", json!(999_000)),
        (&english, "3,99", Value::Null),
        (&english, "4,5", Value::Null),
        (&english, "3,99 €", Value::Null),
        (&english, "1,2,3", Value::Null),
        (&english, "1234,567", Value::Null),
        (&english, "1,2345", Value::Null),
        (&english, "1,234,56.5", Value::Null),
        (&european, "1.234,5", json!(1234.5)),
        (&european, "1.234.567 €", json!(1_234_567)),
        (&european, "3,99 €", json!(3.99)),
        (&european, "4.5 von 5", Value::Null),
        (&european, "1.2.3", Value::Null),
        (&european, "12.34,5", Value::Null),
    ] {
        let (values, refused) = apply(spec, vec![json!(text)])?;
        let wanted = if number.is_null() {
            (Vec::new(), 1)
        } else {
            (vec![number.clone()], 0)
        };
        ensure!((values.clone(), refused) == wanted, "{text}: {values:?}");
    }
    let found = extract(
        json!([{"name": "price", "kind": "number",
                "selectors": [{"kind": "css", "value": ".p"}]}]),
        r#"<span class="p">3,99 €</span><span class="p">1,299</span>"#,
    )?;
    ensure!(found.value["price"] == json!(1299), "{found:?}");
    ensure!(
        found.dropped.len() == 1
            && found.dropped[0].stage == "kind"
            && found.dropped[0].value == "3,99 €",
        "{:?}",
        found.dropped
    );
    Ok(())
}

/// Proves an object prop's field stage is compiled against what its own
/// stage yields: a `css` field over JSON-LD nodes is a problem, one over
/// elements, and an `attr` reading an element's attribute by name, none.
#[test]
fn a_field_stage_is_compiled_against_its_base() -> Result<()> {
    ensure!(
        problems(json!([{"name": "author", "kind": "object", "selectors": [
            {"kind": "jsonld", "value": "$[*].author"},
            {"kind": "css", "field": "name", "value": ".name"}
        ]}]))?
            == [("props[author].selectors[1]".to_owned(), Level::Error)]
    );
    ensure!(
        problems(
            json!([{"name": "rows", "kind": "list(object)", "selectors": [
                {"kind": "css", "value": "tr"},
                {"kind": "css", "field": "item", "value": "td"},
                {"kind": "attr", "field": "id", "value": "id"}
            ]}])
        )?
        .is_empty()
    );
    Ok(())
}

/// Proves a list value (a regex's unnamed groups) feeds a nested stage
/// element by element, an element it refuses dropped and counted, and that
/// an empty element is no value rather than a refusal.
#[test]
fn a_list_value_feeds_a_nested_stage_element_by_element() -> Result<()> {
    let found = extract(
        json!([{"name": "codes", "kind": "list(string)", "selectors": [{
            "kind": "regex", "value": r"([a-z]+) ([a-z0-9]+)",
            "then": [{"kind": "regex", "value": r"^(\d+)$"}]
        }]}]),
        "<p>ab 12, cd xy</p>",
    )?;
    ensure!(found.value["codes"] == json!(["12"]), "{found:?}");
    let refused: Vec<&str> = found
        .dropped
        .iter()
        .map(|drop| drop.value.as_str())
        .collect();
    ensure!(refused == ["ab", "cd", "xy"], "{:?}", found.dropped);
    ensure!(
        found
            .dropped
            .iter()
            .all(|drop| drop.stage == "selectors[0].then[0]")
    );

    let found = extract(
        json!([
            {"name": "flat", "kind": "list(string)",
             "selectors": [{"kind": "regex", "value": r"(\w*)-(\w+)"}]},
            {"name": "pairs", "kind": "list(list(string))",
             "selectors": [{"kind": "regex", "value": r"(\w*)-(\w+)"}]},
        ]),
        "<p>-x</p>",
    )?;
    ensure!(found.value["flat"] == json!(["x"]), "{found:?}");
    ensure!(found.value["pairs"] == json!([["x"]]), "{found:?}");
    ensure!(found.dropped.is_empty(), "{:?}", found.dropped);
    Ok(())
}

/// Proves `replace` holds what it makes to `MAX_VALUE_BYTES`: a pattern
/// matching the empty text with a long `with` is refused, not grown.
#[test]
fn replace_is_held_to_what_one_value_may_hold() -> Result<()> {
    let grow = TransformSpec::new("replace")
        .with("pattern", "")
        .with("with", "x".repeat(16));
    let (values, refused) = apply(&grow, vec![json!("a".repeat(100_000))])?;
    ensure!(values.is_empty() && refused == 1, "{} kept", values.len());
    let (values, refused) = apply(&grow, vec![json!("ab")])?;
    ensure!(refused == 0 && values[0].as_str().map(str::len) == Some(50));
    // Replaced whole before it was measured, this would be 16 GiB: it is
    // refused as soon as what is made passes the bound.
    let vast = TransformSpec::new("replace")
        .with("pattern", "")
        .with("with", "x".repeat(64 * 1024));
    let (values, refused) = apply(&vast, vec![json!("a".repeat(256 * 1024))])?;
    ensure!(values.is_empty() && refused == 1, "{} kept", values.len());
    Ok(())
}

/// A page of `<meta>` elements: two images in order, a template's copy of
/// one (which no stage reads), an itemprop and an `http-equiv`.
const META_PAGE: &str = r#"<html><head>
    <meta property="og:image" content="/first.jpg">
    <meta name="author" content="A. Writer">
    <meta property="og:image" content="/second.jpg">
    <meta itemprop="datePublished" content="2026-10-31">
    <meta http-equiv="content-language" content="en">
    <meta http-equiv="Content-Type" content="text/html">
    <template><meta property="og:image" content="/hidden.jpg"></template>
    </head><body><p>Body</p></body></html>"#;

/// Proves a `meta[…]@…` stage, read from the page's meta index, finds what
/// the same selector walked as CSS finds, in document order and without a
/// template's element, for each attribute the index keys, quoted or not;
/// and that a selector the index does not answer (a flag) still works.
#[test]
fn a_meta_stage_finds_what_its_css_walk_finds() -> Result<()> {
    for (indexed, walked) in [
        (
            "meta[property='og:image']@content",
            "head meta[property='og:image']@content",
        ),
        (
            "meta[name=\"author\"]@content",
            "head meta[name=\"author\"]@content",
        ),
        (
            "meta[itemprop=datePublished]@content",
            "head meta[itemprop=datePublished]@content",
        ),
        (
            "meta[http-equiv='content-language']@content",
            "head meta[http-equiv='content-language']@content",
        ),
        // HTML reads an `http-equiv` value in any case, and so does CSS.
        (
            "meta[http-equiv='content-type']@content",
            "head meta[http-equiv='content-type']@content",
        ),
        (
            "meta[http-equiv='Content-Language']@content",
            "head meta[http-equiv='Content-Language']@content",
        ),
        (
            "meta[name='AUTHOR' i]@content",
            "head meta[name='AUTHOR' i]@content",
        ),
        (
            "meta[property='og:missing']@content",
            "head meta[property='og:missing']@content",
        ),
    ] {
        let found = |value: &str| -> Result<Value> {
            let props = json!([{"name": "v", "kind": "list(string)", "selectors": [
                {"kind": "attr", "value": value}
            ]}]);
            Ok(extract(props, META_PAGE)?
                .value
                .get("v")
                .cloned()
                .unwrap_or(Value::Null))
        };
        let (index, walk) = (found(indexed)?, found(walked)?);
        ensure!(index == walk, "{indexed}: {index} but CSS finds {walk}");
    }
    let images = extract(
        json!([{"name": "v", "kind": "list(string)", "selectors": [
            {"kind": "attr", "value": "meta[property='og:image']@content"}
        ]}]),
        META_PAGE,
    )?;
    ensure!(
        images.value.get("v") == Some(&json!(["/first.jpg", "/second.jpg"])),
        "in order, no template's: {:?}",
        images.value
    );
    Ok(())
}

/// Proves an extractor reading only structured sources finds nothing on a page
/// without them, as before it was skipped there, and still finds them on a
/// page with them; an extractor with one document stage always runs.
#[test]
fn a_kind_with_nothing_to_read_on_a_page_finds_nothing() -> Result<()> {
    let structured = json!([
        {"name": "title", "selectors": [
            {"kind": "attr", "value": "meta[property='og:title']@content"},
            {"kind": "jsonld", "value": "$..headline"}
        ]}
    ]);
    let none = extract(
        structured.clone(),
        "<html><head></head><body><h1>T</h1></body></html>",
    )?;
    ensure!(
        none.value.is_empty() && none.fill.filled == 0,
        "{:?}",
        none.value
    );
    ensure!(none.fill.declared == 1);
    let some = extract(
        structured,
        r#"<html><head><meta property="og:title" content="T"></head></html>"#,
    )?;
    ensure!(
        some.value.get("title") == Some(&json!("T")),
        "{:?}",
        some.value
    );
    let document = json!([
        {"name": "title", "selectors": [
            {"kind": "attr", "value": "meta[property='og:title']@content"},
            {"kind": "css", "value": "h1"}
        ]}
    ]);
    let read = extract(document, "<html><body><h1>T</h1></body></html>")?;
    ensure!(
        read.value.get("title") == Some(&json!("T")),
        "{:?}",
        read.value
    );
    Ok(())
}

/// Proves a page's main text is its article's paragraphs: not its
/// navigation, heading or footer, nor what a `<template>` in the article
/// holds; and a JSON page has none.
#[test]
fn a_pages_main_text_is_its_articles_paragraphs() -> Result<()> {
    let story = "The river rose overnight, flooding the lower town and closing both \
                 bridges while volunteers handed out blankets at the school.";
    let body = format!(
        "<html><head><title>Flood</title></head><body>\
         <nav><a href='/'>Home</a> <a href='/world'>World</a></nav>\
         <div class='story'><h1>Flood</h1><p>{story}</p><p>{story} Again.</p>\
         <template><p>Hidden in a template, never shown.</p></template><p>{story} Last.</p></div>\
         <footer><p>Copyright Example News</p></footer></body></html>"
    );
    // Readability reads the body as fetched, as a crawl's page is.
    let response = Response::new(
        Request::get("https://news.example/a/1")?,
        Url::parse("https://news.example/a/1")?,
        http::StatusCode::OK,
        http::HeaderMap::new(),
        Bytes::from(body.clone()),
    );
    let doc = Html::parse_document(&body);
    let page = Page::html(&response, &doc);
    let text = page.main_text().unwrap_or_default();
    ensure!(text.first().map(String::as_str) == Some(story), "{text:?}");
    ensure!(
        !text.iter().any(|paragraph| paragraph.contains("Hidden")
            || paragraph.contains("Copyright")
            || paragraph == "Flood"),
        "{text:?}"
    );
    let json = json!({"headline": "Flood"});
    ensure!(Page::json(&response, &json).main_text().is_none());
    Ok(())
}

/// A listing page: three cards, one with nothing a prop reads, and the
/// site's name in a meta tag.
const LISTING: &str = r#"<html><head><meta property="og:site_name" content="Example News"></head>
<body><h1>Latest</h1>
<article class="card"><h2>First</h2><a href="/a/1">more</a><time datetime="2026-11-01">1 Nov</time></article>
<article class="card"><h2>Second</h2><a href="/a/2">more</a></article>
<article class="card"><p>An advert</p></article>
<article class="card"><h2>Third</h2><a href="/a/3">more</a><time datetime="2026-11-03">3 Nov</time></article>
</body></html>"#;

/// The props a card is read with, and the site's name from the page.
fn card_props() -> Value {
    json!([
        {"name": "title", "selectors": [{"kind": "css", "value": "h2"}]},
        {"name": "url", "selectors": [{"kind": "attr", "value": "a@href",
            "transforms": [{"name": "absolute_url"}]}]},
        {"name": "published", "kind": "date", "selectors": [{"kind": "attr", "value": "time@datetime"}]},
        {"name": "site", "page": true, "selectors": [
            {"kind": "attr", "value": "meta[property='og:site_name']@content"}]}
    ])
}

/// Proves a root taking every match makes one record per card, in
/// document order, each read within its card alone; a page prop is read
/// once and given to each; and a card with nothing of its own is no
/// record.
#[test]
fn a_root_taking_every_match_makes_a_record_per_card() -> Result<()> {
    let found = records(
        json!({"name": "article", "root": {"many": true, "selectors": [
            {"kind": "css", "value": "article.card"}]}, "props": card_props()}),
        LISTING,
    )?;
    let values: Vec<Value> = found
        .records
        .iter()
        .map(|record| Value::Object(record.value.clone()))
        .collect();
    ensure!(
        values
            == [
                json!({"title": "First", "url": "https://news.example/a/1",
                       "published": "2026-11-01T00:00:00Z", "site": "Example News"}),
                json!({"title": "Second", "url": "https://news.example/a/2", "site": "Example News"}),
                json!({"title": "Third", "url": "https://news.example/a/3",
                       "published": "2026-11-03T00:00:00Z", "site": "Example News"}),
            ],
        "{values:#?}"
    );
    ensure!(
        found.records[1].fill
            == Fill {
                filled: 3,
                declared: 4
            }
    );
    ensure!(found.dropped.is_empty(), "{:?}", found.dropped);
    Ok(())
}

/// Proves a root taking the first match makes one record scoped to it: a
/// heading outside the root is not read, and a page with no match makes
/// none.
#[test]
fn a_root_taking_the_first_match_scopes_one_record() -> Result<()> {
    let schema = json!({"name": "article", "root": {"selectors": [
        {"kind": "css", "value": "main article"}]}, "props": [
        {"name": "title", "selectors": [{"kind": "css", "value": "h1"}]},
        {"name": "body", "kind": "list(string)", "selectors": [{"kind": "css", "value": "p"}]}
    ]});
    let page = "<html><body><header><h1>Example News</h1><p>Menu</p></header>\
                <main><article><h1>Flood</h1><p>The river rose.</p><p>Bridges closed.</p></article>\
                <article><h1>Other</h1></article></main></body></html>";
    let found = records(schema.clone(), page)?;
    ensure!(found.records.len() == 1, "{found:?}");
    ensure!(
        Value::Object(found.records[0].value.clone())
            == json!({"title": "Flood", "body": ["The river rose.", "Bridges closed."]}),
        "{found:?}"
    );
    ensure!(
        records(schema, "<html><body><h1>Nothing</h1></body></html>")?
            .records
            .is_empty()
    );
    Ok(())
}

/// A thread: two top-level comments, the first answered twice, one answer
/// answered again.
const THREAD: &str = r#"<html><body><article><h1>Flood</h1>
<ol class="comments">
  <li class="comment"><span class="author">Ann</span><p class="text">Terrible.</p>
    <ol class="replies">
      <li class="comment"><span class="author">Bo</span><p class="text">Agreed.</p>
        <ol class="replies"><li class="comment"><span class="author">Cy</span><p class="text">Same.</p></li></ol>
      </li>
      <li class="comment"><span class="author">Di</span><p class="text">Not here.</p></li>
    </ol>
  </li>
  <li class="comment"><span class="author">Ed</span><p class="text">Stay safe.</p></li>
</ol></article></body></html>"#;

/// The `comments` prop of a thread: each `li.comment` a record, its
/// replies under `replies`.
fn comments_prop() -> Value {
    json!({"name": "comments", "kind": "list(object)", "records": {
        "root": [{"kind": "css", "value": "li.comment"}],
        "props": [
            {"name": "author", "selectors": [{"kind": "css", "value": ".author"}]},
            {"name": "text", "selectors": [{"kind": "css", "value": ".text"}]}
        ],
        "recurse": "replies"
    }})
}

/// Proves a recursing record reads a comment thread as a tree: a comment
/// within another is that one's reply, not a top-level comment, to any
/// depth, each in document order.
#[test]
fn a_recursing_record_reads_a_comment_thread_as_a_tree() -> Result<()> {
    let found = extract(
        json!([{"name": "title", "selectors": [{"kind": "css", "value": "h1"}]}, comments_prop()]),
        THREAD,
    )?;
    ensure!(
        found.value["comments"]
            == json!([
                {"author": "Ann", "text": "Terrible.", "replies": [
                    {"author": "Bo", "text": "Agreed.", "replies": [
                        {"author": "Cy", "text": "Same."}
                    ]},
                    {"author": "Di", "text": "Not here."}
                ]},
                {"author": "Ed", "text": "Stay safe."}
            ]),
        "{:#?}",
        found.value["comments"]
    );
    ensure!(found.value["title"] == json!("Flood"));
    ensure!(found.dropped.is_empty(), "{:?}", found.dropped);
    Ok(())
}

/// Proves child records within a listing's records nest: each card's own
/// comments, read within the card.
#[test]
fn child_records_are_read_within_their_record() -> Result<()> {
    let page = format!(
        "<html><body><div class='post'><h2>One</h2>{THREAD}</div>\
         <div class='post'><h2>Two</h2></div></body></html>"
    );
    let found = records(
        json!({"name": "post", "root": {"many": true, "selectors": [
            {"kind": "css", "value": "div.post"}]}, "props": [
            {"name": "title", "selectors": [{"kind": "css", "value": "h2"}]},
            comments_prop()]}),
        &page,
    )?;
    ensure!(found.records.len() == 2, "{found:?}");
    let first = &found.records[0].value;
    ensure!(
        first["comments"].as_array().map(Vec::len) == Some(2),
        "{first:?}"
    );
    ensure!(!found.records[1].value.contains_key("comments"));
    Ok(())
}

/// Proves records read from JSON-LD recurse too: an article's comments
/// and their answers, each a `JSONPath` within the node above it.
#[test]
fn records_recurse_through_json_ld() -> Result<()> {
    let page = r#"<html><head><script type="application/ld+json">
      {"@type": "NewsArticle", "headline": "Flood", "comment": [
        {"@type": "Comment", "author": {"name": "Ann"}, "text": "Terrible.",
         "comment": [{"@type": "Comment", "author": {"name": "Bo"}, "text": "Agreed."}]},
        {"@type": "Comment", "author": {"name": "Ed"}, "text": "Stay safe."}]}
    </script></head><body></body></html>"#;
    let found = records(
        json!({"name": "article", "root": {"selectors": [
            {"kind": "jsonld", "value": "$[?(@['@type']=='NewsArticle')]"}]}, "props": [
            {"name": "title", "selectors": [{"kind": "jsonld", "value": "$.headline"}]},
            {"name": "comments", "kind": "list(object)", "records": {
                "root": [{"kind": "jsonld", "value": "$.comment"}],
                "props": [
                    {"name": "author", "selectors": [{"kind": "jsonld", "value": "$.author.name"}]},
                    {"name": "text", "selectors": [{"kind": "jsonld", "value": "$.text"}]}
                ],
                "recurse": "replies"}}]}),
        page,
    )?;
    ensure!(found.records.len() == 1, "{found:?}");
    ensure!(
        Value::Object(found.records[0].value.clone())
            == json!({"title": "Flood", "comments": [
                {"author": "Ann", "text": "Terrible.", "replies": [{"author": "Bo", "text": "Agreed."}]},
                {"author": "Ed", "text": "Stay safe."}]}),
        "{found:?}"
    );
    Ok(())
}

/// Proves a thread nested past `MAX_RECORD_DEPTH` is read to that depth,
/// what lies below dropped and counted once per record at the limit.
#[test]
fn recursion_stops_at_the_record_depth() -> Result<()> {
    let deep = 20;
    let mut page = String::from("<html><body><ol>");
    for at in 0..deep {
        write!(page, "<li class='comment'><p class='text'>c{at}</p><ol>")?;
    }
    page.push_str(&"</ol></li>".repeat(deep));
    page.push_str("</ol></body></html>");
    let found = extract(json!([comments_prop()]), &page)?;
    let mut depth = 0;
    let mut level = found.value.get("comments");
    while let Some(Value::Array(comments)) = level {
        depth += 1;
        level = comments.first().and_then(|comment| comment.get("replies"));
    }
    ensure!(depth == MAX_RECORD_DEPTH, "{depth} levels read");
    ensure!(
        found
            .dropped
            .iter()
            .any(|drop| drop.prop == "comments" && drop.stage == "records.recurse"),
        "{:?}",
        found.dropped
    );
    Ok(())
}

/// Proves what compiling a schema with a root and records finds wrong, at
/// paths rooted at the schema.
#[test]
fn compiling_finds_what_is_wrong_with_roots_and_records() -> Result<()> {
    let check = |schema: Value| -> Result<Vec<String>> {
        let schema: Schema = serde_json::from_value(schema)?;
        Ok(Extractor::check(&schema)
            .into_iter()
            .filter(|problem| problem.level == Level::Error)
            .map(|problem| problem.path)
            .collect())
    };
    let root = |selectors: Value, props: Value| json!({"name": "k", "root": {"selectors": selectors}, "props": props});
    ensure!(
        check(root(json!([{"kind": "css", "value": "[["}]), json!([])))? == ["root.selectors[0]"]
    );
    // A JSON-LD root's records hold JSON: a `css` prop cannot read one.
    ensure!(
        check(root(
            json!([{"kind": "jsonld", "value": "$[0]"}]),
            json!([{"name": "t", "selectors": [{"kind": "css", "value": "h1"}]}])
        ))? == ["props[t].selectors[0]"]
    );
    // A page prop reads the page, whatever the root holds.
    ensure!(
        check(root(
            json!([{"kind": "jsonld", "value": "$[0]"}]),
            json!([{"name": "t", "page": true, "selectors": [{"kind": "css", "value": "h1"}]}])
        ))?
        .is_empty()
    );
    let records = |prop: Value| json!({"name": "k", "props": [prop]});
    ensure!(
        check(records(json!({"name": "c", "kind": "string", "records": {
            "root": [{"kind": "css", "value": "li"}], "props": []}})))?
            == ["props[c].records"]
    );
    ensure!(
        check(records(json!({"name": "c", "kind": "list(object)",
            "selectors": [{"kind": "css", "value": "li"}],
            "records": {"root": [{"kind": "css", "value": "li"}], "props": []}})))?
        .contains(&"props[c].selectors".to_owned())
    );
    ensure!(
        check(records(
            json!({"name": "c", "kind": "list(object)", "records": {
            "root": [], "props": [{"name": "a", "selectors": [{"kind": "regex", "value": "("}]}],
            "recurse": "a"}})
        ))? == [
            "props[c].records.root",
            "props[c].records.props[a].selectors[0]",
            "props[c].records.recurse"
        ]
    );
    let mut deep = json!({"name": "c", "kind": "list(object)", "records": {
        "root": [{"kind": "css", "value": "li"}], "props": []}});
    for _ in 0..MAX_RECORD_DEPTH {
        deep = json!({"name": "c", "kind": "list(object)", "records": {
            "root": [{"kind": "css", "value": "li"}], "props": [deep]}});
    }
    let found = check(records(deep))?;
    ensure!(
        found.len() == 1
            && found[0].ends_with(".records")
            && found[0].matches("records").count() == MAX_RECORD_DEPTH + 1,
        "{found:?}"
    );
    Ok(())
}

/// Proves a value refused within a child record is dropped at its path
/// from the prop holding it.
#[test]
fn a_child_records_drop_names_its_path() -> Result<()> {
    let found = extract(
        json!([{"name": "comments", "kind": "list(object)", "records": {
            "root": [{"kind": "css", "value": "li.comment"}],
            "props": [{"name": "score", "kind": "number", "selectors": [
                {"kind": "css", "value": ".author"}]}]}}]),
        THREAD,
    )?;
    ensure!(
        found
            .dropped
            .iter()
            .any(|drop| drop.prop == "comments" && drop.stage == "records.props[score].kind"),
        "{:?}",
        found.dropped
    );
    Ok(())
}

/// Proves an extractor names every way a prop reads a date, its nested
/// stages' too, each once, the `date` type's own for a stage without a
/// `date` transform, and none for a prop it does not hold: what drift
/// reads a page's structured data with.
#[test]
fn a_prop_names_the_date_readings_its_stages_hold() -> Result<()> {
    let moscow = json!({"name": "date", "params": {"format": "%d.%m.%Y %H:%M",
        "timezone": "+03:00"}});
    let schema = schema(json!([
        {"name": "published", "kind": "date", "selectors": [
            {"kind": "css", "value": "time", "transforms": [moscow.clone()]},
            {"kind": "css", "value": "b"},
            {"kind": "css", "value": "p", "then": [
                {"kind": "regex", "value": "\\d+", "transforms": [{"name": "date"}]}
            ]},
            {"kind": "css", "value": "span", "transforms": [moscow.clone()]}
        ]},
        {"name": "modified", "kind": "date", "selectors": [
            {"kind": "css", "value": "time", "transforms": [moscow]}
        ]},
        {"name": "title", "selectors": [{"kind": "css", "value": "h1"}]}
    ]))?;
    let extractor = Extractor::new(&schema);
    let zones = |prop: &str| extractor.date_readings(prop);
    let moscow = Reading {
        format: Some("%d.%m.%Y %H:%M".to_owned()),
        zone: jiff::tz::Offset::constant(3),
    };
    let typed = Reading::default();
    ensure!(
        zones("published") == [moscow.clone(), typed.clone()],
        "{:?}",
        zones("published")
    );
    ensure!(zones("modified") == [moscow], "{:?}", zones("modified"));
    ensure!(zones("title") == [typed], "{:?}", zones("title"));
    ensure!(zones("gone").is_empty());
    Ok(())
}
