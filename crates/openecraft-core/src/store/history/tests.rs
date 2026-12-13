use super::*;
use crate::engine::object::{PropRef, Value};
use crate::engine::{ClientId, Op, Origin, TypedOp, PROJECT};
use crate::fsys::MemoryFs;
use std::process::Command;

/// The transaction that renames the page `page` to `name`.
fn txn(name: &str) -> Txn {
    let op = TypedOp::SetProp { object: 7, page: PROJECT, prop: PropRef::PageName, before: Value::Text(String::new()), after: Value::Text(name.into()) };
    Txn::new(ClientId(1), Origin::Editor, "rename_page", 0, vec![Op::Typed(op)])
}

/// Line `seq` of `client` in `session` on 2026-12-03 (`ms` after its midnight).
fn line(seq: u64, client: u16, session: &str, ms: u64) -> Line {
    Line::at(seq, client, session, &txn(&format!("P{seq}")), 1_796_256_000_000 + ms)
}

fn dir() -> &'static Path {
    Path::new("/plant")
}

#[test]
fn folded_lines_go_to_the_segment_of_their_client_session_and_day() {
    let fs = MemoryFs::default();
    let next_day = 86_400_000;
    let lines = [line(1, 12, "a1b2", 0), line(3, 14, "c3d4", 5), line(2, 12, "a1b2", 9), line(4, 12, "a1b2", next_day)];
    assert_eq!(keep(&fs, dir(), &lines).unwrap(), 4);
    let segments = read(&fs, dir());
    let names: Vec<String> = segments.iter().map(Segment::id).collect();
    assert_eq!(names, ["12/2026-12-03-a1b2.jsonl", "12/2026-12-04-a1b2.jsonl", "14/2026-12-03-c3d4.jsonl"]);
    assert_eq!(segments[0].lines.iter().map(|l| l.seq).collect::<Vec<_>>(), [1, 2], "in the order of their numbers");
    // The day after follows the day before; another client starts a chain of its own.
    assert_eq!(segments[1].follows.iter().map(|f| f.segment.as_str()).collect::<Vec<_>>(), ["2026-12-03-a1b2.jsonl"]);
    assert!(segments[0].follows.is_empty() && segments[2].follows.is_empty());
    // A fold repeated after a crash adds nothing twice.
    assert_eq!(keep(&fs, dir(), &lines).unwrap(), 0);
    assert_eq!(keep(&fs, dir(), &[line(5, 12, "a1b2", next_day + 1)]).unwrap(), 1);
    assert_eq!(read(&fs, dir())[1].lines.len(), 2);
    assert!(check(&fs, dir()).is_empty(), "{:?}", check(&fs, dir()));
}

#[test]
fn a_torn_last_line_is_cut_before_the_next_lines() {
    let fs = MemoryFs::default();
    keep(&fs, dir(), &[line(1, 12, "a1b2", 0)]).unwrap();
    let path = dir().join(segment_path("12", "2026-12-03", "a1b2"));
    fs.append(&path, b"{\"v\":1,\"seq\":2,").unwrap();
    assert_eq!(keep(&fs, dir(), &[line(2, 12, "a1b2", 1)]).unwrap(), 1);
    let segment = &read(&fs, dir())[0];
    assert_eq!((segment.lines.len(), &segment.error), (2, &None));
}

#[test]
fn a_changed_or_missing_segment_fails_the_chain() {
    let fs = MemoryFs::default();
    keep(&fs, dir(), &[line(1, 12, "a1b2", 0)]).unwrap();
    keep(&fs, dir(), &[line(2, 12, "e5f6", 1)]).unwrap();
    keep(&fs, dir(), &[line(3, 12, "0a0b", 2)]).unwrap();
    assert!(check(&fs, dir()).is_empty());
    let first = dir().join(segment_path("12", "2026-12-03", "a1b2"));
    let original = fs.read(&first).unwrap();
    // Appending to a followed segment keeps the chain (the follower hashed what it saw) …
    keep(&fs, dir(), &[line(4, 12, "a1b2", 3)]).unwrap();
    assert!(check(&fs, dir()).is_empty());
    // … a changed line does not, nor line ends converted by git.
    let changed = String::from_utf8(original.clone()).unwrap().replace("P1", "P9");
    fs.write(&first, changed.as_bytes()).unwrap();
    let by = "12/2026-12-03-e5f6.jsonl".to_string();
    assert_eq!(check(&fs, dir()), [Broken::Changed { segment: "12/2026-12-03-a1b2.jsonl".into(), by: by.clone() }]);
    let crlf = String::from_utf8(original).unwrap().replace('\n', "\r\n");
    fs.write(&first, crlf.as_bytes()).unwrap();
    assert_eq!(check(&fs, dir()).len(), 1);
    fs.remove_file(&first).unwrap();
    assert_eq!(check(&fs, dir()), [Broken::Missing { segment: "12/2026-12-03-a1b2.jsonl".into(), by }]);
    // A segment without its header, a line that cannot be read.
    let third = dir().join(segment_path("12", "2026-12-03", "0a0b"));
    fs.write(&third, b"{\"v\":1}\n").unwrap();
    assert!(check(&fs, dir()).contains(&Broken::Header { segment: "12/2026-12-03-0a0b.jsonl".into() }));
}

#[test]
fn the_order_of_two_clients_operations_is_rebuilt() {
    let fs = MemoryFs::default();
    // One writer numbers the lines of both clients of a shared session, folded in two parts.
    keep(&fs, dir(), &[line(1, 12, "a1b2", 0), line(2, 14, "a1b2", 1), line(4, 12, "a1b2", 3)]).unwrap();
    keep(&fs, dir(), &[line(3, 14, "a1b2", 2), line(5, 14, "a1b2", 4)]).unwrap();
    // A later session of client 14 on another computer counts from 1 again: after what it follows.
    keep(&fs, dir(), &[line(1, 14, "c3d4", 10), line(2, 14, "c3d4", 11)]).unwrap();
    let segments = read(&fs, dir());
    let order: Vec<(u16, u64)> = ordered(&segments).iter().map(|l| (l.client.parse().unwrap(), l.seq)).collect();
    assert_eq!(order, [(12, 1), (14, 2), (14, 3), (12, 4), (14, 5), (14, 1), (14, 2)]);
}

#[test]
fn runs_of_the_command_line_share_one_segment_per_day_and_branch() {
    let fs = MemoryFs::default();
    let now = 1_796_256_000_000;
    assert_eq!(run_session(None), "cli");
    assert_eq!(run_session(Some("main")), "cli-main");
    let (a, b) = (run_session(Some("feat/x")), run_session(Some("feat_x")));
    assert!(a.starts_with("cli-feat_x-") && a != b, "{a} {b}");
    assert_eq!(record_run(&fs, dir(), 12, "cli-main", &[txn("A"), txn("B")], now).unwrap(), 2);
    assert_eq!(record_run(&fs, dir(), 12, "cli-main", &[txn("C")], now + 60_000).unwrap(), 1);
    record_run(&fs, dir(), 12, "cli-other", &[txn("D")], now).unwrap();
    let segments = read(&fs, dir());
    assert_eq!(segments.iter().map(Segment::id).collect::<Vec<_>>(), ["12/2026-12-03-cli-main.jsonl", "12/2026-12-03-cli-other.jsonl"]);
    assert_eq!(segments[0].lines.iter().map(|l| l.seq).collect::<Vec<_>>(), [1, 2, 3]);
    // Recorded as folded: a writer of the journal goes on after them.
    assert_eq!(journal::last_seq(&fs, dir()).unwrap(), 4);
    assert_eq!(segments[1].lines[0].seq, 4);
}

#[test]
fn the_branch_is_read_from_the_head_of_git() {
    let fs = MemoryFs::default();
    assert_eq!(git_branch(&fs, Path::new("/repo/plant")), None);
    fs.create_dir_all(Path::new("/repo/.git")).unwrap();
    fs.write(Path::new("/repo/.git/HEAD"), b"ref: refs/heads/feat/x\n").unwrap();
    fs.create_dir_all(Path::new("/repo/plant")).unwrap();
    assert_eq!(git_branch(&fs, Path::new("/repo/plant")).as_deref(), Some("feat/x"));
    // A worktree: `.git` is a file naming the folder; a detached HEAD has no branch.
    fs.create_dir_all(Path::new("/wt/plant")).unwrap();
    fs.write(Path::new("/wt/.git"), b"gitdir: /repo/.git/worktrees/wt\n").unwrap();
    fs.create_dir_all(Path::new("/repo/.git/worktrees/wt")).unwrap();
    fs.write(Path::new("/repo/.git/worktrees/wt/HEAD"), b"0123456789abcdef0123456789abcdef01234567\n").unwrap();
    assert_eq!(git_branch(&fs, Path::new("/wt/plant")), None);
}

/// Runs git in `dir`; none when there is no git (outside CI).
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output();
    match out {
        Ok(out) if out.status.success() => Some(String::from_utf8_lossy(&out.stdout).trim().to_string()),
        Ok(out) => panic!("git {args:?}: {}", String::from_utf8_lossy(&out.stderr)),
        Err(e) => {
            // CI always has git: there the test must run.
            assert!(std::env::var_os("CI").is_none(), "git is needed: {e}");
            None
        }
    }
}

fn repo(name: &str) -> Option<PathBuf> {
    let root = std::env::temp_dir().join(format!("openecraft-history-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q"])?;
    for (key, value) in [("user.name", "test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
        git(&root, &["config", key, value]).unwrap();
    }
    // A project folder: its `.gitattributes` keeps the line ends of the history.
    crate::store::ProjectFolderStore::create(&root.join("P").join("P.oecproj"), &crate::model::Project::default()).unwrap();
    Some(root)
}

fn commit(root: &Path, message: &str) {
    git(root, &["add", "-A"]).unwrap();
    git(root, &["commit", "-q", "-m", message]).unwrap();
}

#[test]
fn two_branches_merge_their_history_without_a_conflict() {
    let Some(root) = repo("merge") else { return };
    let (fs, dir) = (crate::fsys::Native, root.join("P"));
    keep(&fs, &dir, &[line(1, 12, "base", 0)]).unwrap();
    commit(&root, "base");
    let main = git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap();
    git(&root, &["checkout", "-q", "-b", "other"]).unwrap();
    keep(&fs, &dir, &[line(2, 12, "one", 1)]).unwrap();
    record_run(&fs, &dir, 12, &run_session(git_branch(&fs, &dir).as_deref()), &[txn("X")], 1_796_256_000_100).unwrap();
    commit(&root, "other");
    git(&root, &["checkout", "-q", &main]).unwrap();
    keep(&fs, &dir, &[line(2, 12, "two", 2)]).unwrap();
    record_run(&fs, &dir, 12, &run_session(git_branch(&fs, &dir).as_deref()), &[txn("Y")], 1_796_256_000_200).unwrap();
    commit(&root, "main");
    git(&root, &["merge", "-q", "--no-edit", "other"]).unwrap();
    assert!(git(&root, &["status", "--porcelain"]).unwrap().is_empty(), "merged without a conflict");
    assert!(check(&fs, &dir).is_empty(), "{:?}", check(&fs, &dir));
    // The next segment follows the heads of both branches.
    keep(&fs, &dir, &[line(9, 12, "next", 9)]).unwrap();
    let segments = read(&fs, &dir);
    let next = segments.iter().find(|s| s.name.contains("next")).unwrap();
    let mut follows: Vec<&str> = next.follows.iter().map(|f| f.segment.as_str()).collect();
    follows.sort_unstable();
    let mut heads = [format!("2026-12-03-{}.jsonl", run_session(Some(&main))), "2026-12-03-cli-other.jsonl".to_string()];
    heads.sort_unstable();
    assert_eq!(follows, heads);
    assert!(check(&fs, &dir).is_empty());
    assert_eq!(ordered(&segments).last().map(|l| l.seq), Some(9));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_checkout_with_autocrlf_keeps_the_chain() {
    let Some(root) = repo("crlf") else { return };
    let (fs, dir) = (crate::fsys::Native, root.join("P"));
    keep(&fs, &dir, &[line(1, 12, "a1b2", 0), line(2, 12, "a1b2", 1)]).unwrap();
    keep(&fs, &dir, &[line(3, 12, "c3d4", 2)]).unwrap();
    commit(&root, "history");
    let clone = root.with_extension("clone");
    let _ = std::fs::remove_dir_all(&clone);
    let out = Command::new("git").args(["-c", "core.autocrlf=true", "clone", "-q", "-c", "core.autocrlf=true"]).arg(&root).arg(&clone).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let cloned = clone.join("P");
    assert!(!fs.read(&cloned.join(segment_path("12", "2026-12-03", "a1b2"))).unwrap().contains(&b'\r'));
    assert!(check(&fs, &cloned).is_empty(), "{:?}", check(&fs, &cloned));
    assert_eq!(read(&fs, &cloned).len(), 2);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&clone);
}
