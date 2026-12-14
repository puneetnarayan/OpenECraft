//! Revision lines of the library items (roadmap 3.13 PR 2, `docs/roadmap/plans/3-13-library-hashes.md`):
//! a save or commit of a project folder that adds, changes, renames or removes library item
//! files appends one line to the folder's `history/`, in the line form of the operation
//! journal's history (plan 3.26), each entry with the item's ID, key, new hash
//! (`storage::library::item_hash`, null for a removal) and the hash it replaced (`prev`).
//! The item files stay as they are.
//!
//! A line goes to the segment `history/<client>/<date>-<copy>-<session>.jsonl` (the date in
//! UTC): `copy` is a random name of the working copy, kept in the computer's record by
//! project ID and folder ([`working_copy::Computer::copies`]) with the sequence number of its
//! last line, so that no two working copies write the same file and git merges of `history/`
//! never conflict. The editor's session is a random name per open; the command line and MCP
//! use `cli-<branch>`, so that their runs of one day and branch share one segment. The branch
//! is read from the git `HEAD` at every write: a program that stays open across a `git switch`
//! writes the lines after it to the segment of the new branch (the editor to a new session
//! name), so that no segment file is written on two branches. A reftable repository keeps no
//! branch in its `HEAD` file: its lines go to `cli` as outside git. Before the first line of a
//! [`Writer`] the number is raised to the highest one of the working copy's newest segments: a
//! record lost or set back never gives a number twice.
//!
//! A line is appended under the lock file [`LOCK`] (not in git). A lock held longer than
//! [`Writer::wait`] is waited for no longer: the line stays in memory and goes with the next
//! save, which tries the lock once without waiting while lines are pending, or when the writer
//! is closed. A save that fails after writing item files keeps their line pending the same
//! way. A lock file older than [`STALE`] was left by a killed program: it is taken over and
//! reported once ([`Writer::take_notes`], shown by the front ends with their other notes), as
//! are the lines given up when the writer closes. A line that cannot be written never fails the
//! save.
//! shortcut: a writer of its own until the operation journal writes the history (plan 3.26 PR 4 takes the entries over)

use crate::engine::journal::utc_time;
use crate::engine::Origin;
use crate::fsys::{self, FileSystem, Fs, Lock};
use crate::storage::library::{self, Item};
use crate::working_copy::{self, Computer, CopyRecord};
use openecraft_i18n::tr_fmt;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

/// The folder of the history in a project folder.
pub const DIR: &str = "history";
/// The lock file held while a line is written, in the folder of the journal (not in git).
pub const LOCK: &str = "journal/history.lock";
/// The version of the line form (`v`).
pub const VERSION: u32 = 1;
/// How long a lock held by another writer is waited for.
pub const WAIT: Duration = Duration::from_secs(2);
/// The age after which a lock file counts as left by a killed program.
pub const STALE: Duration = Duration::from_secs(30);
/// The pause between two tries of a held lock.
const STEP: Duration = Duration::from_millis(20);

/// One line of a segment: the library items one save or commit changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub v: u32,
    /// The working copy that wrote the line (8 hex digits).
    pub copy: String,
    /// The working copy's own number: (`copy`, `seq`) names the line across all copies.
    pub seq: u64,
    /// The client number of the working copy (`Project::client`).
    pub client: String,
    /// `<copy>-<session>`, the name of the segment after its date.
    pub session: String,
    /// UTC with milliseconds, `2026-12-07T14:05:09.120Z`.
    pub time: String,
    /// `editor`, `editor-agent` (the editor's assistant and MCP endpoint), `cli`, `mcp`.
    pub front_end: String,
    pub author: String,
    /// The command whose edit the save wrote (`save` when it has none).
    pub command: String,
    pub library: Vec<Entry>,
}

/// The revision of one item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub kind: String,
    pub id: String,
    pub key: String,
    /// The item's hash after the save; null when it was removed (a tombstone).
    pub hash: Option<String>,
    /// The hash of the item the save replaced or removed; empty for an item added.
    pub prev: Vec<String>,
}

/// The entries of the item files a save replaced (`old`) and wrote (`new`), matched by kind
/// and ID: an item added (`prev` empty), changed, renamed (the same ID under another key: one
/// entry) or removed (`hash` null). An item whose key and hash stayed makes none.
pub fn revisions(old: &[Item], new: &[Item]) -> Vec<Entry> {
    let by_id = |items: &[Item]| items.iter().map(|i| ((i.kind.clone(), i.id.clone()), i.clone())).collect::<BTreeMap<_, _>>();
    let (old, new) = (by_id(old), by_id(new));
    let ids: BTreeSet<&(String, String)> = old.keys().chain(new.keys()).collect();
    ids.into_iter()
        .filter_map(|id| match (old.get(id), new.get(id)) {
            (Some(o), Some(n)) if o.hash == n.hash && o.key == n.key => None,
            (o, Some(n)) => Some(Entry { kind: n.kind.clone(), id: n.id.clone(), key: n.key.clone(), hash: Some(n.hash.clone()), prev: o.map(|o| vec![o.hash.clone()]).unwrap_or_default() }),
            (Some(o), None) => Some(Entry { kind: o.kind.clone(), id: o.id.clone(), key: o.key.clone(), hash: None, prev: vec![o.hash.clone()] }),
            (None, None) => None,
        })
        .collect()
}

/// The library item files a save or commit wrote and removed, with what they held before.
#[derive(Debug, Default)]
pub(crate) struct Touched {
    /// Whether the files are looked at (a save with a writer).
    on: bool,
    old: Vec<Item>,
    new: Vec<Item>,
}

impl Touched {
    /// The files of a save; `on`: with a writer, else they are not looked at.
    pub(crate) fn new(on: bool) -> Touched {
        Touched { on, ..Touched::default() }
    }

    /// The file `rel` held `old` and holds `new` now (none: it was not there, it was removed).
    pub(crate) fn file(&mut self, rel: &str, old: Option<&[u8]>, new: Option<&[u8]>) {
        if !self.on {
            return;
        }
        self.old.extend(old.and_then(|o| library::item_of_file(rel, o)));
        self.new.extend(new.and_then(|n| library::item_of_file(rel, n)));
    }

    /// Whether the old content of the file `rel` is looked at: a library file of a save with a writer.
    pub(crate) fn wants(&self, rel: &str) -> bool {
        self.on && rel.strip_prefix(library::DIR).is_some_and(|rest| rest.starts_with('/'))
    }

    pub(crate) fn entries(&self) -> Vec<Entry> {
        revisions(&self.old, &self.new)
    }
}

/// What a writer has to tell the user once, translated where it is shown ([`Note::message`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// The lock file was left by a program that stopped and was taken over.
    LockTakenOver(PathBuf),
    /// Lines that could not be written when the writer was closed, given up.
    Dropped(usize),
}

impl Note {
    pub fn message(&self) -> String {
        match self {
            Note::LockTakenOver(path) => tr_fmt!("The lock {} was left by a program that stopped and was taken over", path.display()),
            Note::Dropped(n) => tr_fmt!("{} revision lines of library items could not be written to the history of the project folder and were given up", n),
        }
    }
}

/// How a writer names its segments after the working copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Name {
    /// An editing session: a name of its own per open.
    Session(String),
    /// The command line and MCP: `cli-<branch>` of the git work tree the folder is in
    /// (`cli-detached` for a detached head, `cli` outside git).
    Branch,
}

/// Where a writer keeps the working copy's ID and number.
#[derive(Clone, Debug)]
pub enum Record {
    /// The computer's record the app put in place (`working_copy::install`); without one, a
    /// record of this writer alone.
    Installed(Arc<Mutex<Computer>>),
    /// A record of the caller's (the tests: two folders, one computer).
    Shared(Arc<Mutex<Computer>>),
}

impl Record {
    fn get(&self, project: &str, place: &str) -> Option<CopyRecord> {
        let own = |c: &Arc<Mutex<Computer>>| c.lock().ok().and_then(|c| c.copy(project, place).cloned());
        match self {
            Record::Installed(own_record) => working_copy::with_installed(|i| i.copy(project, place)).unwrap_or_else(|| own(own_record)),
            Record::Shared(c) => own(c),
        }
    }

    fn put(&self, project: &str, place: &str, copy: &CopyRecord) {
        let own = |c: &Arc<Mutex<Computer>>| {
            if let Ok(mut c) = c.lock() {
                c.keep_copy(project, place, copy);
            }
        };
        match self {
            // A record that cannot be written costs nothing: the number is raised from the segments.
            Record::Installed(own_record) => {
                if working_copy::with_installed(|i| i.keep_copy(project, place, copy)).is_none() {
                    own(own_record);
                }
            }
            Record::Shared(c) => own(c),
        }
    }
}

/// The folder a writer writes into, found at its first line.
#[derive(Clone, Debug)]
struct Bound {
    project: String,
    /// The canonical folder path the record keys the working copy by.
    place: String,
    copy: String,
    /// `<copy>-<name>`.
    session: String,
    /// The branch of the work tree when the session name was given ([`branch_name`]).
    head: String,
    seq: u64,
}

/// The writer of the revision lines of one open project, kept by the session of a front end
/// and passed to its saves and commits (`ProjectFolderStore::commit_with`, `save_to`).
/// Opening another project makes a new one. Dropping it writes the lines still pending.
#[derive(Debug)]
pub struct Writer {
    /// The front end of the session: `Editor` or `Cli`.
    host: Origin,
    /// The front end the next line names ([`Writer::set_origin`]).
    pub front_end: String,
    pub author: String,
    /// The command the next line names.
    pub command: String,
    /// The client number of the working copy, the folder of its segments.
    pub client: u16,
    name: Name,
    record: Record,
    /// How long a lock held by another writer is waited for ([`WAIT`]).
    pub wait: Duration,
    /// The clock, milliseconds since 1970 (UTC): the time of a line and the age of a lock.
    pub now_ms: fn() -> u64,
    /// The folder of the pending lines: file system, folder, project ID.
    target: Option<(Fs, PathBuf, String)>,
    bound: Option<Bound>,
    pending: Vec<Line>,
    notes: Vec<Note>,
    dropped: usize,
}

impl Writer {
    /// A writer of the front end `host` (`Editor`, `Cli`) naming its segments by `name`,
    /// keeping the working copy in the computer's record, the author the login name.
    pub fn new(host: Origin, name: Name) -> Writer {
        Writer {
            host,
            front_end: origin_name(host).into(),
            author: login_name(),
            command: String::new(),
            client: 0,
            name,
            record: Record::Installed(Arc::default()),
            wait: WAIT,
            now_ms: crate::uuid::now_ms,
            target: None,
            bound: None,
            pending: Vec::new(),
            notes: Vec::new(),
            dropped: 0,
        }
    }

    /// The writer of an editing session of the editor: a session name of its own.
    pub fn editor() -> Writer {
        Writer::new(Origin::Editor, Name::Session(random_name()))
    }

    /// The writer of the command line and MCP: the segment of the day and branch.
    pub fn cli() -> Writer {
        Writer::new(Origin::Cli, Name::Branch)
    }

    /// Keeps the working copy in `record` instead of the computer's record.
    pub fn with_record(mut self, record: Arc<Mutex<Computer>>) -> Writer {
        self.record = Record::Shared(record);
        self
    }

    /// The next line names the edits of `origin`: through the editor's host (its assistant and
    /// MCP endpoint, `Mcp`) `editor-agent`, else the origin's name.
    pub fn set_origin(&mut self, origin: Origin) {
        self.front_end = match (self.host, origin) {
            (Origin::Editor, Origin::Mcp) => "editor-agent".into(),
            (Origin::Editor, _) => "editor".into(),
            (_, origin) => origin_name(origin).into(),
        };
    }

    /// The lines not written yet.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Lines given up when the writer was closed.
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    /// What to tell the user once: a lock taken over, lines given up.
    pub fn take_notes(&mut self) -> Vec<Note> {
        std::mem::take(&mut self.notes)
    }

    /// Puts `next` in place of this writer (another project opened): the lines still pending
    /// are written first, and what is still to be told goes on with `next`.
    pub fn replace(&mut self, next: Writer) {
        let mut old = std::mem::replace(self, next);
        old.close();
        self.notes.append(&mut old.notes);
    }

    /// The working copy's ID once the first line of the folder was written.
    pub fn copy(&self) -> Option<&str> {
        self.bound.as_ref().map(|b| b.copy.as_str())
    }

    /// Records `entries` of a save of the folder `dir` of the project `project` (its ID) as one
    /// line, and writes it with the lines still pending. A line that cannot be written stays
    /// pending; nothing fails the save.
    pub(crate) fn record(&mut self, fs: &Fs, dir: &Path, project: &str, entries: Vec<Entry>) {
        if entries.is_empty() && self.pending.is_empty() {
            return;
        }
        // Lines pending from before: the lock is tried once without waiting, so that a lock left
        // held does not hold up every save (the editor saves on its thread).
        let wait = if self.pending.is_empty() { self.wait } else { Duration::ZERO };
        self.hold(fs, dir, project, entries);
        self.write(fs, dir, project, wait);
    }

    /// Keeps `entries` as a line for the folder without writing it: a save that failed after
    /// writing item files. The next save with this writer, or its close, writes it.
    pub(crate) fn hold(&mut self, fs: &Fs, dir: &Path, project: &str, entries: Vec<Entry>) {
        // Another folder: the lines of the one before go there first.
        if self.target.as_ref().is_some_and(|(f, d, p)| f.id() != fs.id() || d != dir || p != project) {
            self.close();
            self.bound = None;
        }
        self.target = Some((fs.clone(), dir.to_path_buf(), project.to_string()));
        if !entries.is_empty() {
            let command = if self.command.is_empty() { "save".to_string() } else { self.command.clone() };
            let line = Line { v: VERSION, copy: String::new(), seq: 0, client: self.client.to_string(), session: String::new(), time: utc_time((self.now_ms)()), front_end: self.front_end.clone(), author: self.author.clone(), command, library: entries };
            self.pending.push(line);
        }
    }

    /// Writes the lines still pending into the folder of the last line; those that cannot be
    /// written are given up and counted ([`Writer::dropped`]).
    pub fn close(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        if let Some((fs, dir, project)) = self.target.clone() {
            self.write(&fs, &dir, &project, self.wait);
        }
        if !self.pending.is_empty() {
            self.dropped += self.pending.len();
            self.notes.push(Note::Dropped(self.pending.len()));
            self.pending.clear();
        }
    }

    fn write(&mut self, fs: &Fs, dir: &Path, project: &str, wait: Duration) {
        if self.pending.is_empty() {
            return;
        }
        let Some(_lock) = self.lock(fs, dir, wait) else { return };
        // The branch as it is now: a program open across a `git switch` follows it.
        let head = branch_name(&**fs, dir);
        let mut b = match self.bound.take() {
            Some(b) => b,
            None => self.bind(fs, dir, project, &head),
        };
        if b.head != head {
            let name = match &mut self.name {
                Name::Branch => head.clone(),
                // The session's segment stays on the branch it was written on: a new name.
                Name::Session(name) => {
                    *name = random_name();
                    name.clone()
                }
            };
            b.session = format!("{}-{name}", b.copy);
            b.head = head;
        }
        while let Some(line) = self.pending.first_mut() {
            if line.seq == 0 {
                let kept = self.record.get(&b.project, &b.place).filter(|c| c.id == b.copy).map_or(0, |c| c.seq);
                line.seq = b.seq.max(kept) + 1;
                line.copy = b.copy.clone();
                line.session = b.session.clone();
            }
            let Ok(json) = serde_json::to_string(&*line) else { break };
            let folder = dir.join(DIR).join(&line.client);
            let segment = folder.join(format!("{}-{}.jsonl", line.time.get(..10).unwrap_or_default(), line.session));
            if fs.create_dir_all(&folder).and_then(|()| fs.append(&segment, format!("{json}\n").as_bytes())).is_err() {
                // Not written: the next try draws number, copy and segment again, since another
                // writer of the copy may take this number meanwhile.
                (line.seq, line.copy, line.session) = (0, String::new(), String::new());
                break;
            }
            b.seq = b.seq.max(line.seq);
            self.record.put(&b.project, &b.place, &CopyRecord { id: b.copy.clone(), seq: b.seq });
            self.pending.remove(0);
        }
        self.bound = Some(b);
    }

    /// The working copy of the folder: its ID from the record (a new one drawn), its number
    /// raised to the highest of its segments; `head` the branch of its work tree now.
    fn bind(&self, fs: &Fs, dir: &Path, project: &str, head: &str) -> Bound {
        let place = fs.canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()).display().to_string();
        let kept = self.record.get(project, &place);
        let copy = kept.as_ref().map_or_else(random_name, |c| c.id.clone());
        let seq = kept.map_or(0, |c| c.seq).max(highest_seq(&**fs, dir, &copy));
        let name = match &self.name {
            Name::Session(name) => name.clone(),
            Name::Branch => head.to_string(),
        };
        let bound = Bound { project: project.into(), place, session: format!("{copy}-{name}"), head: head.to_string(), copy, seq };
        self.record.put(&bound.project, &bound.place, &CopyRecord { id: bound.copy.clone(), seq: bound.seq });
        bound
    }

    /// Takes the lock of the history, waiting up to `wait` for another writer (none: one try);
    /// a lock older than [`STALE`] is taken over and noted.
    fn lock(&mut self, fs: &Fs, dir: &Path, wait: Duration) -> Option<Lock> {
        let path = dir.join(LOCK);
        fs.create_dir_all(path.parent()?).ok()?;
        let tries = wait.as_millis() / STEP.as_millis();
        let (mut tried, mut taken_over) = (0, false);
        loop {
            match Lock::take(fs, &path, "history") {
                Ok(lock) => return Some(lock),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    let modified = fs.stat(&path).ok().and_then(|s| s.modified).and_then(|m| m.duration_since(UNIX_EPOCH).ok());
                    let age = modified.map(|m| (self.now_ms)().saturating_sub(u64::try_from(m.as_millis()).unwrap_or(u64::MAX)));
                    if !taken_over && age.is_some_and(|age| age > STALE.as_millis() as u64) {
                        taken_over = true;
                        if fs.remove_file(&path).is_ok() {
                            self.notes.push(Note::LockTakenOver(fsys::display_path(&path).into()));
                        }
                        continue;
                    }
                    if tried >= tries {
                        return None;
                    }
                    tried += 1;
                    std::thread::sleep(STEP);
                }
                Err(_) => return None,
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.close();
    }
}

/// The name of a front end in a line.
fn origin_name(origin: Origin) -> &'static str {
    match origin {
        Origin::Editor => "editor",
        Origin::Cli => "cli",
        Origin::Mcp => "mcp",
        Origin::Plugin => "plugin",
        Origin::Import => "import",
    }
}

/// The login name of the user (none in the browser).
fn login_name() -> String {
    std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default()
}

/// 8 random hex digits.
fn random_name() -> String {
    format!("{:08x}", crate::uuid::random() as u32)
}

/// The highest sequence number of the lines of the working copy `copy` in the segments of
/// `dir` it wrote: the last lines of its segments of the newest day (a segment is appended
/// to in the order of the numbers, which grow with the time).
fn highest_seq(fs: &dyn FileSystem, dir: &Path, copy: &str) -> u64 {
    let mine = format!("-{copy}-");
    let mut segments = Vec::new();
    for client in fs.list(&dir.join(DIR)).unwrap_or_default().into_iter().filter(|e| e.stat.is_dir) {
        segments.extend(fs.list(&client.path).unwrap_or_default().into_iter().filter(|e| !e.stat.is_dir && e.name.contains(&mine) && e.name.ends_with(".jsonl")));
    }
    let day = |name: &str| name.get(..10).unwrap_or_default().to_string();
    let Some(newest) = segments.iter().map(|e| day(&e.name)).max() else { return 0 };
    let mut highest = 0;
    for segment in segments.iter().filter(|e| day(&e.name) == newest) {
        let Ok(bytes) = fs.read(&segment.path) else { continue };
        #[derive(Deserialize)]
        struct Head {
            copy: String,
            seq: u64,
        }
        // The last line that reads (one cut off by a crash does not).
        let last = bytes.split(|b| *b == b'\n').rev().filter_map(|text| serde_json::from_slice::<Head>(text).ok()).find(|head| head.copy == copy);
        highest = highest.max(last.map_or(0, |head| head.seq));
    }
    highest
}

/// `cli-<branch>` of the git work tree `dir` is in: the branch of its `HEAD` (a `.git` file's
/// `gitdir:` followed, as in a worktree or submodule, also relative to it), `cli-detached` for
/// a detached head, `cli` outside git and in a reftable repository, whose `HEAD` file names no
/// branch (`refs/heads/.invalid`). Characters a file name cannot hold become `_`, a `/` `+`.
fn branch_name(fs: &dyn FileSystem, dir: &Path) -> String {
    // Without the verbatim prefix of Windows, under which a relative `gitdir:` (`..`) does not resolve.
    let plain = |path: &Path| fs.canonicalize(path).map(|c| PathBuf::from(fsys::display_path(&c)));
    let mut at = plain(dir).unwrap_or_else(|_| dir.to_path_buf());
    loop {
        let git = at.join(".git");
        if let Ok(stat) = fs.stat(&git) {
            let gitdir = if stat.is_dir {
                Some(git)
            } else {
                let text = fs.read(&git).ok().map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                text.lines().next().and_then(|l| l.strip_prefix("gitdir:")).map(|p| at.join(p.trim())).map(|g| plain(&g).unwrap_or(g))
            };
            let head = gitdir.and_then(|g| fs.read(&g.join("HEAD")).ok()).map(|h| String::from_utf8_lossy(&h).trim().to_string()).unwrap_or_default();
            return match head.strip_prefix("ref:").map(str::trim) {
                Some(reference) => {
                    let branch = reference.strip_prefix("refs/heads/").unwrap_or(reference);
                    if branch == ".invalid" {
                        return "cli".into();
                    }
                    let safe: String = branch.chars().map(|c| if c == '/' { '+' } else if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
                    format!("cli-{safe}")
                }
                None => "cli-detached".into(),
            };
        }
        if !at.pop() {
            return "cli".into();
        }
    }
}

#[cfg(test)]
mod tests;
