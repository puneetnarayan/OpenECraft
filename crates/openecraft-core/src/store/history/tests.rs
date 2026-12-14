use super::*;
use crate::fsys::{self, MemoryFs};
use crate::model::forms::Form;
use crate::model::symlib::UserSymbol;
use crate::model::Project;
use crate::sample::demo_project;
use crate::store::layout::{ProjectFolder, ProjectFolderStore};
use crate::store::{Changeset, ProjectStore};

fn record() -> Arc<Mutex<Computer>> {
    Arc::default()
}

/// A writer of an editing session `name` keeping its working copy in `rec`, with a clock at
/// the time of the memory file system (no lock it meets is stale).
fn editor(rec: &Arc<Mutex<Computer>>, name: &str) -> Writer {
    let mut w = Writer::new(Origin::Editor, Name::Session(name.into())).with_record(rec.clone());
    w.now_ms = || 0;
    w.author = "ann".into();
    w
}

fn cli(rec: &Arc<Mutex<Computer>>) -> Writer {
    let mut w = Writer::new(Origin::Cli, Name::Branch).with_record(rec.clone());
    w.now_ms = || 0;
    w
}

fn with_items() -> Project {
    let mut prj = demo_project();
    prj.symbols.push(UserSymbol { key: "user:x".into(), name: "X".into(), ..Default::default() });
    prj.forms.title_blocks.push(Form { name: "TB".into(), ..Default::default() });
    prj
}

fn create(fs: &Fs, manifest: &Path, prj: &Project) {
    ProjectFolderStore::create_in(fs, manifest, prj).unwrap();
}

/// Writes what changed from `before` to `after` into the folder as one commit.
fn commit(fs: &Fs, manifest: &Path, before: &Project, after: &Project, writer: &mut Writer) -> crate::store::Saved {
    let mut store = ProjectFolderStore::open_in(fs, manifest).unwrap();
    store.load().unwrap();
    store.commit_with(&Changeset::between(Some(before), after).unwrap(), Some(writer)).unwrap()
}

/// The lines of the folder's history by segment (path below the folder).
fn lines(fs: &dyn FileSystem, dir: &Path) -> Vec<(String, Line)> {
    let mut found = Vec::new();
    for client in fs.list(&dir.join(DIR)).unwrap_or_default() {
        for segment in fs.list(&client.path).unwrap_or_default() {
            let text = String::from_utf8(fs.read(&segment.path).unwrap()).unwrap();
            for line in text.lines() {
                found.push((format!("{DIR}/{}/{}", client.name, segment.name), serde_json::from_str::<Line>(line).unwrap()));
            }
        }
    }
    found.sort_by(|a, b| (&a.0, a.1.seq).cmp(&(&b.0, b.1.seq)));
    found
}

fn hash_of(prj: &Project, kind: &str, key: &str) -> Item {
    library::items(prj).unwrap().items.into_iter().find(|i| i.kind == kind && i.key == key).unwrap()
}

/// The files of a memory file system below `dir`, by path below it.
fn files_below(memory: &MemoryFs, dir: &Path) -> BTreeMap<String, Vec<u8>> {
    memory.files().into_iter().filter_map(|p| p.strip_prefix(dir).ok().map(|r| (r.to_string_lossy().replace('\\', "/"), p.clone()))).map(|(rel, p)| (rel, memory.read(&p).unwrap())).collect()
}

/// Copies the files below `from` to `to` (a clone, a copy by hand).
fn copy_tree(fs: &Fs, memory: &MemoryFs, from: &Path, to: &Path) {
    for (rel, bytes) in files_below(memory, from) {
        let path = to.join(&rel);
        fs.create_dir_all(path.parent().unwrap()).unwrap();
        fs.write(&path, &bytes).unwrap();
    }
}

fn remove_tree(fs: &Fs, memory: &MemoryFs, dir: &Path) {
    for (rel, _) in files_below(memory, dir) {
        fs.remove_file(&dir.join(rel)).unwrap();
    }
}

fn git(fs: &Fs, repo: &Path, branch: &str) {
    fs.create_dir_all(&repo.join(".git")).unwrap();
    fs.write(&repo.join(".git/HEAD"), format!("ref: refs/heads/{branch}\n").as_bytes()).unwrap();
}

fn rename_symbol(prj: &Project) -> Project {
    let mut next = prj.clone();
    next.symbols.iter_mut().find(|s| s.key == "user:x").unwrap().name = "X changed".into();
    next
}

#[test]
fn an_edit_a_rename_and_a_removal_write_one_entry_each_and_an_unchanged_save_none() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let manifest = PathBuf::from("/mem/edit/plant/Plant.oecproj");
    let dir = manifest.parent().unwrap();
    let rec = record();
    let mut w = editor(&rec, "s1");
    let prj = with_items();
    create(&fs, &manifest, &prj);
    assert!(lines(&*fs, dir).is_empty(), "a new folder starts without history");

    // An edit: one line, one entry with the old and the new hash.
    let edited = rename_symbol(&prj);
    w.set_origin(Origin::Editor);
    w.command = "edit_symbol".into();
    commit(&fs, &manifest, &prj, &edited, &mut w);
    let (old, new) = (hash_of(&prj, "symbol", "user:x"), hash_of(&edited, "symbol", "user:x"));
    let found = lines(&*fs, dir);
    assert_eq!(found.len(), 1);
    let (segment, line) = &found[0];
    assert_eq!(line.library, [Entry { kind: "symbol".into(), id: new.id.clone(), key: "user:x".into(), hash: Some(new.hash.clone()), prev: vec![old.hash.clone()] }]);
    assert_ne!(old.hash, new.hash);
    assert_eq!((line.v, line.seq, line.client.as_str(), line.front_end.as_str(), line.author.as_str(), line.command.as_str()), (1, 1, "0", "editor", "ann", "edit_symbol"));
    assert_eq!(line.time, "1970-01-01T00:00:00.000Z");
    let copy = w.copy().unwrap().to_string();
    assert_eq!((copy.len(), line.copy.as_str(), line.session.clone()), (8, copy.as_str(), format!("{copy}-s1")));
    assert_eq!(*segment, format!("history/0/1970-01-01-{copy}-s1.jsonl"));
    assert!(!fs.exists(&dir.join(LOCK)), "the lock is given back");

    // A rename of a title block: one entry, the same ID under a new key and a new hash.
    let mut renamed = edited.clone();
    renamed.forms.title_blocks.iter_mut().find(|f| f.name == "TB").unwrap().name = "TB new".into();
    renamed.follow_library_ids(&edited);
    commit(&fs, &manifest, &edited, &renamed, &mut w);
    let (before, after) = (hash_of(&edited, "title_block", "TB"), hash_of(&renamed, "title_block", "TB new"));
    assert_eq!(before.id, after.id);
    let found = lines(&*fs, dir);
    assert_eq!(found.len(), 2);
    assert_eq!(found[1].1.library, [Entry { kind: "title_block".into(), id: after.id.clone(), key: "TB new".into(), hash: Some(after.hash.clone()), prev: vec![before.hash.clone()] }]);
    assert_eq!(found[1].1.seq, 2);

    // A removal: a tombstone.
    let mut removed = renamed.clone();
    removed.symbols.retain(|s| s.key != "user:x");
    commit(&fs, &manifest, &renamed, &removed, &mut w);
    let found = lines(&*fs, dir);
    assert_eq!(found.len(), 3);
    assert_eq!(found[2].1.library, [Entry { kind: "symbol".into(), id: new.id.clone(), key: "user:x".into(), hash: None, prev: vec![new.hash.clone()] }]);

    // A save of what the folder holds: no line; an edit of no library item: none either.
    ProjectFolderStore::open_in(&fs, &manifest).unwrap().save_with(&removed, Some(&mut w)).unwrap();
    let mut page_only = removed.clone();
    page_only.pages[0].name.push_str(" (edited)");
    commit(&fs, &manifest, &removed, &page_only, &mut w);
    assert_eq!(lines(&*fs, dir).len(), 3);
    // An added item: an entry without a previous hash.
    let mut added = page_only.clone();
    added.symbols.push(UserSymbol { key: "user:y".into(), name: "Y".into(), ..Default::default() });
    ProjectFolderStore::open_in(&fs, &manifest).unwrap().save_with(&added, Some(&mut w)).unwrap();
    let found = lines(&*fs, dir);
    assert_eq!(found.len(), 4);
    assert_eq!((found[3].1.library[0].key.as_str(), found[3].1.library[0].prev.len(), found[3].1.command.as_str()), ("user:y", 0, "edit_symbol"));
}

#[test]
fn a_file_another_program_changed_makes_no_entry() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let manifest = PathBuf::from("/mem/foreign/plant/Plant.oecproj");
    let dir = manifest.parent().unwrap();
    let rec = record();
    let mut w = editor(&rec, "s1");
    let prj = with_items();
    create(&fs, &manifest, &prj);
    let mut store = ProjectFolderStore::open_in(&fs, &manifest).unwrap();
    store.load().unwrap();
    // Another program (a pull) changes the file of the symbol.
    let file = memory.files().into_iter().find(|p| p.to_string_lossy().replace('\\', "/").contains("library/general/symbol/")).unwrap();
    let theirs = String::from_utf8(fs.read(&file).unwrap()).unwrap().replace("\"X\"", "\"X theirs\"");
    fs.write(&file, theirs.as_bytes()).unwrap();
    let saved = store.commit_with(&Changeset::between(Some(&prj), &rename_symbol(&prj)).unwrap(), Some(&mut w)).unwrap();
    assert_eq!(saved.foreign, 1);
    assert!(lines(&*fs, dir).is_empty());
    assert_eq!(fs.read(&file).unwrap(), theirs.as_bytes(), "kept as the other program left it");
}

#[test]
fn two_editor_opens_write_two_segments_and_command_line_runs_of_a_day_and_branch_one() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let repo = PathBuf::from("/mem/segments");
    let manifest = repo.join("plant/Plant.oecproj");
    let dir = manifest.parent().unwrap();
    git(&fs, &repo, "feature/x");
    let rec = record();
    let mut prj = with_items();
    create(&fs, &manifest, &prj);
    for open in ["a", "b"] {
        let mut changed = prj.clone();
        changed.symbols.iter_mut().find(|s| s.key == "user:x").unwrap().name = format!("X {open}");
        commit(&fs, &manifest, &prj, &changed, &mut editor(&rec, open));
        prj = changed;
    }
    for run in 0..2 {
        let mut changed = prj.clone();
        changed.symbols.iter_mut().find(|s| s.key == "user:x").unwrap().name = format!("X run {run}");
        commit(&fs, &manifest, &prj, &changed, &mut cli(&rec));
        prj = changed;
    }
    let found = lines(&*fs, dir);
    let segments: BTreeSet<&str> = found.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(segments.len(), 3, "{segments:?}");
    let copy = found[0].1.copy.clone();
    assert!(found.iter().all(|(_, l)| l.copy == copy), "one working copy");
    let cli_lines: Vec<&Line> = found.iter().filter(|(s, _)| s.ends_with(&format!("{copy}-cli-feature+x.jsonl"))).map(|(_, l)| l).collect();
    assert_eq!(cli_lines.len(), 2, "both runs append to the segment of the day and branch");
    assert!(cli_lines.iter().all(|l| l.front_end == "cli"));
    let seqs: Vec<u64> = found.iter().map(|(_, l)| l.seq).collect::<BTreeSet<_>>().into_iter().collect();
    assert_eq!(seqs, [1, 2, 3, 4], "the working copy counts on across writers");
}

#[test]
fn two_clones_on_one_computer_write_segments_of_their_own_that_merge_without_a_common_file() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let (a, b) = (PathBuf::from("/mem/clones/a"), PathBuf::from("/mem/clones/b"));
    let prj = with_items();
    create(&fs, &a.join("plant/Plant.oecproj"), &prj);
    copy_tree(&fs, &memory, &a, &b);
    git(&fs, &a, "main");
    git(&fs, &b, "main");
    // One computer record, the same client number (a shortcut of 3.28), the same branch and day.
    let rec = record();
    for (clone, n) in [(&a, 1), (&b, 2), (&a, 3)] {
        let manifest = clone.join("plant/Plant.oecproj");
        let before = ProjectFolderStore::open_in(&fs, &manifest).unwrap().load().unwrap().project;
        let mut changed = before.clone();
        changed.symbols.iter_mut().find(|s| s.key == "user:x").unwrap().name = format!("X {n}");
        commit(&fs, &manifest, &before, &changed, &mut cli(&rec));
    }
    let (in_a, in_b) = (lines(&*fs, &a.join("plant")), lines(&*fs, &b.join("plant")));
    let files = |found: &[(String, Line)]| found.iter().map(|(s, _)| s.clone()).collect::<BTreeSet<_>>();
    assert!(files(&in_a).is_disjoint(&files(&in_b)), "{:?} {:?}", files(&in_a), files(&in_b));
    let pairs: Vec<(String, u64)> = in_a.iter().chain(&in_b).map(|(_, l)| (l.copy.clone(), l.seq)).collect();
    assert_eq!(pairs.iter().collect::<BTreeSet<_>>().len(), pairs.len(), "no (copy, seq) twice: {pairs:?}");
    assert_ne!(in_a[0].1.copy, in_b[0].1.copy);
}

#[test]
fn a_reclone_counts_on_above_its_segments_and_a_copy_by_hand_gets_a_new_copy() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let (here, remote, copied) = (PathBuf::from("/mem/reclone/here"), PathBuf::from("/mem/reclone/remote"), PathBuf::from("/mem/reclone/copied"));
    let manifest = here.join("Plant.oecproj");
    let mut prj = with_items();
    create(&fs, &manifest, &prj);
    let rec = record();
    let record_before = rec.lock().unwrap().clone();
    let edit = |prj: &mut Project, rec: &Arc<Mutex<Computer>>, n: u32| {
        let mut changed = prj.clone();
        changed.symbols.iter_mut().find(|s| s.key == "user:x").unwrap().name = format!("X {n}");
        commit(&fs, &manifest, prj, &changed, &mut editor(rec, &format!("s{n}")));
        *prj = changed;
    };
    edit(&mut prj, &rec, 1);
    edit(&mut prj, &rec, 2);
    let copy = lines(&*fs, &here)[0].1.copy.clone();
    // Pushed, the folder deleted and cloned again at the same place.
    copy_tree(&fs, &memory, &here, &remote);
    remove_tree(&fs, &memory, &here);
    copy_tree(&fs, &memory, &remote, &here);
    edit(&mut prj, &rec, 3);
    let last = lines(&*fs, &here).into_iter().map(|(_, l)| l).max_by_key(|l| l.seq).unwrap();
    assert_eq!((last.copy.as_str(), last.seq), (copy.as_str(), 3));
    // A record set back to before the lines (restored from a backup): still above them.
    let mut old = record_before.clone();
    old.keep_copy(&prj_key(&fs, &manifest), &fs.canonicalize(&here).unwrap().display().to_string(), &CopyRecord { id: copy.clone(), seq: 0 });
    let set_back = Arc::new(Mutex::new(old));
    edit(&mut prj, &set_back, 4);
    let last = lines(&*fs, &here).into_iter().map(|(_, l)| l).max_by_key(|l| l.seq).unwrap();
    assert_eq!((last.copy.as_str(), last.seq), (copy.as_str(), 4));
    // The record deleted: a new working copy, whose numbers never meet the old ones.
    edit(&mut prj, &record(), 5);
    let all: Vec<Line> = lines(&*fs, &here).into_iter().map(|(_, l)| l).collect();
    let pairs: BTreeSet<(String, u64)> = all.iter().map(|l| (l.copy.clone(), l.seq)).collect();
    assert_eq!(pairs.len(), all.len());
    assert!(all.iter().any(|l| l.copy != copy));
    // A folder copied by hand to another place gets a new copy.
    copy_tree(&fs, &memory, &here, &copied);
    let copied_manifest = copied.join("Plant.oecproj");
    let before = ProjectFolderStore::open_in(&fs, &copied_manifest).unwrap().load().unwrap().project;
    let mut changed = before.clone();
    changed.symbols.iter_mut().find(|s| s.key == "user:x").unwrap().name = "X copied".into();
    commit(&fs, &copied_manifest, &before, &changed, &mut editor(&rec, "c"));
    let mine: Vec<Line> = lines(&*fs, &copied).into_iter().map(|(_, l)| l).filter(|l| l.session.ends_with("-c")).collect();
    assert_eq!(mine.len(), 1);
    assert_ne!(mine[0].copy, copy);
}

fn prj_key(fs: &Fs, manifest: &Path) -> String {
    ProjectFolder::open_in(fs, manifest).unwrap().manifest.id
}

fn entry(n: usize) -> Vec<Entry> {
    vec![Entry { kind: "symbol".into(), id: format!("id{n}"), key: format!("k{n}"), hash: Some(format!("{n:064x}")), prev: Vec::new() }]
}

#[test]
fn two_writers_that_interleave_keep_every_line() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let dir = PathBuf::from("/mem/interleave/plant");
    fs.create_dir_all(&dir).unwrap();
    let rec = record();
    let threads: Vec<_> = (0..2)
        .map(|t| {
            let (fs, dir, rec) = (fs.clone(), dir.clone(), rec.clone());
            std::thread::spawn(move || {
                let mut w = cli(&rec);
                w.wait = Duration::from_secs(10);
                for n in 0..20 {
                    w.record(&fs, &dir, "p", entry(t * 100 + n));
                }
                assert_eq!(w.pending(), 0);
            })
        })
        .collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
    let found = lines(&*fs, &dir);
    assert_eq!(found.len(), 40, "both writers' lines are kept");
    assert_eq!(found.iter().map(|(_, l)| l.seq).collect::<BTreeSet<_>>().len(), 40);
}

#[test]
fn a_held_lock_is_waited_for_and_a_stale_one_is_taken_over_and_reported() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let dir = PathBuf::from("/mem/lock/plant");
    fs.create_dir_all(&dir.join("journal")).unwrap();
    let rec = record();
    // Held by another writer, given back after a moment: waited for.
    let held = fsys::Lock::take(&fs, &dir.join(LOCK), "other").unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(held);
    });
    let mut w = cli(&rec);
    w.wait = Duration::from_secs(5);
    w.record(&fs, &dir, "p", entry(1));
    release.join().unwrap();
    assert_eq!((w.pending(), lines(&*fs, &dir).len()), (0, 1));
    assert!(w.take_notes().is_empty());
    // Held longer than the writer waits: the line stays pending for the next save.
    let held = fsys::Lock::take(&fs, &dir.join(LOCK), "other").unwrap();
    w.wait = Duration::ZERO;
    w.record(&fs, &dir, "p", entry(2));
    assert_eq!((w.pending(), lines(&*fs, &dir).len()), (1, 1));
    // Older than 30 s: left by a killed program, taken over and reported once.
    w.now_ms = || 31_000;
    w.record(&fs, &dir, "p", entry(3));
    assert_eq!((w.pending(), lines(&*fs, &dir).len()), (0, 3));
    let notes = w.take_notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(w.take_notes().is_empty());
    drop(held);
}

#[test]
fn a_line_that_cannot_be_written_goes_with_the_next_save_or_when_the_writer_closes() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let dir = PathBuf::from("/mem/retry/plant");
    fs.create_dir_all(&dir).unwrap();
    let rec = record();
    let mut w = cli(&rec);
    // `history` is a file: no segment can be made.
    fs.write(&dir.join(DIR), b"in the way").unwrap();
    w.record(&fs, &dir, "p", entry(1));
    assert_eq!(w.pending(), 1);
    fs.remove_file(&dir.join(DIR)).unwrap();
    w.record(&fs, &dir, "p", entry(2));
    assert_eq!((w.pending(), lines(&*fs, &dir).len()), (0, 2));
    // Pending when the session closes: written then.
    let held = fsys::Lock::take(&fs, &dir.join(LOCK), "other").unwrap();
    w.wait = Duration::ZERO;
    w.record(&fs, &dir, "p", entry(3));
    assert_eq!(w.pending(), 1);
    drop(held);
    drop(w);
    assert_eq!(lines(&*fs, &dir).len(), 3);
    // One that still cannot be written is given up and counted.
    let mut w = cli(&rec);
    w.wait = Duration::ZERO;
    let held = fsys::Lock::take(&fs, &dir.join(LOCK), "other").unwrap();
    w.record(&fs, &dir, "p", entry(4));
    w.close();
    assert_eq!((w.pending(), w.dropped()), (0, 1));
    drop(held);
}

#[test]
fn a_line_that_failed_draws_its_number_again_after_another_writer_of_the_copy() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let dir = PathBuf::from("/mem/redraw/plant");
    fs.create_dir_all(&dir).unwrap();
    let rec = record();
    let mut ed = editor(&rec, "s1");
    fs.write(&dir.join(DIR), b"in the way").unwrap();
    ed.record(&fs, &dir, "p", entry(1));
    assert_eq!(ed.pending(), 1);
    fs.remove_file(&dir.join(DIR)).unwrap();
    // The command line writes to the same copy while the editor's line waits.
    let mut c = cli(&rec);
    c.record(&fs, &dir, "p", entry(2));
    ed.record(&fs, &dir, "p", Vec::new());
    let found = lines(&*fs, &dir);
    assert_eq!(found.len(), 2);
    assert_eq!(found.iter().map(|(_, l)| l.copy.clone()).collect::<BTreeSet<_>>().len(), 1, "one working copy");
    assert_eq!(found.iter().map(|(_, l)| l.seq).collect::<BTreeSet<_>>(), BTreeSet::from([1, 2]), "{found:?}");
}

#[test]
fn save_as_and_an_import_start_without_history_and_the_first_change_names_the_hash_it_came_with() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let prj = with_items();
    let came_with = hash_of(&prj, "symbol", "user:x");
    // Save as into a new folder, and an import of a project file.
    let save_as = PathBuf::from("/mem/new/save-as/Plant.oecproj");
    ProjectFolderStore::create_in(&fs, &save_as, &prj).unwrap();
    let source = PathBuf::from("/mem/new/plant.oec");
    fs.create_dir_all(source.parent().unwrap()).unwrap();
    fs.write(&source, prj.to_json().as_bytes()).unwrap();
    ProjectFolder::import_in(&fs, &source, Path::new("/mem/new/imported")).unwrap();
    let imported = memory.files().into_iter().find(|p| p.starts_with("/mem/new/imported") && p.extension().is_some_and(|e| e == "oecproj")).unwrap();
    let rec = record();
    for manifest in [save_as, imported] {
        let dir = manifest.parent().unwrap();
        assert!(!fs.exists(&dir.join(DIR)), "{}", dir.display());
        let before = ProjectFolderStore::open_in(&fs, &manifest).unwrap().load().unwrap().project;
        commit(&fs, &manifest, &before, &rename_symbol(&before), &mut editor(&rec, "s"));
        let found = lines(&*fs, dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1.library[0].prev, vec![came_with.hash.clone()]);
    }
}

#[test]
fn a_save_with_a_writer_leaves_every_file_outside_the_history_as_a_save_without_one() {
    assert_eq!(crate::store::layout::FOLDER_LAYOUT, 11);
    let rec = record();
    for example in crate::sample::EXAMPLES {
        let prj = (example.build)();
        let manifest = PathBuf::from(format!("/mem/examples/{}/Plant.oecproj", example.key));
        let dir = manifest.parent().unwrap();
        let (with, without) = (MemoryFs::shared(), MemoryFs::shared());
        let (with_fs, without_fs): (Fs, Fs) = (with.clone(), without.clone());
        create(&with_fs, &manifest, &prj);
        copy_tree(&without_fs, &with, dir, dir);
        let created = files_below(&with, dir);
        // An edit of library items: one added, one changed.
        let mut edited = prj.clone();
        edited.symbols.push(UserSymbol { key: "user:new".into(), name: "New".into(), ..Default::default() });
        if let Some(form) = edited.forms.title_blocks.first_mut() {
            form.name.push_str(" changed");
        }
        edited.follow_library_ids(&prj);
        let mut w = editor(&rec, example.key);
        ProjectFolderStore::open_in(&with_fs, &manifest).unwrap().save_with(&edited, Some(&mut w)).unwrap();
        ProjectFolderStore::open_in(&without_fs, &manifest).unwrap().save_with(&edited, None).unwrap();
        let outside = |files: BTreeMap<String, Vec<u8>>| files.into_iter().filter(|(rel, _)| !rel.starts_with("history/")).collect::<BTreeMap<_, _>>();
        let (a, b) = (outside(files_below(&with, dir)), outside(files_below(&without, dir)));
        assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>(), "{}", example.key);
        for (rel, bytes) in &a {
            assert!(bytes == &b[rel], "{}: {rel} differs with a writer", example.key);
        }
        assert!(!lines(&*with_fs, dir).is_empty(), "{}", example.key);
        assert!(!a.contains_key(LOCK));
        // The item files of the example that were not edited are those written when it was created.
        for (rel, bytes) in created.iter().filter(|(rel, _)| rel.starts_with("library/") && !rel.contains("title_block") && !rel.ends_with(".order.json")) {
            assert!(a.get(rel) == Some(bytes), "{}: {rel}", example.key);
        }
    }
}

#[test]
fn the_branch_of_a_folder_is_read_from_the_head_of_its_work_tree() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let dir = PathBuf::from("/mem/branch/repo/plant");
    fs.create_dir_all(&dir).unwrap();
    assert_eq!(branch_name(&*fs, &dir), "cli");
    git(&fs, Path::new("/mem/branch/repo"), "main");
    assert_eq!(branch_name(&*fs, &dir), "cli-main");
    fs.write(Path::new("/mem/branch/repo/.git/HEAD"), b"0123456789abcdef0123456789abcdef01234567\n").unwrap();
    assert_eq!(branch_name(&*fs, &dir), "cli-detached");
    // A worktree: `.git` is a file naming the git folder.
    let worktree = PathBuf::from("/mem/branch/wt/plant");
    fs.create_dir_all(&worktree).unwrap();
    fs.create_dir_all(Path::new("/mem/branch/repo/.git/worktrees/wt")).unwrap();
    fs.write(Path::new("/mem/branch/repo/.git/worktrees/wt/HEAD"), b"ref: refs/heads/feat/a b\n").unwrap();
    fs.write(Path::new("/mem/branch/wt/.git"), b"gitdir: /mem/branch/repo/.git/worktrees/wt\n").unwrap();
    assert_eq!(branch_name(&*fs, &worktree), "cli-feat+a_b");
}

#[test]
fn the_front_end_of_a_line_is_the_origin_of_its_edits() {
    let mut w = Writer::editor();
    w.set_origin(Origin::Mcp);
    assert_eq!(w.front_end, "editor-agent");
    w.set_origin(Origin::Editor);
    assert_eq!(w.front_end, "editor");
    let mut w = Writer::cli();
    assert_eq!(w.front_end, "cli");
    w.set_origin(Origin::Mcp);
    assert_eq!(w.front_end, "mcp");
}

#[test]
fn a_writer_open_across_a_branch_switch_writes_the_lines_after_it_to_a_segment_of_the_new_branch() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let repo = PathBuf::from("/mem/switch");
    let dir = repo.join("plant");
    fs.create_dir_all(&dir).unwrap();
    let rec = record();
    for (n, mut w) in [cli(&rec), editor(&rec, "s")].into_iter().enumerate() {
        git(&fs, &repo, "feat/a");
        w.record(&fs, &dir, "p", entry(n * 10 + 1));
        git(&fs, &repo, "feat/b");
        w.record(&fs, &dir, "p", entry(n * 10 + 2));
        w.record(&fs, &dir, "p", entry(n * 10 + 3));
    }
    let found = lines(&*fs, &dir);
    let segment_of = |n: usize| found.iter().find(|(_, l)| l.library[0].id == format!("id{n}")).map(|(s, _)| s.clone()).unwrap();
    // The command line: the segment of each branch.
    assert!(segment_of(1).ends_with("-cli-feat+a.jsonl"), "{}", segment_of(1));
    assert!(segment_of(2).ends_with("-cli-feat+b.jsonl"), "{}", segment_of(2));
    assert_eq!(segment_of(2), segment_of(3));
    // The editor: a new session name after the switch, kept while the branch stays.
    assert!(segment_of(11).ends_with("-s.jsonl"), "{}", segment_of(11));
    assert_ne!(segment_of(12), segment_of(11));
    assert_eq!(segment_of(12), segment_of(13));
    let seqs: BTreeSet<u64> = found.iter().map(|(_, l)| l.seq).collect();
    assert_eq!(seqs.len(), 6, "the working copy counts on across the switch");
}

#[test]
fn a_reftable_head_and_a_relative_gitdir_give_the_branch_or_plain_cli() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    // A reftable repository: the `HEAD` file names no branch.
    let dir = PathBuf::from("/mem/reftable/plant");
    fs.create_dir_all(&dir).unwrap();
    fs.create_dir_all(Path::new("/mem/reftable/.git/reftable")).unwrap();
    fs.write(Path::new("/mem/reftable/.git/HEAD"), b"ref: refs/heads/.invalid\n").unwrap();
    assert_eq!(branch_name(&*fs, &dir), "cli");
    // A submodule: `.git` names its git folder relative to the work tree.
    let sub = PathBuf::from("/mem/super/sub/plant");
    fs.create_dir_all(&sub).unwrap();
    fs.create_dir_all(Path::new("/mem/super/.git/modules/sub")).unwrap();
    fs.write(Path::new("/mem/super/.git/modules/sub/HEAD"), b"ref: refs/heads/main\n").unwrap();
    fs.write(Path::new("/mem/super/sub/.git"), b"gitdir: ../.git/modules/sub\n").unwrap();
    assert_eq!(branch_name(&*fs, &sub), "cli-main");
}

#[test]
fn a_relative_gitdir_on_the_disk_gives_the_branch() {
    // On Windows the canonical path has the verbatim prefix, under which `..` does not resolve.
    let root = std::env::temp_dir().join(format!("openecraft-history-gitdir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let sub = root.join("super/sub/plant");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir_all(root.join("super/.git/modules/sub")).unwrap();
    std::fs::write(root.join("super/.git/modules/sub/HEAD"), b"ref: refs/heads/feat/x\n").unwrap();
    std::fs::write(root.join("super/sub/.git"), b"gitdir: ../.git/modules/sub\n").unwrap();
    assert_eq!(branch_name(&crate::fsys::Native, &sub), "cli-feat+x");
    let _ = std::fs::remove_dir_all(&root);
}

/// A file system whose writes of page files fail while `fail` is set (a page held open).
#[derive(Debug)]
struct PagesFail {
    inner: Arc<MemoryFs>,
    fail: std::sync::atomic::AtomicBool,
}

impl PagesFail {
    fn refuses(&self, path: &Path) -> bool {
        self.fail.load(std::sync::atomic::Ordering::SeqCst) && path.to_string_lossy().replace('\\', "/").contains("/pages/")
    }
}

impl FileSystem for PagesFail {
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.inner.read(path)
    }
    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        if self.refuses(path) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        self.inner.write(path, bytes)
    }
    fn create_new(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        self.inner.create_new(path, bytes)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        if self.refuses(to) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        self.inner.rename(from, to)
    }
    fn remove_file(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn create_dir_all(&self, path: &Path) -> std::io::Result<()> {
        self.inner.create_dir_all(path)
    }
    fn list(&self, dir: &Path) -> std::io::Result<Vec<fsys::Entry>> {
        self.inner.list(dir)
    }
    fn stat(&self, path: &Path) -> std::io::Result<fsys::Stat> {
        self.inner.stat(path)
    }
    fn flush(&self, path: &Path) -> std::io::Result<()> {
        self.inner.flush(path)
    }
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
    fn id(&self) -> u64 {
        self.inner.id()
    }
}

#[test]
fn a_commit_that_fails_after_writing_an_item_file_keeps_its_line_for_the_next_one() {
    let memory = MemoryFs::shared();
    let failing = Arc::new(PagesFail { inner: memory.clone(), fail: false.into() });
    let fs: Fs = failing.clone();
    let manifest = PathBuf::from("/mem/failing/plant/Plant.oecproj");
    let dir = manifest.parent().unwrap();
    let rec = record();
    let mut w = editor(&rec, "s");
    let prj = with_items();
    create(&fs, &manifest, &prj);
    // The symbol and a page in one step: the item file is written first, then the page fails.
    let mut edited = rename_symbol(&prj);
    edited.pages[0].name.push_str(" (edited)");
    w.command = "edit_both".into();
    failing.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut store = ProjectFolderStore::open_in(&fs, &manifest).unwrap();
    store.load().unwrap();
    assert!(store.commit_with(&Changeset::between(Some(&prj), &edited).unwrap(), Some(&mut w)).is_err());
    assert_eq!((w.pending(), lines(&*fs, dir).len()), (1, 0), "kept, not written by a failed commit");
    // The retry finds the item file written already: the line kept goes with it.
    failing.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    w.command = "retry".into();
    store.commit_with(&Changeset::between(Some(&prj), &edited).unwrap(), Some(&mut w)).unwrap();
    let found = lines(&*fs, dir);
    assert_eq!(found.len(), 1);
    let (old, new) = (hash_of(&prj, "symbol", "user:x"), hash_of(&edited, "symbol", "user:x"));
    assert_eq!((found[0].1.command.as_str(), found[0].1.library[0].hash.as_deref(), found[0].1.library[0].prev.clone()), ("edit_both", Some(new.hash.as_str()), vec![old.hash]));
    assert_eq!(w.pending(), 0);
}

#[test]
fn lines_pending_from_a_held_lock_are_tried_without_waiting_at_the_next_saves() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let dir = PathBuf::from("/mem/nowait/plant");
    fs.create_dir_all(&dir.join("journal")).unwrap();
    let rec = record();
    let mut w = cli(&rec);
    w.wait = Duration::from_millis(400);
    let held = fsys::Lock::take(&fs, &dir.join(LOCK), "other").unwrap();
    let started = std::time::Instant::now();
    w.record(&fs, &dir, "p", entry(1));
    assert!(started.elapsed() >= Duration::from_millis(400));
    assert_eq!(w.pending(), 1);
    // A save with or without items of its own does not wait again while lines are pending.
    for entries in [entry(2), Vec::new()] {
        let started = std::time::Instant::now();
        w.record(&fs, &dir, "p", entries);
        assert!(started.elapsed() < Duration::from_millis(300), "{:?}", started.elapsed());
    }
    assert_eq!(w.pending(), 2);
    drop(held);
    w.record(&fs, &dir, "p", Vec::new());
    assert_eq!((w.pending(), lines(&*fs, &dir).len()), (0, 2));
}

#[test]
fn notes_are_kept_as_templates_and_go_on_with_the_next_writer() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let dir = PathBuf::from("/mem/notes/plant");
    fs.create_dir_all(&dir.join("journal")).unwrap();
    let rec = record();
    let mut w = cli(&rec);
    w.wait = Duration::ZERO;
    let held = fsys::Lock::take(&fs, &dir.join(LOCK), "other").unwrap();
    w.record(&fs, &dir, "p", entry(1));
    // Another project opened while the lock is still held: the line is given up and told.
    w.replace(cli(&rec));
    let notes = w.take_notes();
    assert_eq!(notes, [Note::Dropped(1)]);
    assert!(notes[0].message().contains('1'));
    // A lock left by a killed program: named by its path.
    w.now_ms = || 31_000;
    w.record(&fs, &dir, "p", entry(2));
    let notes = w.take_notes();
    assert!(matches!(&notes[..], [Note::LockTakenOver(path)] if path.ends_with("history.lock")), "{notes:?}");
    assert!(notes[0].message().contains("history.lock"));
    drop(held);
}

#[test]
fn the_number_is_raised_from_the_last_lines_of_the_newest_day() {
    let memory = MemoryFs::shared();
    let fs: Fs = memory.clone();
    let dir = PathBuf::from("/mem/newest/plant");
    let folder = dir.join(DIR).join("0");
    fs.create_dir_all(&folder).unwrap();
    let line = |seq: u64| format!("{{\"copy\":\"abcd1234\",\"seq\":{seq}}}\n");
    fs.write(&folder.join("2026-12-01-abcd1234-s1.jsonl"), (line(1) + &line(2)).as_bytes()).unwrap();
    fs.write(&folder.join("2026-12-02-abcd1234-s2.jsonl"), (line(3) + &line(4)).as_bytes()).unwrap();
    // Another session of the same day, and a line cut off by a crash.
    fs.write(&folder.join("2026-12-02-abcd1234-cli.jsonl"), (line(5) + "{\"copy\":\"abcd").as_bytes()).unwrap();
    fs.write(&folder.join("2026-12-03-ffff0000-cli.jsonl"), line(9).as_bytes()).unwrap();
    assert_eq!(highest_seq(&*fs, &dir, "abcd1234"), 5);
    assert_eq!(highest_seq(&*fs, &dir, "00000000"), 0);
}

#[test]
fn only_library_files_are_read_for_a_writer() {
    assert!(Touched::new(true).wants("library/general/symbol/x.json"));
    assert!(!Touched::new(true).wants("pages/1.json"));
    assert!(!Touched::new(true).wants("library2/x.json"));
    assert!(!Touched::new(false).wants("library/general/symbol/x.json"));
}
