//! The history of a project folder (plan 3.26 PR 4): the folded lines of the operation
//! journal, kept in `history/`, which is committed to git. A segment holds the lines of one
//! client, editing session and day (UTC), `history/<client>/<YYYY-MM-DD>-<session>.jsonl`,
//! and is appended only by that session ([`keep`]), so two branches never append to the same
//! file and their merge never conflicts. The runs of the command line are no editing session
//! of their own: the runs of one client append to one segment per day and branch
//! ([`run_session`], [`record_run`]).
//!
//! The first line of a segment is its header: the segments of the same client it follows,
//! each with the length of what it held then (whole lines) and the BLAKE3 hash of those
//! bytes. A new segment follows the segments of its client that have lines no other segment
//! follows (one, several after a merge of branches), so the segments form a graph, as
//! commits do, and a segment that is missing or changed is found ([`check`]); the newest
//! segment of a branch is covered once a later one follows it. The lines are those of the
//! journal (`engine::journal::Line`), with the writer's sequence number and the session:
//! [`ordered`] rebuilds the order of the lines of all clients. `.gitattributes` turns off
//! the conversion of line ends for `history/**` and `*.jsonl`, which would break the hashes.
//! shortcut: a new segment reads the headers of all segments of its client; a record of the
//! heads in `journal/` when that is seen to cost (plan 3.26 PR 6)

use super::journal;
use crate::engine::journal::Line;
use crate::engine::Txn;
use crate::fsys::FileSystem;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};

/// The folder of the history in a project folder.
pub const DIR: &str = "history";
/// The version of the header of a segment (`history`).
pub const VERSION: u32 = 1;
/// The session of the runs of the command line without a branch of git ([`run_session`]).
pub const RUN_SESSION: &str = "cli";

/// The first line of a segment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Header {
    history: u32,
    follows: Vec<Follow>,
}

/// A segment a segment follows: its name in the folder of the client, the length of what it
/// held then (whole lines, the header included) and the BLAKE3 hash of those bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Follow {
    pub segment: String,
    pub bytes: u64,
    pub blake3: String,
}

/// A segment of the history as read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Segment {
    /// The client, the name of its folder.
    pub client: String,
    /// The name of the file in the folder of the client.
    pub name: String,
    pub follows: Vec<Follow>,
    pub lines: Vec<Line>,
    /// The end of each line in the file (after its newline), for the lengths of [`Follow`].
    ends: Vec<u64>,
    /// The first line that cannot be read (from 1, the header is line 1), before a torn last line.
    pub error: Option<(usize, String)>,
}

/// What [`check`] finds wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Broken {
    /// `by` follows `segment`, which is not there (`client/name`).
    Missing { segment: String, by: String },
    /// `by` follows `segment`, which no longer holds what it held then.
    Changed { segment: String, by: String },
    /// The first line of `segment` is no header.
    Header { segment: String },
    /// Line `line` of `segment` cannot be read.
    Line { segment: String, line: usize, message: String },
}

/// The path of the segment of `client`, `date` and `session` in the project folder.
pub fn segment_path(client: &str, date: &str, session: &str) -> String {
    format!("{DIR}/{}/{}-{}.{}", part(client), part(date), part(session), journal::SEGMENT_EXT)
}

/// A name a path can hold: letters, digits, `-`, `_` and `.` (not leading); others become `_`.
fn part(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' }).collect();
    match safe.trim_start_matches('.') {
        "" => "_".to_string(),
        s => s.to_string(),
    }
}

/// Appends the folded `lines` to the segments of their client, session and day, in the
/// order of their numbers; a line at or below the highest number its segment holds is there
/// already (a fold repeated after a crash) and is left out. A new segment gets its header
/// first ([`Header`]). Each segment written is flushed to the disk. Returns how many lines
/// were added; on an error some segments may be written, and a repeat adds the rest.
pub fn keep(fs: &dyn FileSystem, project_dir: &Path, lines: &[Line]) -> io::Result<usize> {
    let mut by_segment: BTreeMap<String, Vec<&Line>> = BTreeMap::new();
    for line in lines {
        by_segment.entry(segment_path(&line.client, line.date(), &line.session)).or_default().push(line);
    }
    let mut added = 0;
    for (rel, mut lines) in by_segment {
        lines.sort_by_key(|l| l.seq);
        lines.dedup_by_key(|l| l.seq);
        added += append(fs, project_dir, &rel, &lines)?;
    }
    Ok(added)
}

/// Appends `lines` (in order) to the segment `rel`, made with its header when missing.
fn append(fs: &dyn FileSystem, project_dir: &Path, rel: &str, lines: &[&Line]) -> io::Result<usize> {
    let path = project_dir.join(rel);
    let folder = path.parent().expect("a segment is in a folder").to_path_buf();
    let old = match fs.read(&path) {
        Ok(old) => Some(old),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    // A last line without its newline is from a crash: cut, so that the next line starts a line.
    let whole = old.as_deref().map(|b| &b[..complete_len(b)]).filter(|b| !b.is_empty());
    let after = whole.map_or(0, crate::engine::journal::max_seq);
    let fresh: Vec<&&Line> = lines.iter().filter(|l| l.seq > after).collect();
    if fresh.is_empty() {
        return Ok(0);
    }
    let mut text = String::new();
    for line in &fresh {
        text.push_str(&line.encode().map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?);
    }
    match whole {
        Some(whole) if Some(whole.len()) == old.as_ref().map(Vec::len) => fs.append(&path, text.as_bytes())?,
        Some(whole) => fs.write_atomic(&path, &[whole, text.as_bytes()].concat())?,
        None => {
            fs.create_dir_all(&folder)?;
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let header = Header { history: VERSION, follows: heads(fs, &folder, &name) };
            let header = serde_json::to_string(&header).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))? + "\n";
            fs.write_atomic(&path, (header + &text).as_bytes())?;
            flush_folder(fs, &folder);
            flush_folder(fs, &project_dir.join(DIR));
        }
    }
    fs.flush(&path)?;
    Ok(fresh.len())
}

fn flush_folder(fs: &dyn FileSystem, folder: &Path) {
    let _ = fs.flush(folder);
}

/// The length of the whole lines of `bytes`.
fn complete_len(bytes: &[u8]) -> usize {
    bytes.iter().rposition(|b| *b == b'\n').map_or(0, |n| n + 1)
}

/// The segments of the folder of a client that have lines no other segment follows, but
/// `name`: what a new segment `name` follows.
fn heads(fs: &dyn FileSystem, folder: &Path, name: &str) -> Vec<Follow> {
    let files: Vec<(String, Vec<u8>)> = segment_files(fs, folder).into_iter().filter(|(n, _)| n != name).filter_map(|(n, b)| Some((n, b.ok()?))).collect();
    let mut covered: HashMap<String, u64> = HashMap::new();
    for (_, bytes) in &files {
        for follow in header_of(bytes).map(|h| h.follows).unwrap_or_default() {
            let at = covered.entry(follow.segment).or_default();
            *at = (*at).max(follow.bytes);
        }
    }
    files
        .iter()
        .filter_map(|(n, bytes)| {
            let whole = &bytes[..complete_len(bytes)];
            (whole.len() as u64 > covered.get(n).copied().unwrap_or(0)).then(|| Follow { segment: n.clone(), bytes: whole.len() as u64, blake3: blake3::hash(whole).to_hex().to_string() })
        })
        .collect()
}

/// The header of a segment: its first line.
fn header_of(bytes: &[u8]) -> Option<Header> {
    let first = bytes.split(|b| *b == b'\n').next()?;
    serde_json::from_slice::<Header>(first.strip_suffix(b"\r").unwrap_or(first)).ok().filter(|h| h.history >= 1)
}

/// The segment files of a folder by name, sorted, each with its bytes or the error of reading it.
fn segment_files(fs: &dyn FileSystem, folder: &Path) -> Vec<(String, io::Result<Vec<u8>>)> {
    let mut files: Vec<(String, io::Result<Vec<u8>>)> = fs
        .list(folder)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| !e.stat.is_dir && Path::new(&e.name).extension().is_some_and(|x| x == journal::SEGMENT_EXT))
        .map(|e| (e.name, fs.read(&e.path)))
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// The segments of the history of `project_dir`, by client and name; none without a history.
/// A segment that cannot be read is left out ([`check`] names it as missing where one follows it).
pub fn read(fs: &dyn FileSystem, project_dir: &Path) -> Vec<Segment> {
    let mut clients: Vec<String> = fs.list(&project_dir.join(DIR)).unwrap_or_default().into_iter().filter(|e| e.stat.is_dir).map(|e| e.name).collect();
    clients.sort_by_cached_key(|c| (c.parse::<u64>().unwrap_or(u64::MAX), c.clone()));
    let mut out = Vec::new();
    for client in clients {
        for (name, bytes) in segment_files(fs, &project_dir.join(DIR).join(&client)) {
            if let Ok(bytes) = bytes {
                out.push(parse(&client, &name, &bytes));
            }
        }
    }
    out
}

/// A segment of its bytes.
fn parse(client: &str, name: &str, bytes: &[u8]) -> Segment {
    let mut segment = Segment { client: client.to_string(), name: name.to_string(), ..Segment::default() };
    let done = complete_len(bytes);
    let mut start = 0;
    for (n, piece) in bytes[..done].split_inclusive(|b| *b == b'\n').enumerate() {
        let end = start + piece.len();
        let text = piece.strip_suffix(b"\n").unwrap_or(piece);
        let text = text.strip_suffix(b"\r").unwrap_or(text);
        if n == 0 {
            match header_of(piece) {
                Some(header) => segment.follows = header.follows,
                None => segment.error = Some((1, "no header".to_string())),
            }
        } else if !text.iter().all(u8::is_ascii_whitespace) {
            match serde_json::from_slice::<Line>(text) {
                Ok(line) => {
                    segment.lines.push(line);
                    segment.ends.push(end as u64);
                }
                Err(e) => {
                    segment.error.get_or_insert((n + 1, e.to_string()));
                }
            }
        }
        start = end;
    }
    segment
}

impl Segment {
    /// `client/name`.
    pub fn id(&self) -> String {
        format!("{}/{}", self.client, self.name)
    }

    /// How many lines end within the first `bytes` bytes.
    fn lines_within(&self, bytes: u64) -> usize {
        self.ends.partition_point(|&end| end <= bytes)
    }
}

/// What is wrong with the history of `project_dir`: segments that are missing or were
/// changed after another followed them, headers and lines that cannot be read. Empty for a
/// sound history (or none).
pub fn check(fs: &dyn FileSystem, project_dir: &Path) -> Vec<Broken> {
    let mut broken = Vec::new();
    let mut clients: Vec<String> = fs.list(&project_dir.join(DIR)).unwrap_or_default().into_iter().filter(|e| e.stat.is_dir).map(|e| e.name).collect();
    clients.sort();
    for client in clients {
        let folder = project_dir.join(DIR).join(&client);
        let files: BTreeMap<String, io::Result<Vec<u8>>> = segment_files(fs, &folder).into_iter().collect();
        for (name, bytes) in &files {
            let id = format!("{client}/{name}");
            let Ok(bytes) = bytes else { continue };
            let segment = parse(&client, name, bytes);
            match segment.error {
                Some((1, _)) => broken.push(Broken::Header { segment: id.clone() }),
                Some((line, message)) => broken.push(Broken::Line { segment: id.clone(), line, message }),
                None => {}
            }
            for follow in &segment.follows {
                let followed = format!("{client}/{}", follow.segment);
                let held = files.get(&follow.segment).and_then(|b| b.as_ref().ok());
                match held {
                    None => broken.push(Broken::Missing { segment: followed, by: id.clone() }),
                    Some(other) => {
                        let prefix = usize::try_from(follow.bytes).ok().and_then(|n| other.get(..n));
                        if prefix.is_none_or(|p| blake3::hash(p).to_hex().as_str() != follow.blake3) {
                            broken.push(Broken::Changed { segment: followed, by: id.clone() });
                        }
                    }
                }
            }
        }
    }
    broken
}

/// The lines of `segments` in the order they were made: a segment's lines after the lines of
/// the segments it follows that it saw, and lines of segments that do not follow each other
/// (two clients, two branches) in the order of their numbers. One writer gives all clients of
/// a session their numbers, so their lines come in the order the writer took them.
pub fn ordered(segments: &[Segment]) -> Vec<&Line> {
    let index: HashMap<(&str, &str), usize> = segments.iter().enumerate().map(|(i, s)| ((s.client.as_str(), s.name.as_str()), i)).collect();
    // Per segment: the segments it follows and how many of their lines it saw.
    let needs: Vec<Vec<(usize, usize)>> = segments
        .iter()
        .map(|s| s.follows.iter().filter_map(|f| index.get(&(s.client.as_str(), f.segment.as_str())).map(|&i| (i, segments[i].lines_within(f.bytes)))).collect())
        .collect();
    let mut next = vec![0usize; segments.len()];
    let total: usize = segments.iter().map(|s| s.lines.len()).sum();
    let mut out = Vec::with_capacity(total);
    while out.len() < total {
        let open = |i: &usize| next[*i] < segments[*i].lines.len();
        let key = |i: &usize| {
            let line = &segments[*i].lines[next[*i]];
            (line.seq, segments[*i].client.as_str(), segments[*i].name.as_str())
        };
        let ready = (0..segments.len()).filter(open).filter(|&i| needs[i].iter().all(|&(j, seen)| next[j] >= seen.min(segments[j].lines.len()))).min_by_key(key);
        // A cycle (never written so): the lowest number goes on.
        let Some(i) = ready.or_else(|| (0..segments.len()).filter(open).min_by_key(key)) else { break };
        out.push(&segments[i].lines[next[i]]);
        next[i] += 1;
    }
    out
}

/// The session of the runs of the command line in a project folder on the branch of git it
/// is checked out on: `cli`, or `cli-<branch>` (a branch whose name a path cannot hold gets a
/// part of its hash, so that two branches never share a segment).
pub fn run_session(branch: Option<&str>) -> String {
    match branch {
        None => RUN_SESSION.to_string(),
        Some(branch) => {
            let safe = part(branch);
            match safe == branch {
                true => format!("{RUN_SESSION}-{safe}"),
                false => format!("{RUN_SESSION}-{safe}-{}", &blake3::hash(branch.as_bytes()).to_hex()[..8]),
            }
        }
    }
}

/// The branch of git the folder `dir` is checked out on: the `HEAD` of the repository of the
/// nearest folder above with a `.git` (a folder, or a file naming it, as a worktree has);
/// none outside a repository or with a detached `HEAD`.
pub fn git_branch(fs: &dyn FileSystem, dir: &Path) -> Option<String> {
    let mut at = Some(dir);
    while let Some(folder) = at {
        let git = folder.join(".git");
        if let Ok(stat) = fs.stat(&git) {
            let git_dir = match stat.is_dir {
                true => git,
                false => {
                    let text = String::from_utf8(fs.read(&git).ok()?).ok()?;
                    let named = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
                    if named.is_absolute() { named } else { folder.join(named) }
                }
            };
            let head = String::from_utf8(fs.read(&git_dir.join("HEAD")).ok()?).ok()?;
            return head.trim().strip_prefix("ref:")?.trim().strip_prefix("refs/heads/").map(str::to_string);
        }
        at = folder.parent();
    }
    None
}

/// Keeps the transactions `txns` of a run of the command line, written to the files of
/// `project_dir` already, in the run's segment of today (`session` of [`run_session`]):
/// numbered after the journal and that segment. A run keeps no journal, so with no line of
/// the journal waiting to be folded the number is recorded as folded (`journal/seq.json`),
/// and a later writer goes on after it. Returns how many lines were added.
/// shortcut: an editor that has the folder open counts on its own (plan 3.26 PR 5)
pub fn record_run(fs: &dyn FileSystem, project_dir: &Path, client: u16, session: &str, txns: &[Txn], now_ms: u64) -> io::Result<usize> {
    if txns.is_empty() {
        return Ok(0);
    }
    let folded = journal::folded_seq(fs, project_dir)?;
    let last = journal::last_seq(fs, project_dir)?;
    let today = crate::engine::journal::utc_time(now_ms);
    let rel = segment_path(&client.to_string(), &today[..10], session);
    let before = fs.read(&project_dir.join(&rel)).map_or(0, |b| crate::engine::journal::max_seq(&b));
    let start = last.max(before);
    let lines: Vec<Line> = txns.iter().enumerate().map(|(i, txn)| Line::at(start + 1 + i as u64, client, session, txn, now_ms)).collect();
    let added = keep(fs, project_dir, &lines)?;
    if folded == last {
        journal::write_seq(fs, project_dir, start + txns.len() as u64)?;
    }
    Ok(added)
}

#[cfg(test)]
mod tests;
