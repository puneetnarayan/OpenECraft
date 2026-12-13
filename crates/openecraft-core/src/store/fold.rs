//! The save journal of a project folder (plan 3.26 PR 2): the files of one fold, or of one
//! commit, take their places as one step. Each new file is written beside its place
//! (`<file>.tmp`) and flushed to the disk; then a journal, [`JOURNAL`], names them and is
//! flushed; then they are renamed into place, the files to remove are removed, the folders
//! are flushed and the journal goes. A crash before the journal leaves the folder as it was
//! (the temporary files are no part of the project); after it, the next open finishes the
//! step ([`recover`]). A rename or a removal that another program refuses for a moment (a
//! virus scanner, a search indexer, a sync client) is tried again with a growing wait
//! ([`Retry`]). Folder flushes are as good as the file system offers
//! ([`fsys::flush_unsupported`]); Windows cannot flush a folder.

use crate::fsys::{self, FileSystem};
use crate::parallel::par_map;
use openecraft_i18n::{io_error, tr_fmt};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The folder of the files of a save in progress in a project folder (no part of the project).
pub const DIR: &str = ".save";
/// The journal of a step, in [`DIR`].
pub const JOURNAL: &str = ".save/fold.json";
/// The suffix of a file written beside its place.
const TMP: &str = ".tmp";

/// How often a rename or a removal refused by another program is tried, and the first wait,
/// doubled after every try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retry {
    pub tries: u32,
    pub first: Duration,
}

impl Default for Retry {
    /// 6 tries, 20 ms to 320 ms apart: about 0.6 s in all.
    fn default() -> Retry {
        Retry { tries: 6, first: Duration::from_millis(20) }
    }
}

impl Retry {
    /// Runs `f` until it succeeds, fails with another error than a file held by another
    /// program, or the tries are used up.
    fn run(&self, mut f: impl FnMut() -> io::Result<()>) -> io::Result<()> {
        let mut wait = self.first;
        for _ in 1..self.tries.max(1) {
            match f() {
                Err(e) if super::journal::held(&e) => {
                    std::thread::sleep(wait);
                    wait = wait.saturating_mul(2);
                }
                done => return done,
            }
        }
        f()
    }
}

/// What [`JOURNAL`] holds: the files written beside their places and the files to remove,
/// by their paths in the project folder, in the order the step takes.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Entry {
    write: Vec<String>,
    remove: Vec<String>,
}

/// Writes `writes` and removes `removes` (paths in the project folder `dir`, `/` separated)
/// as one step, in their order: all of it happens, also after a crash, or nothing. A
/// file is written to the target of a link that has its path. A step of one file needs no
/// journal: its rename is one step.
pub fn apply(fs: &dyn FileSystem, dir: &Path, writes: &[(String, Vec<u8>)], removes: &[String], retry: &Retry) -> Result<(), String> {
    if writes.is_empty() && removes.is_empty() {
        return Ok(());
    }
    let paths: Vec<PathBuf> = writes.iter().map(|(rel, _)| fsys::written_path(fs, &dir.join(rel))).collect();
    for folder in paths.iter().filter_map(|p| p.parent()).collect::<BTreeSet<_>>() {
        fs.create_dir_all(folder).map_err(|e| cannot_write(folder, &e))?;
    }
    // Beside their places and on the disk first: the project stays as it was until all are.
    let staged: Vec<(&PathBuf, &Vec<u8>)> = paths.iter().zip(writes.iter().map(|(_, content)| content)).collect();
    let written = par_map(&staged, |(path, content)| {
        let tmp = tmp_path(path);
        fs.write(&tmp, content).and_then(|()| fs.flush(&tmp)).map_err(|e| cannot_write(path, &e))
    });
    if let Some(error) = written.into_iter().find_map(Result::err) {
        for path in &paths {
            let _ = fs.remove_file(&tmp_path(path));
        }
        return Err(error);
    }
    let journal = (writes.len() + removes.len() > 1).then(|| dir.join(JOURNAL));
    if let Some(path) = &journal {
        let entry = Entry { write: writes.iter().map(|(rel, _)| rel.clone()).collect(), remove: removes.to_vec() };
        let json = serde_json::to_vec(&entry).map_err(|e| e.to_string())?;
        write_durable(fs, path, &json).map_err(|e| cannot_write(path, &e))?;
    }
    place(fs, dir, writes.iter().map(|(rel, _)| rel.as_str()), removes, retry)?;
    if let Some(path) = &journal {
        fs.remove_file(path).map_err(|e| cannot_write(path, &e))?;
        flush_folder(fs, &dir.join(DIR));
    }
    Ok(())
}

/// Finishes a step a crash stopped after its journal was written; returns whether there was
/// one. A journal that cannot be read was not finished: its step never began, the journal
/// goes. Only paths inside the folder are touched, whatever it names ([`confined`]).
pub fn recover(fs: &dyn FileSystem, dir: &Path, retry: &Retry) -> Result<bool, String> {
    let path = dir.join(JOURNAL);
    let bytes = match fs.read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(tr_fmt!("Cannot read {}: {}", path.display(), io_error(&e))),
    };
    if let Ok(entry) = serde_json::from_slice::<Entry>(&bytes) {
        if entry.write.iter().chain(&entry.remove).all(|rel| confined(rel)) {
            place(fs, dir, entry.write.iter().map(String::as_str), &entry.remove, retry)?;
        }
    }
    fs.remove_file(&path).map_err(|e| cannot_write(&path, &e))?;
    flush_folder(fs, &dir.join(DIR));
    Ok(true)
}

/// Renames the written files into place and removes the others, then flushes their folders
/// (the second part of a step; it may be repeated).
fn place<'a>(fs: &dyn FileSystem, dir: &Path, writes: impl Iterator<Item = &'a str>, removes: &[String], retry: &Retry) -> Result<(), String> {
    let mut folders = BTreeSet::new();
    for rel in writes {
        let path = fsys::written_path(fs, &dir.join(rel));
        let tmp = tmp_path(&path);
        match retry.run(|| fs.rename(&tmp, &path)) {
            // Moved before a crash.
            Err(e) if e.kind() == io::ErrorKind::NotFound && fs.exists(&path) => {}
            done => done.map_err(|e| cannot_write(&path, &e))?,
        }
        folders.extend(path.parent().map(Path::to_path_buf));
    }
    for rel in removes {
        let path = dir.join(rel);
        match retry.run(|| fs.remove_file(&path)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(cannot_write(&path, &e)),
            _ => {}
        }
        folders.extend(path.parent().map(Path::to_path_buf));
    }
    for folder in folders {
        flush_folder(fs, &folder);
    }
    Ok(())
}

/// Writes `path` beside its place, flushes it, renames it into place and flushes its folder.
fn write_durable(fs: &dyn FileSystem, path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs.create_dir_all(parent)?;
    }
    let tmp = tmp_path(path);
    fs.write(&tmp, content)?;
    fs.flush(&tmp)?;
    fs.rename(&tmp, path)?;
    if let Some(parent) = path.parent() {
        flush_folder(fs, parent);
    }
    Ok(())
}

/// Flushes a folder as far as the file system can; a failure costs only the durability of
/// the names in it against a power cut, never the step.
fn flush_folder(fs: &dyn FileSystem, folder: &Path) {
    let _ = fs.flush(folder);
}

/// A relative path inside the project folder: no root, no drive, no `.` or `..`.
fn confined(rel: &str) -> bool {
    !rel.is_empty() && rel.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', ':']))
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(TMP);
    tmp.into()
}

fn cannot_write(path: &Path, e: &io::Error) -> String {
    tr_fmt!("Cannot write {}: {}", path.display(), io_error(e))
}

#[cfg(test)]
mod tests;
