//! The one way the workspace writes a file: whole or not at all
//! ([`AtomicFile`]).
//!
//! `fs::write` truncates the file and then writes, so a write cut short (a
//! full disk, a crash, a power loss) leaves neither the old contents nor the
//! new, and a reader that comes while it runs reads half of it; and a
//! rename made before the bytes reach the disk can leave the new name over
//! an empty file. Both crates wrote that way in several places, each its
//! own. In `crawl`, the HTTP cache wrote a response's body and then its
//! metadata in place, so a crash or a second crawl reading the same
//! directory could find a truncated body or metadata cut short, and one
//! entry's metadata beside another response's body. In the service, the
//! first start's config file, created and then written, could be left cut
//! short and was never written again.
//!
//! [`AtomicFile`] writes beside the file, at `<name>.part` ([`part`]),
//! flushes it to disk, renames it over the file and flushes the directory,
//! so a reader finds the old file or the whole new one. The part's name is
//! fixed, not random: a write cut short leaves only that part, which the
//! next write of the same file replaces (an extract of gigabytes is not
//! left behind under a new name each time). Dropped before
//! [`AtomicFile::commit`], it removes the part. So one path has one writer
//! at a time: two writing the same path at once share its part.
//!
//! It lives here, in the crate every other one depends on, so there is one
//! of it: the service writes through it too (`scratchy::files`), and names
//! nothing of its own crate in doing so, so every layer of it may use it.
//! The CLI has its own, `cli/src/files.rs`, which names its failures for a
//! person at a terminal and sets who may read the file.
//! `every_file_is_written_whole` in `crawl/tests/it/whole_files.rs` fails on
//! a file written any other way in the `src` of `crawl`, `service`,
//! `client` or the test site: write a new kind of file through here, not
//! beside it.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// Where [`AtomicFile`] writes `path` before it is whole: `<name>.part`
/// beside it (`FR.osm.pbf.part`).
#[must_use]
pub fn part(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(OsString::from).unwrap_or_default();
    name.push(".part");
    path.with_file_name(name)
}

/// A file being written at [`part`] of `path`, which [`AtomicFile::commit`]
/// renames over `path` once every byte is on disk; dropped uncommitted, the
/// part is removed and `path` is as it was.
#[derive(Debug)]
pub struct AtomicFile {
    file: File,
    part: PathBuf,
    path: PathBuf,
    done: bool,
}

impl AtomicFile {
    /// Starts writing `path`, making its directory: nothing is at `path`
    /// until [`AtomicFile::commit`]. A part a write cut short left is
    /// replaced.
    ///
    /// # Errors
    ///
    /// When the directory or the part cannot be made.
    pub fn create(path: &Path) -> io::Result<Self> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            fs::create_dir_all(dir)?;
        }
        let part = part(path);
        Ok(Self {
            file: File::create(&part)?,
            part,
            path: path.to_path_buf(),
            done: false,
        })
    }

    /// The part being written, for a caller that writes into it.
    #[must_use]
    pub fn file(&self) -> &File {
        &self.file
    }

    /// Flushes the part to disk, renames it over `path`, and flushes the
    /// directory, so the rename survives a power loss too.
    ///
    /// # Errors
    ///
    /// When the flush or the rename fails; `path` is then as it was.
    pub fn commit(mut self) -> io::Result<()> {
        self.file.sync_all()?;
        fs::rename(&self.part, &self.path)?;
        self.done = true;
        sync_dir(&self.path)
    }

    /// As [`AtomicFile::commit`], but leaves a file already at `path`
    /// alone: `false` when there was one by then (the part is removed),
    /// for a file that is written once and then the operator's.
    ///
    /// # Errors
    ///
    /// When the flush or the link fails.
    pub fn commit_new(mut self) -> io::Result<bool> {
        self.file.sync_all()?;
        match fs::hard_link(&self.part, &self.path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
            Err(err) => return Err(err),
        }
        self.done = true;
        fs::remove_file(&self.part)?;
        sync_dir(&self.path)?;
        Ok(true)
    }
}

impl Drop for AtomicFile {
    fn drop(&mut self) {
        if !self.done {
            let _ = fs::remove_file(&self.part);
        }
    }
}

/// Flushes the directory `path` is in, so a rename or a link in it is on
/// disk.
fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Writes `contents` to `path` through an [`AtomicFile`].
///
/// # Errors
///
/// As [`AtomicFile::create`] and [`AtomicFile::commit`].
pub fn write(path: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let mut file = AtomicFile::create(path)?;
    file.file.write_all(contents.as_ref())?;
    file.commit()
}

/// [`write()`], off the async runtime: a flush to disk blocks.
///
/// # Errors
///
/// As [`write()`]; [`io::ErrorKind::Interrupted`] when the blocking task
/// stops.
pub async fn write_async(path: PathBuf, contents: Vec<u8>) -> io::Result<()> {
    tokio::task::spawn_blocking(move || write(&path, contents))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::Interrupted, "a file write stopped"))?
}

/// Commits `file` off the async runtime: a part of gigabytes takes a while
/// to flush.
///
/// # Errors
///
/// As [`AtomicFile::commit`]; [`io::ErrorKind::Interrupted`] when the
/// blocking task stops.
pub async fn commit_async(file: AtomicFile) -> io::Result<()> {
    tokio::task::spawn_blocking(move || file.commit())
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::Interrupted, "a file write stopped"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
        result.unwrap_or_else(|err| panic!("{err}"))
    }

    #[test]
    fn a_write_replaces_the_file_whole_and_leaves_no_part() {
        let dir = ok(tempfile::tempdir());
        let path = dir.path().join("deep").join("a.geojson");
        ok(write(&path, "old"));
        ok(write(&path, "new"));
        assert_eq!(ok(fs::read_to_string(&path)), "new");
        assert!(!part(&path).exists());
    }

    #[test]
    fn a_write_dropped_uncommitted_leaves_the_file_as_it_was() {
        let dir = ok(tempfile::tempdir());
        let path = dir.path().join("FR.osm.pbf");
        ok(write(&path, "whole"));
        let mut file = ok(AtomicFile::create(&path));
        ok(file.file.write_all(b"cut sho"));
        drop(file);
        assert_eq!(ok(fs::read_to_string(&path)), "whole");
        assert!(!part(&path).exists());
    }

    #[test]
    fn a_part_a_crash_left_is_replaced_by_the_next_write() {
        let dir = ok(tempfile::tempdir());
        let path = dir.path().join("FR.osm.pbf");
        ok(fs::write(part(&path), "a crash's leftover, much longer"));
        ok(write(&path, "whole"));
        assert_eq!(ok(fs::read_to_string(&path)), "whole");
        assert!(!part(&path).exists());
    }

    #[test]
    fn commit_new_leaves_a_file_there_alone() {
        let dir = ok(tempfile::tempdir());
        let path = dir.path().join("service.toml");
        let mut first = ok(AtomicFile::create(&path));
        ok(first.file.write_all(b"first"));
        assert!(ok(first.commit_new()));
        let mut second = ok(AtomicFile::create(&path));
        ok(second.file.write_all(b"second"));
        assert!(!ok(second.commit_new()));
        assert_eq!(ok(fs::read_to_string(&path)), "first");
        assert!(!part(&path).exists());
    }

    #[test]
    fn the_part_sits_beside_the_file_under_its_whole_name() {
        assert_eq!(
            part(Path::new("/x/extracts/FR.osm.pbf")),
            Path::new("/x/extracts/FR.osm.pbf.part")
        );
    }
}
