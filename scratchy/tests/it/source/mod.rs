//! Rust source read as tokens, for the tests that check the code itself.
//!
//! Shared by `statistics.rs`, which finds every statistic key the crate
//! writes, `markup_sites.rs`, which finds every place it parses a response
//! body, `one_walker.rs`, which finds every walk through downloader
//! middlewares, `shown_urls.rs`, which finds every URL formatted for
//! people, `wall_clock.rs`, which reads the tests themselves for every wait on
//! the clock, and `captured_logs.rs`, which reads them for every subscriber a
//! test installs. All need the same thing: calls recognised on tokens, with
//! comments, doc-comment examples, string contents and `#[cfg(test)]` items
//! out of the way, because a pattern over lines gets each of those wrong
//! silently. One lexer, rather than a copy per test, so a fix to how a string
//! or a comment ends reaches every one.
//!
//! It is also the one place that turns the workspace into directories to
//! read: [`members`] reads the root `Cargo.toml`'s `[workspace] members`, and
//! [`member_roots`] gives a scan every member's `src`, `tests` or `examples`
//! less the ones its own `NOT_SCANNED` list leaves out with a reason. The
//! scans once named `crawl/src` and `cli/src` by hand, and `service` and
//! `client` fell outside them; `scan_roots.rs` fails on a root named by hand.

// Imported only for its `write!` method on `String`; `as _` brings the trait
// into scope without taking the name `Write`.
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};

/// What a token is. Only three kinds are needed to find calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Tok {
    /// An identifier, keyword or number.
    Word(String),
    /// The contents of a string literal.
    Str(String),
    /// Any other single character, such as `.`, `(`, `&` or `!`.
    Punct(char),
}

/// A token and the line it starts on, for the failure messages.
#[derive(Debug, Clone)]
pub(crate) struct Token {
    /// What it is.
    pub(crate) tok: Tok,
    /// 1-based line number.
    pub(crate) line: usize,
}

impl Token {
    /// Whether this is the word or punctuation character `text`.
    ///
    /// A string literal never matches, which is the point of tokenizing:
    /// `"fn"` inside a string is not the keyword.
    pub(crate) fn is(&self, text: &str) -> bool {
        match &self.tok {
            Tok::Word(word) => word == text,
            Tok::Punct(c) => {
                let mut chars = text.chars();
                chars.next() == Some(*c) && chars.next().is_none()
            }
            Tok::Str(_) => false,
        }
    }

    /// The word, if this is one.
    pub(crate) fn word(&self) -> Option<&str> {
        match &self.tok {
            Tok::Word(word) => Some(word),
            _ => None,
        }
    }
}

/// Whether the token at `index` exists and is `text`.
pub(crate) fn is_at(tokens: &[Token], index: usize, text: &str) -> bool {
    tokens.get(index).is_some_and(|token| token.is(text))
}

/// A Rust source file being cut into tokens.
struct Lexer {
    /// The file as characters, so that a position is a character and not a
    /// byte in the middle of one.
    chars: Vec<char>,
    /// The next character to read.
    at: usize,
    /// The line `at` is on.
    line: usize,
    /// What has been read so far.
    tokens: Vec<Token>,
}

impl Lexer {
    /// The character `ahead` places past the cursor.
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    /// Moves past one character, counting lines as it goes.
    fn bump(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.at += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    /// Records a token that started on `line`.
    fn push(&mut self, tok: Tok, line: usize) {
        self.tokens.push(Token { tok, line });
    }

    /// Reads whatever starts at the cursor.
    fn step(&mut self, c: char) -> anyhow::Result<()> {
        let line = self.line;
        let next = self.peek(1);
        if c.is_whitespace() {
            self.bump();
        } else if c == '/' && next == Some('/') {
            // Line comments, doc comments included: an example in a doc
            // comment is not code the crawl runs.
            while self.peek(0).is_some_and(|c| c != '\n') {
                self.bump();
            }
        } else if c == '/' && next == Some('*') {
            self.block_comment(line)?;
        } else if c == '"' {
            self.bump();
            let text = self.cooked_string(line)?;
            self.push(Tok::Str(text), line);
        } else if c == '\'' {
            self.quote();
        } else if c.is_alphanumeric() || c == '_' {
            self.word(line)?;
        } else {
            self.bump();
            self.push(Tok::Punct(c), line);
        }
        Ok(())
    }

    /// Skips a block comment. Rust's nest, unlike C's, hence the depth.
    fn block_comment(&mut self, line: usize) -> anyhow::Result<()> {
        let mut depth = 0_usize;
        loop {
            match (self.peek(0), self.peek(1)) {
                (Some('/'), Some('*')) => {
                    depth += 1;
                    self.at += 2;
                }
                (Some('*'), Some('/')) => {
                    depth -= 1;
                    self.at += 2;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                (Some(_), _) => {
                    self.bump();
                }
                (None, _) => bail!("a block comment opened on line {line} never closes"),
            }
        }
    }

    /// Reads the rest of an ordinary string, its opening quote consumed.
    fn cooked_string(&mut self, line: usize) -> anyhow::Result<String> {
        let mut text = String::new();
        loop {
            match self.bump() {
                Some('"') => return Ok(text),
                Some('\\') => match self.bump() {
                    // A backslash ending a line continues the string on the
                    // next and drops that line's indentation.
                    Some('\n') => {
                        while self.peek(0).is_some_and(char::is_whitespace) {
                            self.bump();
                        }
                    }
                    Some('n') => text.push('\n'),
                    // `\"` and `\\` are the escapes that matter here: they
                    // must not end the string. No key needs any other.
                    Some(other) => text.push(other),
                    None => bail!("a string opened on line {line} never closes"),
                },
                Some(other) => text.push(other),
                None => bail!("a string opened on line {line} never closes"),
            }
        }
    }

    /// Reads the rest of a raw string such as `r#"..."#`, its opening quote
    /// consumed. It ends at a quote followed by as many `#` as it opened with.
    fn raw_string(&mut self, hashes: usize, line: usize) -> anyhow::Result<String> {
        let mut text = String::new();
        loop {
            match self.bump() {
                Some('"') if (0..hashes).all(|k| self.peek(k) == Some('#')) => {
                    self.at += hashes;
                    return Ok(text);
                }
                Some(other) => text.push(other),
                None => bail!("a raw string opened on line {line} never closes"),
            }
        }
    }

    /// Skips a character literal such as `'{'`, or the quote of a lifetime
    /// such as `'static`.
    ///
    /// Both start with the same quote, and telling them apart matters for
    /// one reason: read as anything else, `'"'` would open a string that
    /// swallowed the rest of the file.
    fn quote(&mut self) {
        self.bump();
        if self.peek(0) == Some('\\') {
            // An escape: `'\''`, `'\n'`, `'\u{7f}'`. Stepping over the
            // backslash *and* the character after it means an escaped quote
            // is never mistaken for the closing one.
            self.at += 2;
            while self.peek(0).is_some_and(|c| c != '\'') {
                self.bump();
            }
            self.bump();
        } else if self.peek(1) == Some('\'') {
            self.at += 2;
        }
        // Otherwise a lifetime: the quote is gone, and its name is read as
        // an ordinary word next time round.
    }

    /// Reads an identifier, keyword or number, or the prefix of a byte or
    /// raw string (`b"..."`, `r#"..."#`), which is read as the string.
    fn word(&mut self, line: usize) -> anyhow::Result<()> {
        let mut word = String::new();
        // `filter` turns `Some(c)` into `None` when `c` fails the test, so
        // the loop stops at the first character that is not part of a word.
        while let Some(c) = self.peek(0).filter(|c| c.is_alphanumeric() || *c == '_') {
            word.push(c);
            self.at += 1;
        }
        // How many `#` follow, as in `r#"`. Counted with a loop rather than
        // an open-ended range, which clippy rightly flags as a possibly
        // endless iterator even though `peek` runs out at the end of file.
        let mut hashes = 0;
        while self.peek(hashes) == Some('#') {
            hashes += 1;
        }
        if matches!(word.as_str(), "r" | "br" | "cr") && self.peek(hashes) == Some('"') {
            self.at += hashes + 1;
            let text = self.raw_string(hashes, line)?;
            self.push(Tok::Str(text), line);
        } else if matches!(word.as_str(), "b" | "c") && self.peek(0) == Some('"') {
            self.at += 1;
            let text = self.cooked_string(line)?;
            self.push(Tok::Str(text), line);
        } else {
            self.push(Tok::Word(word), line);
        }
        Ok(())
    }
}

/// Cuts Rust source into tokens, dropping comments.
fn tokenize(text: &str) -> anyhow::Result<Vec<Token>> {
    let mut lexer = Lexer {
        chars: text.chars().collect(),
        at: 0,
        line: 1,
        tokens: Vec::new(),
    };
    while let Some(c) = lexer.peek(0) {
        lexer.step(c)?;
    }
    Ok(lexer.tokens)
}

/// Whether `tokens` begins with `#[cfg(test)]`.
fn is_cfg_test(tokens: &[Token]) -> bool {
    const ATTRIBUTE: [&str; 7] = ["#", "[", "cfg", "(", "test", ")", "]"];
    tokens.len() >= ATTRIBUTE.len()
        && tokens
            .iter()
            .zip(ATTRIBUTE)
            .all(|(token, expected)| token.is(expected))
}

/// The index just past the item that begins at `start`: its `;`, or the `}`
/// closing its body, whichever the item has.
pub(crate) fn end_of_item(tokens: &[Token], start: usize) -> usize {
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate().skip(start) {
        match token.tok {
            Tok::Punct('(' | '[' | '{') => depth += 1,
            Tok::Punct(')' | ']') => depth = depth.saturating_sub(1),
            Tok::Punct('}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return index + 1;
                }
            }
            Tok::Punct(';') if depth == 0 => return index + 1,
            _ => {}
        }
    }
    tokens.len()
}

/// A `struct` or `enum` that derives a trait, as [`derives`] finds it.
pub(crate) struct DebugItem<'a> {
    /// Its name.
    pub(crate) name: &'a str,
    /// The line its `struct` or `enum` keyword is on.
    pub(crate) line: usize,
    /// The tokens after its name: its generics and fields.
    pub(crate) body: &'a [Token],
}

/// Every `struct` and `enum` in `tokens` that derives `Debug`, in order:
/// what the scans of a derived `Debug` over a URL (`shown_urls.rs`) and
/// over a secret (`shown_secrets.rs`) read. A `derive` behind `cfg_attr`
/// is not seen.
pub(crate) fn derives_debug(tokens: &[Token]) -> Vec<DebugItem<'_>> {
    derives(tokens, "Debug")
}

/// Every `struct` and `enum` in `tokens` whose `derive` names `name`
/// (`Debug`, `Serialize`), in order. A `derive` behind `cfg_attr` is not
/// seen.
pub(crate) fn derives<'a>(tokens: &'a [Token], name: &str) -> Vec<DebugItem<'a>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 1 < tokens.len() {
        if !(tokens[at].is("#") && tokens[at + 1].is("[")) {
            at += 1;
            continue;
        }
        let end = closing(tokens, at + 1);
        let attribute = &tokens[at + 2..end.saturating_sub(1)];
        at = end;
        if !(attribute.first().is_some_and(|word| word.is("derive"))
            && attribute.iter().any(|word| word.is(name)))
        {
            continue;
        }
        // Past the other attributes and the visibility, to `struct` or `enum`.
        let mut item = end;
        while is_at(tokens, item, "#") && is_at(tokens, item + 1, "[") {
            item = closing(tokens, item + 1);
        }
        if is_at(tokens, item, "pub") {
            item += 1;
            if is_at(tokens, item, "(") {
                item = closing(tokens, item);
            }
        }
        if !(is_at(tokens, item, "struct") || is_at(tokens, item, "enum")) {
            continue;
        }
        let Some(name) = tokens.get(item + 1).and_then(Token::word) else {
            continue;
        };
        found.push(DebugItem {
            name,
            line: tokens[item].line,
            body: &tokens[item + 2..end_of_item(tokens, item)],
        });
    }
    found
}

/// Drops every `#[cfg(test)]` item.
///
/// Returns the kept tokens and the names of test-only modules declared as
/// `mod name;`, whose code is in a file of its own that must be dropped too.
fn without_test_items(tokens: &[Token]) -> (Vec<Token>, Vec<String>) {
    let mut kept = Vec::with_capacity(tokens.len());
    let mut test_modules = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if is_cfg_test(&tokens[index..]) {
            let end = end_of_item(tokens, index + 7);
            // A slice pattern: `[.., module, name, semicolon]` matches any
            // slice of three or more and names its last three elements.
            if let [.., module, name, semicolon] = &tokens[index..end]
                && module.is("mod")
                && semicolon.is(";")
                && let Some(name) = name.word()
            {
                test_modules.push(name.to_owned());
            }
            index = end;
        } else {
            kept.push(tokens[index].clone());
            index += 1;
        }
    }
    (kept, test_modules)
}

/// One file of the crate, with its test code removed.
pub(crate) struct Source {
    /// Relative to the directory it was read from (`crawl/src` unless
    /// [`sources_under`] was given another), with `/` separators on every
    /// platform.
    pub(crate) path: String,
    /// The tokens outside `#[cfg(test)]` items.
    pub(crate) tokens: Vec<Token>,
}

/// Every `.rs` file under `dir`, sorted so failures list in a stable order.
fn rust_files(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in
            std::fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))?
        {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// The directory a file's `mod name;` declarations are looked up in: beside
/// a `mod.rs` or `lib.rs`, and in a directory named after any other file.
fn module_dir(path: &str) -> String {
    let (parent, file) = path.rsplit_once('/').unwrap_or(("", path));
    if matches!(file, "mod.rs" | "lib.rs" | "main.rs") {
        parent.to_owned()
    } else {
        path.trim_end_matches(".rs").to_owned()
    }
}

/// The tokens of `text` outside its `#[cfg(test)]` items, read as a file of
/// the crate is, for a test proving what its scan finds in a fixture.
pub(crate) fn tokens(text: &str) -> anyhow::Result<Vec<Token>> {
    Ok(without_test_items(&tokenize(text)?).0)
}

/// Every file of the crate that is compiled outside `cargo test`.
pub(crate) fn sources() -> anyhow::Result<Vec<Source>> {
    sources_under(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
}

/// Every file under `root`, a crate's `src`, that is compiled outside
/// `cargo test`.
pub(crate) fn sources_under(root: &Path) -> anyhow::Result<Vec<Source>> {
    let root = root.to_path_buf();
    let mut loaded = Vec::new();
    let mut test_only = Vec::new();
    for file in rust_files(&root)? {
        let path = file
            .strip_prefix(&root)?
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let text = std::fs::read_to_string(&file)
            .with_context(|| format!("reading {}", file.display()))?;
        let tokens = tokenize(&text).with_context(|| format!("tokenizing {path}"))?;
        let (tokens, modules) = without_test_items(&tokens);
        let dir = module_dir(&path);
        for module in modules {
            test_only.push(if dir.is_empty() {
                module
            } else {
                format!("{dir}/{module}")
            });
        }
        loaded.push(Source { path, tokens });
    }
    loaded.retain(|source| {
        !test_only.iter().any(|module| {
            source.path == format!("{module}.rs") || source.path.starts_with(&format!("{module}/"))
        })
    });
    Ok(loaded)
}

/// A directory of a workspace member that one scan does not read, as
/// `<member>/<dir>` (`service/src`), with why. Every scan that reads the
/// workspace passes its own list to [`member_roots`], so a member it leaves
/// out is left out by name, with a reason, and a new member is read by every
/// scan without anyone adding it.
pub(crate) type NotScanned = (&'static str, &'static str);

/// The workspace root: the directory holding the root `Cargo.toml`.
pub(crate) fn workspace_root() -> PathBuf {
    // `env!` reads a variable at compile time; Cargo sets this one to the
    // directory holding `crawl/Cargo.toml`, wherever the checkout is.
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Whether `path`'s file name ends in `.extension`, in any case.
pub(crate) fn has_extension(path: &str, extension: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// Every file of the workspace git tracks, or would (not ignored), that is
/// on disk, as its path from the workspace root with `/`, sorted: what the
/// scans of the whole tree (`svg_names.rs`, `written_paths.rs`) read and
/// hold names to. A file deleted but not yet staged is left out, and one
/// added but not yet staged is in, as the next commit has them.
///
/// Fails when `git` cannot list them, or lists none.
pub(crate) fn tracked_files() -> anyhow::Result<Vec<String>> {
    let root = workspace_root();
    let listed = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .output()
        .context("running git ls-files")?;
    if !listed.status.success() {
        bail!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&listed.stderr).trim()
        );
    }
    let mut files: Vec<String> = String::from_utf8(listed.stdout)
        .context("git ls-files listed a path that is not UTF-8")?
        .split('\0')
        .filter(|path| !path.is_empty() && root.join(path).is_file())
        .map(str::to_owned)
        .collect();
    files.sort();
    if files.is_empty() {
        bail!("git ls-files listed no file; is this a checkout?");
    }
    Ok(files)
}

/// The workspace's members, in the order the root `Cargo.toml`'s
/// `[workspace] members` lists them.
///
/// The one list of the crates a scan can read. Scans once named their roots
/// by hand (`crawl/src` and `cli/src`), and `service` and `client` fell
/// outside most of them from the day they were added.
pub(crate) fn members() -> anyhow::Result<Vec<String>> {
    let path = workspace_root().join("Cargo.toml");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let manifest: toml::Table = text.parse().context("parsing the root Cargo.toml")?;
    let members = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("members"))
        .and_then(toml::Value::as_array)
        .context("the root Cargo.toml has no [workspace] members list")?;
    let mut names = Vec::new();
    for member in members {
        let name = member
            .as_str()
            .context("a [workspace] member of the root Cargo.toml is not a string")?;
        if name.contains(['*', '?', '[']) {
            bail!(
                "the [workspace] member {name:?} is a glob; `source::members` reads names, so \
                 expand it there"
            );
        }
        names.push(name.to_owned());
    }
    if names.is_empty() {
        bail!("the root Cargo.toml lists no [workspace] members");
    }
    Ok(names)
}

/// The directories a scan reads: `<member>/<dir>` for every workspace member
/// and every one of `dirs` that exists, less those `excluded` names, each as
/// its path from the workspace root (`cli/src`) and on disk.
///
/// Fails on an exclusion naming no such directory, or giving no reason, so a
/// stale entry is removed rather than kept; and on a member none of whose
/// `dirs` is read and which no exclusion names, so each member is read or
/// left out on purpose.
pub(crate) fn member_roots(
    dirs: &[&str],
    excluded: &[NotScanned],
) -> anyhow::Result<Vec<(String, PathBuf)>> {
    let root = workspace_root();
    let members = members()?;
    for (dir, why) in excluded {
        // A member's own path can hold a `/` (`e2e/site`), so the member is
        // matched as a prefix rather than split off at the first `/`.
        let known = members.iter().any(|member| {
            dir.strip_prefix(member.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .is_some_and(|sub| dirs.contains(&sub))
        });
        if !known || !root.join(dir).is_dir() {
            bail!(
                "an exclusion names {dir:?}, which is not <member>/<dir> for a workspace member and \
                 one of {dirs:?} this scan reads; remove the entry"
            );
        }
        if why.trim().is_empty() {
            bail!("the exclusion of {dir} gives no reason; say why this scan does not read it");
        }
    }
    let mut roots = Vec::new();
    for member in &members {
        let mut covered = false;
        for dir in dirs {
            let relative = format!("{member}/{dir}");
            if excluded.iter().any(|(named, _)| *named == relative) {
                covered = true;
                continue;
            }
            let path = root.join(&relative);
            if path.is_dir() {
                covered = true;
                roots.push((relative, path));
            }
        }
        if !covered {
            bail!(
                "workspace member {member} has none of {dirs:?}, so this scan reads nothing of it; \
                 add an exclusion saying why, or the directory it should read"
            );
        }
    }
    Ok(roots)
}

/// Every Rust file compiled outside `cargo test`, in every workspace member's
/// `src` that `excluded` does not name, with paths relative to the
/// repository root.
pub(crate) fn workspace_sources(excluded: &[NotScanned]) -> anyhow::Result<Vec<Source>> {
    let mut all = Vec::new();
    for (prefix, root) in member_roots(&["src"], excluded)? {
        for mut source in sources_under(&root)? {
            source.path = format!("{prefix}/{}", source.path);
            all.push(source);
        }
    }
    Ok(all)
}

/// The tokens of every `#[cfg(test)]` item in `tokens`, each without its
/// attribute, and the names of test-only modules declared as `mod name;`.
fn only_test_items(tokens: &[Token]) -> (Vec<Token>, Vec<String>) {
    let mut kept = Vec::new();
    let mut test_modules = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if is_cfg_test(&tokens[index..]) {
            let end = end_of_item(tokens, index + 7);
            if let [.., module, name, semicolon] = &tokens[index..end]
                && module.is("mod")
                && semicolon.is(";")
                && let Some(name) = name.word()
            {
                test_modules.push(name.to_owned());
            }
            kept.extend_from_slice(&tokens[index + 7..end]);
            index = end;
        } else {
            index += 1;
        }
    }
    (kept, test_modules)
}

/// Every piece of test code in the workspace, with paths relative to the
/// repository root: each file under every member's `tests` whole, and from
/// every member's `src` the `#[cfg(test)]` items and the files of test-only
/// modules, less the directories `excluded` names.
///
/// The inverse of [`workspace_sources`], for the scans that read what a test
/// does rather than what the crate ships.
pub(crate) fn test_sources(excluded: &[NotScanned]) -> anyhow::Result<Vec<Source>> {
    let roots = member_roots(&["src", "tests"], excluded)?;
    let mut all = Vec::new();
    for (prefix, root) in roots
        .iter()
        .filter(|(prefix, _)| prefix.ends_with("/tests"))
    {
        for file in rust_files(root)? {
            let path = relative(root, &file)?;
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()))?;
            let tokens = tokenize(&text).with_context(|| format!("tokenizing {prefix}/{path}"))?;
            all.push(Source {
                path: format!("{prefix}/{path}"),
                tokens,
            });
        }
    }
    for (prefix, root) in roots.iter().filter(|(prefix, _)| prefix.ends_with("/src")) {
        let mut loaded = Vec::new();
        let mut test_only = Vec::new();
        for file in rust_files(root)? {
            let path = relative(root, &file)?;
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()))?;
            let whole = tokenize(&text).with_context(|| format!("tokenizing {prefix}/{path}"))?;
            let (items, modules) = only_test_items(&whole);
            let dir = module_dir(&path);
            for module in modules {
                test_only.push(if dir.is_empty() {
                    module
                } else {
                    format!("{dir}/{module}")
                });
            }
            loaded.push((path, whole, items));
        }
        for (path, whole, items) in loaded {
            let test_module = test_only.iter().any(|module| {
                path == format!("{module}.rs") || path.starts_with(&format!("{module}/"))
            });
            all.push(Source {
                path: format!("{prefix}/{path}"),
                tokens: if test_module { whole } else { items },
            });
        }
    }
    Ok(all)
}

/// `file` relative to `root`, with `/` separators on every platform.
fn relative(root: &Path, file: &Path) -> anyhow::Result<String> {
    Ok(file
        .strip_prefix(root)?
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/"))
}

/// Every token of `text`, test items included, read as a file under `tests/`
/// is, for a test proving what its scan finds in a fixture.
pub(crate) fn all_tokens(text: &str) -> anyhow::Result<Vec<Token>> {
    tokenize(text)
}

/// The source at `path`.
pub(crate) fn find_source<'a>(sources: &'a [Source], path: &str) -> Result<&'a Source, String> {
    sources
        .iter()
        .find(|source| source.path == path)
        .ok_or_else(|| format!("{path} is not in crawl/src any more"))
}

/// Prints tokens back as compact source, with a space only between two
/// words: `stats.set(Arc::clone(&context.stats))`.
pub(crate) fn render(tokens: &[Token]) -> String {
    let mut out = String::new();
    let mut after_word = false;
    for token in tokens {
        match &token.tok {
            Tok::Word(word) => {
                if after_word {
                    out.push(' ');
                }
                out.push_str(word);
            }
            // `write!` into a `String` formats in place instead of building
            // a second string to copy in. It returns a `Result` only because
            // other writers can fail; writing to a `String` never does.
            Tok::Str(text) => {
                let _ = write!(out, "{text:?}");
            }
            Tok::Punct(c) => out.push(*c),
        }
        after_word = matches!(token.tok, Tok::Word(_));
    }
    out
}

/// How a macro takes what it formats.
#[derive(Clone, Copy)]
pub(crate) enum Shape {
    /// A `tracing` macro: fields, then a format string and its arguments.
    Log,
    /// This many other arguments, then a format string and its arguments.
    Format(usize),
}

/// Every macro that builds text a person reads.
pub(crate) const MACROS: &[(&str, Shape)] = &[
    ("trace", Shape::Log),
    ("debug", Shape::Log),
    ("info", Shape::Log),
    ("warn", Shape::Log),
    ("error", Shape::Log),
    ("event", Shape::Log),
    ("format", Shape::Format(0)),
    ("format_args", Shape::Format(0)),
    ("write", Shape::Format(1)),
    ("writeln", Shape::Format(1)),
    ("print", Shape::Format(0)),
    ("println", Shape::Format(0)),
    ("eprint", Shape::Format(0)),
    ("eprintln", Shape::Format(0)),
    ("panic", Shape::Format(0)),
    ("unreachable", Shape::Format(0)),
    ("anyhow", Shape::Format(0)),
    ("bail", Shape::Format(0)),
    ("ensure", Shape::Format(1)),
];

/// The index just past the bracket closing the one at `open`.
pub(crate) fn closing(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token.tok {
            Tok::Punct('(' | '[' | '{') => depth += 1,
            Tok::Punct(')' | ']' | '}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// The arguments of the call whose opening bracket is at `open`, split at the
/// commas outside every bracket.
pub(crate) fn arguments(tokens: &[Token], open: usize) -> Vec<&[Token]> {
    let end = closing(tokens, open).saturating_sub(1);
    let mut out = Vec::new();
    let mut depth = 0_usize;
    let mut start = open + 1;
    for (at, token) in tokens.iter().enumerate().take(end).skip(open + 1) {
        match token.tok {
            Tok::Punct('(' | '[' | '{') => depth += 1,
            Tok::Punct(')' | ']' | '}') => depth = depth.saturating_sub(1),
            Tok::Punct(',') if depth == 0 => {
                out.push(&tokens[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    if start < end {
        out.push(&tokens[start..end]);
    }
    out
}

/// `expression` without the `&`, `*`, `mut` and the `%` or `?` of a log
/// field in front of it.
pub(crate) fn bare(mut expression: &[Token]) -> &[Token] {
    while let [first, rest @ ..] = expression
        && ["&", "*", "%", "?", "mut"]
            .iter()
            .any(|text| first.is(text))
    {
        expression = rest;
    }
    expression
}

/// Whether `expression` is a literal: a string, a number or a boolean.
pub(crate) fn is_literal(expression: &[Token]) -> bool {
    match bare(expression) {
        [only] => match &only.tok {
            Tok::Str(_) => true,
            Tok::Word(word) => {
                word == "true" || word == "false" || word.starts_with(|c: char| c.is_ascii_digit())
            }
            Tok::Punct(_) => false,
        },
        _ => false,
    }
}

/// The name and the value of a `name = value` argument, and no name for an
/// argument without one. A `tracing` field name may be dotted or a string.
pub(crate) fn split_field(argument: &[Token]) -> (Option<&str>, &[Token]) {
    let equals = argument.iter().enumerate().position(|(at, token)| {
        let before = at.checked_sub(1).and_then(|before| argument.get(before));
        token.is("=")
            && !is_at(argument, at + 1, "=")
            && !before.is_some_and(|before| ["=", "!", "<", ">"].iter().any(|text| before.is(text)))
    });
    if let Some(at) = equals
        && at > 0
        && argument[..at].iter().all(|token| {
            token.word().is_some() || token.is(".") || matches!(token.tok, Tok::Str(_))
        })
    {
        let name = match &argument[at - 1].tok {
            Tok::Word(word) | Tok::Str(word) => Some(word.as_str()),
            Tok::Punct(_) => None,
        };
        return (name, &argument[at + 1..]);
    }
    (None, argument)
}

/// The names captured inline by a format string, as in `{name}` or
/// `{name:?}`. Positional placeholders capture nothing here; their arguments
/// are read after the string.
pub(crate) fn captures(literal: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut characters = literal.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '{' {
            continue;
        }
        if characters.peek() == Some(&'{') {
            characters.next();
            continue;
        }
        let inside: String = characters.by_ref().take_while(|c| *c != '}').collect();
        let name = inside.split(':').next().unwrap_or_default().trim();
        if !name.is_empty() && !name.bytes().all(|byte| byte.is_ascii_digit()) {
            out.push(name.to_owned());
        }
    }
    out
}

/// Every function in `tokens`: its name, and the span from its `fn` to the
/// end of its body.
pub(crate) fn functions(tokens: &[Token]) -> Vec<(&str, usize, usize)> {
    tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| token.is("fn"))
        .filter_map(|(at, _)| {
            let name = tokens.get(at + 1)?.word()?;
            Some((name, at, end_of_item(tokens, at)))
        })
        .collect()
}

/// One thing a message formats.
pub(crate) enum Formatted<'a> {
    /// A field of a log line or an argument after a format string, with its
    /// name when it has one.
    Value {
        /// The field's or the argument's name.
        field: Option<&'a str>,
        /// What it formats.
        expression: &'a [Token],
    },
    /// A name the format string captures, as in `{name}`, that no argument
    /// after the string names.
    Capture(String),
}

/// A message some code builds.
pub(crate) struct Message<'a> {
    /// The index of the macro's name, or of `error` in `#[error(...)]`.
    pub(crate) at: usize,
    /// The line it starts on.
    pub(crate) line: usize,
    /// Whether it is a `thiserror` `#[error(...)]` attribute.
    pub(crate) attribute: bool,
    /// What it formats, in order: each field or argument, then each capture.
    pub(crate) formats: Vec<Formatted<'a>>,
}

/// Every message `tokens` build: each call of a macro in [`MACROS`], and each
/// `thiserror` `#[error(...)]` attribute, which formats as `format!` does.
///
/// Shared by `shown_urls.rs`, which judges each value as a URL, and
/// `shown_errors.rs`, which judges it as an error, so that both read a message
/// the same way.
pub(crate) fn messages(tokens: &[Token]) -> Vec<Message<'_>> {
    let mut out = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let Some(name) = token.word() else {
            continue;
        };
        let attribute = name == "error"
            && is_at(tokens, at + 1, "(")
            && at
                .checked_sub(2)
                .is_some_and(|hash| is_at(tokens, hash, "#") && is_at(tokens, hash + 1, "["));
        let shape = if attribute {
            Some(Shape::Format(0))
        } else if is_at(tokens, at + 1, "!") && is_at(tokens, at + 2, "(") {
            MACROS
                .iter()
                .find(|(named, _)| *named == name)
                .map(|(_, shape)| *shape)
        } else {
            None
        };
        let Some(shape) = shape else {
            continue;
        };
        let arguments = arguments(tokens, if attribute { at + 1 } else { at + 2 });
        let mut formats = Vec::new();
        match shape {
            Shape::Log => {
                for (index, argument) in arguments.iter().enumerate() {
                    if let [only] = argument
                        && let Tok::Str(literal) = &only.tok
                    {
                        format_string(literal, &arguments[index + 1..], &mut formats);
                        break;
                    }
                    // `target:`, `parent:` and `name:` say where an event
                    // goes, not what it holds.
                    if argument.first().is_some_and(|first| first.word().is_some())
                        && is_at(argument, 1, ":")
                        && !is_at(argument, 2, ":")
                    {
                        continue;
                    }
                    let (field, expression) = split_field(argument);
                    formats.push(Formatted::Value { field, expression });
                }
            }
            Shape::Format(skip) => {
                if let Some([only]) = arguments.get(skip)
                    && let Tok::Str(literal) = &only.tok
                {
                    format_string(
                        literal,
                        arguments.get(skip + 1..).unwrap_or_default(),
                        &mut formats,
                    );
                }
            }
        }
        out.push(Message {
            at,
            line: token.line,
            attribute,
            formats,
        });
    }
    out
}

/// What a format string and the arguments after it format, added to
/// `formats`: each argument, then each capture no argument names.
fn format_string<'a>(literal: &str, rest: &[&'a [Token]], formats: &mut Vec<Formatted<'a>>) {
    let mut named = std::collections::BTreeSet::new();
    for argument in rest {
        let (field, expression) = split_field(argument);
        if let Some(field) = field {
            named.insert(field);
        }
        formats.push(Formatted::Value { field, expression });
    }
    for capture in captures(literal) {
        if !named.contains(capture.as_str()) {
            formats.push(Formatted::Capture(capture));
        }
    }
}

/// The name of the function whose `fn` most closely precedes `index`.
pub(crate) fn enclosing_function(tokens: &[Token], index: usize) -> Option<&str> {
    (0..index)
        .rev()
        .find(|&at| tokens[at].is("fn"))
        .and_then(|at| tokens.get(at + 1))
        .and_then(Token::word)
}

/// The index of the bracket opening the one closing at `close`.
pub(crate) fn opening(tokens: &[Token], close: usize) -> usize {
    let mut depth = 0_usize;
    for at in (0..=close).rev() {
        match tokens[at].tok {
            Tok::Punct(')' | ']' | '}') => depth += 1,
            Tok::Punct('(' | '[' | '{') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    0
}

/// The index of the first token of the receiver of the method call whose `.`
/// is at `dot`: the chain of paths, fields, calls, indexing, `?` and `.await`
/// before it, back to the first token that cannot continue one.
pub(crate) fn receiver_start(tokens: &[Token], dot: usize) -> usize {
    let mut dot = dot;
    loop {
        let mut end = dot;
        while end > 0 && tokens[end - 1].is("?") {
            end -= 1;
        }
        let Some(last) = end.checked_sub(1) else {
            return end;
        };
        let mut start = if tokens[last].is(")") || tokens[last].is("]") {
            let open = opening(tokens, last);
            if open >= 1 && tokens[open - 1].word().is_some() {
                // `f(..)`, `.m(..)` or `x[..]`.
                open - 1
            } else if open >= 2 && tokens[open - 1].is("!") && tokens[open - 2].word().is_some() {
                open - 2
            } else {
                open
            }
        } else if tokens[last].word().is_some() {
            last
        } else {
            return end;
        };
        while start >= 3
            && tokens[start - 1].is(":")
            && tokens[start - 2].is(":")
            && tokens[start - 3].word().is_some()
        {
            start -= 3;
        }
        if start >= 1 && tokens[start - 1].is(".") {
            dot = start - 1;
        } else {
            return start;
        }
    }
}

/// The first index from `from` of a token at bracket depth zero that `stops`
/// is true of, if one comes before the bracket enclosing `from` closes.
fn at_depth_zero(tokens: &[Token], from: usize, stops: impl Fn(usize) -> bool) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate().skip(from) {
        if depth == 0 && stops(at) {
            return Some(at);
        }
        match token.tok {
            Tok::Punct('(' | '[' | '{') => depth += 1,
            Tok::Punct(')' | ']' | '}') => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    None
}

/// The index past the generics opening at `at`, or `at` when none do.
fn past_angles(tokens: &[Token], at: usize) -> usize {
    if !is_at(tokens, at, "<") {
        return at;
    }
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate().skip(at) {
        if token.is("<") {
            depth += 1;
        } else if token.is(">") && !(index > 0 && tokens[index - 1].is("-")) {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return index + 1;
            }
        }
    }
    tokens.len()
}

/// The pattern and the value of the binding whose first token is at `at`, if
/// one starts there: a `let`, a `for`, or a closure and the call it is given
/// to, as what the closure's parameters are made from.
fn binding_at(tokens: &[Token], at: usize) -> Option<(Range<usize>, Range<usize>)> {
    let token = &tokens[at];
    let single = |index: usize, text: &str| {
        is_at(tokens, index, text)
            && !is_at(tokens, index + 1, text)
            && !(index > 0 && tokens[index - 1].is(text))
    };
    if token.is("let") {
        let condition = at >= 1
            && (tokens[at - 1].is("if")
                || tokens[at - 1].is("while")
                || (at >= 2 && tokens[at - 1].is("&") && tokens[at - 2].is("&")));
        let equals = at_depth_zero(tokens, at + 1, |index| {
            (single(index, "=") && !["!", "<", ">"].iter().any(|op| tokens[index - 1].is(op)))
                || tokens[index].is(";")
        })?;
        if !tokens[equals].is("=") {
            return None;
        }
        let typed = at_depth_zero(tokens, at + 1, |index| {
            index == equals || single(index, ":")
        })?;
        let end = at_depth_zero(tokens, equals + 1, |index| {
            tokens[index].is(";")
                || tokens[index].is("else")
                || (condition && (tokens[index].is("{") || single(index, "&")))
        })
        .unwrap_or(tokens.len());
        return Some((at + 1..typed, equals + 1..end));
    }
    if token.is("for") {
        let within = at_depth_zero(tokens, at + 1, |index| {
            tokens[index].is("in") || tokens[index].is("{") || tokens[index].is(";")
        })?;
        if !tokens[within].is("in") {
            return None;
        }
        let body = at_depth_zero(tokens, within + 1, |index| tokens[index].is("{"))?;
        return Some((at + 1..within, within + 1..body));
    }
    let opens_closure = token.is("|")
        && !is_at(tokens, at + 1, "|")
        && at >= 1
        && ["(", ",", "=", "move", "return", "{", ";"]
            .iter()
            .any(|before| tokens[at - 1].is(before));
    if !opens_closure {
        return None;
    }
    let params_end = at_depth_zero(tokens, at + 1, |index| tokens[index].is("|"))?;
    // The bracket the closure is an argument in, and what that call is made
    // on or named by, with the arguments before the closure.
    let mut depth = 0_usize;
    let open = (0..at).rev().find(|&index| match tokens[index].tok {
        Tok::Punct(')' | ']' | '}') => {
            depth += 1;
            false
        }
        Tok::Punct('(' | '[' | '{') => {
            let outermost = depth == 0;
            depth = depth.saturating_sub(1);
            outermost
        }
        _ => false,
    })?;
    if !tokens[open].is("(") {
        return None;
    }
    let host = if open >= 2 && tokens[open - 1].word().is_some() && tokens[open - 2].is(".") {
        receiver_start(tokens, open - 2)
    } else {
        open.saturating_sub(1)
    };
    Some((at + 1..params_end, host..at))
}

/// What a scan counts as holding the values it looks for, such as a plug-in
/// or a parsed page, and how it follows them through the code.
///
/// # How a value is followed
///
/// From tokens, without types, so a value is held only as far as the tokens
/// show: by a field of a `struct` or a parameter or `let` written with a type
/// that names one of `types`; by `self` in an `impl` for one; by a call of a
/// function whose return type names one, or of a path through one; and by a
/// `let`, `for` or closure binding made from any of those without a call that
/// `consumes` it. A value reached any other way, through a tuple struct's
/// field, a `match` arm's binding, a generic parameter bound by one of
/// `types`, or a call that `consumes` wrongly counts as answering something
/// else, is not seen.
///
/// Shared by `hung_plugins.rs`, which finds calls made on a plug-in, and
/// `inert_templates.rs`, which finds walks made on a parsed page, so that the
/// two read a binding the same way.
pub(crate) struct Holding<'a> {
    /// The type names whose values are held.
    types: Vec<String>,
    /// Every field of a `struct` of the sources written with one of `types`.
    fields: std::collections::BTreeSet<String>,
    /// Every function of the sources whose return type names one of `types`.
    makers: std::collections::BTreeSet<String>,
    /// Whether the call whose name is at an index answers something that
    /// holds none, whatever its receiver and arguments hold.
    consumes: Consumes<'a>,
}

/// Whether the call whose name is at an index of the tokens answers something
/// that holds no value a [`Holding`] follows.
type Consumes<'a> = Box<dyn Fn(&[Token], usize) -> bool + 'a>;

/// Which names hold a value in each function of one file, from
/// [`Holding::holders`].
pub(crate) struct Holders {
    /// The fields holding one, which hold one in every function.
    fields: std::collections::BTreeSet<String>,
    /// Each function's span, from its `fn` to the end of its body, and the
    /// names holding one in it.
    scopes: Vec<(usize, usize, std::collections::BTreeSet<String>)>,
}

impl Holders {
    /// The names holding a value at `index`: those of the innermost function
    /// around it.
    pub(crate) fn at(&self, index: usize) -> &std::collections::BTreeSet<String> {
        self.scopes
            .iter()
            .filter(|(start, end, _)| (*start..*end).contains(&index))
            .max_by_key(|(start, _, _)| *start)
            .map_or(&self.fields, |(_, _, holders)| holders)
    }
}

impl<'a> Holding<'a> {
    /// Values of `types`, as `sources` hold them, and consumed by a call
    /// `consumes` is true of.
    pub(crate) fn new<'t>(
        types: impl IntoIterator<Item = &'t str>,
        sources: &[Source],
        consumes: impl Fn(&[Token], usize) -> bool + 'a,
    ) -> Self {
        let mut holding = Self {
            types: types.into_iter().map(str::to_owned).collect(),
            fields: std::collections::BTreeSet::new(),
            makers: std::collections::BTreeSet::new(),
            consumes: Box::new(consumes),
        };
        let mut fields = std::collections::BTreeSet::new();
        let mut makers = std::collections::BTreeSet::new();
        for file in sources {
            let tokens = &file.tokens;
            for at in 0..tokens.len() {
                if tokens[at].is("struct")
                    && let Some(open) = (at..tokens.len())
                        .take_while(|&index| !tokens[index].is(";") && !tokens[index].is("("))
                        .find(|&index| tokens[index].is("{"))
                {
                    holding.typed_names(tokens, open..closing(tokens, open), &mut fields);
                }
                if tokens[at].is("fn")
                    && let Some(name) = tokens.get(at + 1).and_then(Token::word)
                    && let Some(arrow) = at_depth_zero(tokens, at + 2, |index| {
                        (tokens[index].is("-") && is_at(tokens, index + 1, ">"))
                            || ["{", ";", "where"].iter().any(|end| tokens[index].is(end))
                    })
                    && tokens[arrow].is("-")
                    && holding.names_a_type(tokens, arrow + 2)
                {
                    makers.insert(name.to_owned());
                }
            }
        }
        holding.fields = fields;
        holding.makers = makers;
        holding
    }

    /// Whether `token` is one of the types.
    fn is_type(&self, token: &Token) -> bool {
        self.types.iter().any(|name| token.is(name))
    }

    /// Whether the type written from `start` names one of the types: `&dyn
    /// Spider`, `Vec<Arc<dyn Extension>>`, `ElementRef<'_>`.
    fn names_a_type(&self, tokens: &[Token], start: usize) -> bool {
        let mut angle = 0_usize;
        let mut depth = 0_usize;
        for at in start..tokens.len().min(start + 64) {
            let token = &tokens[at];
            if self.is_type(token) {
                return true;
            }
            if token.is("<") {
                angle += 1;
            } else if token.is(">") && !(at > 0 && tokens[at - 1].is("-")) {
                let Some(outer) = angle.checked_sub(1) else {
                    return false;
                };
                angle = outer;
            } else if token.is("(") || token.is("[") {
                depth += 1;
            } else if token.is(")") || token.is("]") {
                let Some(outer) = depth.checked_sub(1) else {
                    return false;
                };
                depth = outer;
            } else if angle == 0
                && depth == 0
                && [",", ";", "=", "{", "}", "|", "where"]
                    .iter()
                    .any(|end| token.is(end))
            {
                return false;
            }
        }
        false
    }

    /// Adds to `into` every name in `span` written with a type that names
    /// one of the types: a field, a parameter, or a `let` or a closure's
    /// parameter.
    fn typed_names(
        &self,
        tokens: &[Token],
        span: Range<usize>,
        into: &mut std::collections::BTreeSet<String>,
    ) {
        for at in span {
            if let Some(word) = tokens[at].word()
                && is_at(tokens, at + 1, ":")
                && !is_at(tokens, at + 2, ":")
                && !(at > 0 && tokens[at - 1].is(":"))
                && self.names_a_type(tokens, at + 2)
            {
                into.insert(word.to_owned());
            }
        }
    }

    /// Whether the function whose `fn` is at `start` is in an `impl` for a
    /// type naming one of the types, so that its `self` holds one.
    fn self_holds(&self, tokens: &[Token], start: usize) -> bool {
        let mut depth = 0_usize;
        for at in (0..start).rev() {
            if tokens[at].is("}") {
                depth += 1;
            } else if tokens[at].is("{") {
                if depth > 0 {
                    depth -= 1;
                    continue;
                }
                let header_start = (0..at)
                    .rev()
                    .find(|&before| {
                        tokens[before].is(";") || tokens[before].is("{") || tokens[before].is("}")
                    })
                    .map_or(0, |before| before + 1);
                let Some(implementing) = (header_start..at).find(|&index| tokens[index].is("impl"))
                else {
                    return false;
                };
                let after = past_angles(tokens, implementing + 1);
                let self_type = (after..at)
                    .find(|&index| tokens[index].is("for"))
                    .map_or(after, |index| index + 1);
                return tokens[self_type..at]
                    .iter()
                    .take_while(|token| !token.is("where"))
                    .any(|token| self.is_type(token));
            }
        }
        false
    }

    /// The holder of a value the token at `at` names, if it does: a call of
    /// a function answering one, one of the types, or a word in `holders`
    /// that is not a function, a macro, a segment of a longer path or a field
    /// being given a value (`spider: ..`).
    fn holder_at<'t>(
        &self,
        tokens: &'t [Token],
        at: usize,
        holders: &std::collections::BTreeSet<String>,
    ) -> Option<&'t str> {
        let word = tokens[at].word()?;
        let path_after = is_at(tokens, at + 1, ":") && is_at(tokens, at + 2, ":");
        if is_at(tokens, at + 1, ":") && !path_after {
            return None;
        }
        let called = is_at(tokens, at + 1, "(");
        if called && self.makers.contains(word) && !(at > 0 && tokens[at - 1].is("fn")) {
            return Some(word);
        }
        if self.is_type(&tokens[at]) {
            return Some(word);
        }
        let path_before = at >= 2 && tokens[at - 1].is(":") && tokens[at - 2].is(":");
        (holders.contains(word)
            && !called
            && !is_at(tokens, at + 1, "!")
            && !path_after
            && !path_before)
            .then_some(word)
    }

    /// The holder of the value the tokens in `span` evaluate to, as far as
    /// they show: the last one they name that no call within the span
    /// consumes. A call that consumes answers something else, so what it is
    /// called on and its arguments are no longer the value:
    /// `context.scheduler.len().await` is a number.
    pub(crate) fn holder_in<'t>(
        &self,
        tokens: &'t [Token],
        span: Range<usize>,
        holders: &std::collections::BTreeSet<String>,
    ) -> Option<&'t str> {
        let mut named: Vec<(usize, &str)> = Vec::new();
        // The end of the arguments of the last consuming call met, whose
        // values that call consumes too.
        let mut consumed = 0;
        for at in span {
            if at > 0 && (self.consumes)(tokens, at) {
                let from = if tokens[at - 1].is(".") {
                    receiver_start(tokens, at - 1)
                } else {
                    at.saturating_sub(4)
                };
                named.retain(|(held, _)| *held < from);
                if is_at(tokens, at + 1, "(") {
                    consumed = consumed.max(closing(tokens, at + 1));
                }
            } else if at >= consumed
                && let Some(holder) = self.holder_at(tokens, at, holders)
            {
                named.push((at, holder));
            }
        }
        named.last().map(|(_, holder)| *holder)
    }

    /// The holder of the value the receiver of the method call whose `.` is
    /// at `dot` holds, if it holds one.
    pub(crate) fn receiver<'t>(
        &self,
        tokens: &'t [Token],
        dot: usize,
        holders: &Holders,
    ) -> Option<&'t str> {
        self.holder_in(tokens, receiver_start(tokens, dot)..dot, holders.at(dot))
    }

    /// Which names hold a value in each function of `tokens`: the fields,
    /// `self` in an `impl` for one of the types, the names written with one,
    /// and the names bound from a value held, until no more are found.
    pub(crate) fn holders(&self, tokens: &[Token]) -> Holders {
        let scopes = functions(tokens)
            .into_iter()
            .map(|(_, start, end)| {
                let mut holders = self.fields.clone();
                if self.self_holds(tokens, start) {
                    holders.insert("self".to_owned());
                }
                self.typed_names(tokens, start..end, &mut holders);
                let bindings: Vec<_> = (start..end)
                    .filter_map(|at| binding_at(tokens, at))
                    .collect();
                loop {
                    let mut found = Vec::new();
                    for (pattern, value) in &bindings {
                        if self.holder_in(tokens, value.clone(), &holders).is_none() {
                            continue;
                        }
                        for token in &tokens[pattern.clone()] {
                            if let Some(word) = token.word()
                                && word.starts_with(|c: char| c.is_lowercase() || c == '_')
                                && !matches!(word, "_" | "mut" | "ref")
                                && !holders.contains(word)
                            {
                                found.push(word.to_owned());
                            }
                        }
                    }
                    if found.is_empty() {
                        break;
                    }
                    holders.extend(found);
                }
                (start, end, holders)
            })
            .collect();
        Holders {
            fields: self.fields.clone(),
            scopes,
        }
    }
}
