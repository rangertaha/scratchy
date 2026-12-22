//! No type derives `Debug` over a secret held as plain text, and no secret's
//! text is taken out of its type but where it is allowed to go.
//!
//! # Why this file exists
//!
//! `gns tui`'s connect screen (now gnstui, its own repository) held the
//! API token as `Option<String>` in types deriving `Debug`, so `{:?}` of
//! its model printed the token.
//!
//! # The rule
//!
//! Every `struct` and `enum` in a scanned member's `src` that derives
//! `Debug` (read by `source::derives_debug`, the walker `shown_urls.rs`
//! uses) must not have a named field that is named like a secret and
//! whose type is text. A name is named like a secret when it is one of
//! [`SECRET_WORDS`] (`token`, `secret`, `password`) alone or after `_`, as
//! `default_token` is; its type is text when it names `String` or `str`,
//! as `String`, `Option<String>` and `&str` do. Such a field holds its
//! secret in a type with its own `Debug` (a `service::secret::SecretValue`
//! or a `service::auth::Secret`, whose `Debug` prints a placeholder), the
//! type writes its `Debug` by hand, or it is listed in [`NOT_SECRETS`] with
//! why its text is not a credential.
//!
//! The second rule: every call of `.expose()`, the one way to read the text
//! of a `service::auth::Secret`, a `service::secret::SecretValue` or a
//! `scratchy::export::creds::Secret`, in a
//! scanned member's `src` is in a function [`EXPOSED`] lists, with where its
//! text goes. `gns service run` printed the first admin's token in a banner
//! on standard error, which a unit written by hand sent to the journal; the
//! banner now prints only on a terminal, and a new place a secret is read
//! fails here until it says where the text goes.
//!
//! # What it does not see
//!
//! A secret under a name of another word (`text`, `key`), in a tuple
//! field, or in a type of another crate; a `derive` behind `cfg_attr`.
//! Test code is not read.

use crate::source;

use anyhow::ensure;
use source::{
    NotScanned, Tok, Token, derives_debug, enclosing_function, is_at, render, tokens,
    workspace_sources,
};

/// The words a name holding a secret is made of.
const SECRET_WORDS: [&str; 3] = ["token", "secret", "password"];

/// The types that hold text.
const TEXT_TYPES: [&str; 2] = ["String", "str"];

/// A field named like a secret that holds none.
struct NotASecret {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The type.
    item: &'static str,
    /// Why its text is no credential.
    why: &'static str,
}

/// Every such field. An entry that matches nothing any more fails the test,
/// so this list cannot outlive the code it excuses.
const NOT_SECRETS: &[NotASecret] = &[
];

/// The directories this scan does not read, each with why; every other
/// member's is read (see `source::member_roots`).
const NOT_SCANNED: &[NotScanned] = &[];

/// A function that takes a secret's text out of its type.
struct Exposed {
    /// The file, relative to the repository root, with `/` separators.
    file: &'static str,
    /// The function.
    function: &'static str,
    /// Where the text goes, and why there.
    why: &'static str,
}

/// Every function that calls `.expose()`. An entry that matches nothing any
/// more fails the test, so this list cannot outlive the code it excuses.
const EXPOSED: &[Exposed] = &[
    Exposed {
        file: "scratchy/src/export/nats.rs",
        function: "authenticate",
        why: "NATS credentials handed to the client library that signs in with them",
    },
];

/// Whether `name` names a secret: one of [`SECRET_WORDS`] alone or after
/// `_`.
fn secret_named(name: &str) -> bool {
    SECRET_WORDS
        .iter()
        .any(|word| name == *word || name.ends_with(&format!("_{word}")))
}

/// Each named field of `body`, the tokens of a type's fields, that is named
/// like a secret and whose type names text, as `render` prints it.
fn secret_texts(body: &[Token]) -> Vec<String> {
    let mut open: Vec<char> = Vec::new();
    let mut found = Vec::new();
    for (at, token) in body.iter().enumerate() {
        match token.tok {
            Tok::Punct(bracket @ ('(' | '[' | '{')) => {
                open.push(bracket);
                continue;
            }
            Tok::Punct(')' | ']' | '}') => {
                open.pop();
                continue;
            }
            _ => {}
        }
        let Some(name) = token.word() else {
            continue;
        };
        // A field's name, directly inside braces, after the brace, a comma,
        // a visibility or an attribute, and before a single `:`.
        let field = open.last() == Some(&'{')
            && is_at(body, at + 1, ":")
            && !is_at(body, at + 2, ":")
            && at.checked_sub(1).is_some_and(|before| {
                ["{", ",", ")", "]", "pub"]
                    .iter()
                    .any(|text| body[before].is(text))
            });
        if !(field && secret_named(name)) {
            continue;
        }
        let mut depth = 0_usize;
        let mut end = body.len();
        let mut text = false;
        for (index, token) in body.iter().enumerate().skip(at + 2) {
            match token.tok {
                Tok::Punct(',' | '}') if depth == 0 => {
                    end = index;
                    break;
                }
                Tok::Punct('<' | '(' | '[') => depth += 1,
                Tok::Punct('>' | ')' | ']') => depth = depth.saturating_sub(1),
                _ => {}
            }
            text |= TEXT_TYPES.iter().any(|name| token.is(name));
        }
        if text {
            found.push(render(&body[at..end]));
        }
    }
    found
}

/// Proves no `struct` or `enum` in a scanned member's `src` derives `Debug`
/// over a field named like a secret holding plain text, apart from those
/// [`NOT_SECRETS`] lists.
#[test]
fn no_type_derives_debug_over_a_secret() -> anyhow::Result<()> {
    let mut problems = Vec::new();
    let mut used = vec![false; NOT_SECRETS.len()];
    let mut derived = 0;
    for source in workspace_sources(NOT_SCANNED)? {
        for item in derives_debug(&source.tokens) {
            derived += 1;
            let held = secret_texts(item.body);
            if held.is_empty() {
                continue;
            }
            if let Some(entry) = NOT_SECRETS
                .iter()
                .position(|entry| entry.file == source.path && entry.item == item.name)
            {
                used[entry] = true;
                continue;
            }
            problems.push(format!(
                "{}:{}: `{}` derives `Debug` over a secret held as text (`{}`), so `{{:?}}` of \
                 it prints the secret. Hold it in a type whose `Debug` leaves it out, as a \
                 `SecretValue` printing a placeholder does, write the type's `Debug` by hand, or list it in \
                 NOT_SECRETS with why its text is no credential",
                source.path,
                item.line,
                item.name,
                held.join("`, `")
            ));
        }
    }
    for (entry, used) in NOT_SECRETS.iter().zip(used) {
        if !used {
            problems.push(format!(
                "NOT_SECRETS lists `{}` in {} ({}), which no longer derives `Debug` over a \
                 secret held as text; remove the entry",
                entry.item, entry.file, entry.why
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(
        derived >= 20,
        "the scan saw only {derived} types deriving `Debug`, fewer than the crates have, so it \
         is not reading them"
    );
    Ok(())
}

/// Every `.expose()` outside test code is in a function [`EXPOSED`] lists.
#[test]
fn every_exposed_secret_goes_where_it_is_allowed() -> anyhow::Result<()> {
    let sources = workspace_sources(NOT_SCANNED)?;
    let mut used = vec![false; EXPOSED.len()];
    let mut problems = Vec::new();
    let mut seen = 0;
    for source in &sources {
        for (at, site) in exposures(&source.tokens) {
            seen += 1;
            let function = enclosing_function(&source.tokens, at).unwrap_or("");
            if let Some(entry) = EXPOSED
                .iter()
                .position(|entry| entry.file == source.path && entry.function == function)
            {
                used[entry] = true;
                continue;
            }
            problems.push(format!(
                "{}:{}: `{function}` takes a secret's text out with `.expose()`; say where it \
                 goes by listing the function in EXPOSED, or keep the text in its type. A \
                 secret printed where a service manager keeps standard error is a leaked \
                 credential",
                source.path, site
            ));
        }
    }
    for (entry, used) in EXPOSED.iter().zip(used) {
        if !used {
            problems.push(format!(
                "EXPOSED lists `{}` in {} ({}), which no longer calls `.expose()`; remove \
                 the entry",
                entry.function, entry.file, entry.why
            ));
        }
    }
    ensure!(problems.is_empty(), "{}", problems.join("\n"));
    ensure!(
        seen >= EXPOSED.len(),
        "the scan saw only {seen} `.expose()` calls, so it is not reading the crates"
    );
    Ok(())
}

/// Each `.expose()` call in `tokens`: the index of its `expose` and its line.
fn exposures(tokens: &[Token]) -> Vec<(usize, usize)> {
    (1..tokens.len())
        .filter(|&at| {
            tokens[at].is("expose")
                && tokens[at - 1].is(".")
                && is_at(tokens, at + 1, "(")
                && is_at(tokens, at + 2, ")")
        })
        .map(|at| (at, tokens[at].line))
        .collect()
}

/// Proves the exposure scan finds a call in a function and nothing in a
/// method of that name's definition, another method, or test code.
#[test]
fn the_scan_finds_each_exposed_secret() -> anyhow::Result<()> {
    let fixture = r#"
pub fn expose(&self) -> &str { &self.0 }
fn banner(secret: &Secret) { eprintln!("{}", secret.expose()); }
fn other(secret: &Secret) { secret.exposed(); secret.expose_all(); }
#[cfg(test)]
mod tests { fn t(s: &Secret) { s.expose(); } }
"#;
    let tokens = tokens(fixture)?;
    let found: Vec<&str> = exposures(&tokens)
        .into_iter()
        .filter_map(|(at, _)| enclosing_function(&tokens, at))
        .collect();
    assert_eq!(found, ["banner"]);
    Ok(())
}

/// Proves the scan finds a secret held as text in every shape the old
/// connect state held one, and nothing in a field of another name, a
/// field of a type with its own `Debug`, a type that does not derive
/// `Debug`, or test code.
#[test]
fn the_scan_finds_each_way_a_type_holds_a_secret_as_text() -> anyhow::Result<()> {
    let fixture = r"
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate { pub url: ServiceUrl, pub token: Option<String>, pub status: Status }

#[derive(Debug, Clone)]
pub struct Connect { candidates: Vec<Candidate>, default_token: Option<String> }

#[derive(Debug)]
pub enum Resolution {
    Use { url: ServiceUrl, token: Option<String> },
    Reveal { secret: String, password: &'static str },
    Menu,
}

#[derive(Debug)]
pub struct Safe { token: Option<ServiceToken>, tokens: Vec<String>, text: String, count: usize }

#[derive(Clone)]
pub struct NotDebug { token: String }

#[cfg(test)]
mod tests {
    #[derive(Debug)]
    struct InTests { token: String }
}
";
    let found: Vec<(String, usize)> = derives_debug(&tokens(fixture)?)
        .into_iter()
        .map(|item| (item.name.to_owned(), secret_texts(item.body).len()))
        .collect();
    let expected: Vec<(String, usize)> = [
        ("Candidate", 1),
        ("Connect", 1),
        ("Resolution", 3),
        ("Safe", 0),
    ]
    .iter()
    .map(|(name, secrets)| ((*name).to_owned(), *secrets))
    .collect();
    assert_eq!(
        found, expected,
        "the scan must find each field named like a secret holding text, and nothing else"
    );
    Ok(())
}
