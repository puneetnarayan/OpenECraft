use super::*;
use openecraft_core::fsys::{FileSystem, MemoryFs};
use openecraft_core::sample::demo_project;

#[test]
fn every_item_of_the_demo_is_listed_with_its_hash_and_no_history_outside_a_folder() {
    let prj = demo_project();
    let listing = Listing::of(&prj, None);
    let items = library::items(&prj).unwrap().items;
    assert!(!items.is_empty());
    assert_eq!(listing.rows.iter().map(|r| (r.kind.as_str(), r.key.as_str(), r.id.as_str(), r.hash.as_str())).collect::<Vec<_>>(), items.iter().map(|i| (i.kind.as_str(), i.key.as_str(), i.id.as_str(), i.hash.as_str())).collect::<Vec<_>>());
    assert!(listing.history.is_none() && listing.notes.is_empty() && listing.error.is_none());
    assert!(listing.rows.iter().all(|r| r.revisions == 0 && r.changed_text().is_empty() && r.short_hash().len() == 12));
    // The filter takes kind, key or hash.
    let symbol = listing.rows.iter().find(|r| r.kind == "symbol").map(|r| r.key.clone());
    if let Some(key) = symbol {
        assert!(listing.filtered(&key.to_uppercase()).any(|r| r.key == key));
    }
    let hash = &listing.rows[0].hash;
    assert_eq!(listing.filtered(&hash[..20]).count(), 1);
    assert_eq!(listing.filtered("").count(), listing.rows.len());
}

#[test]
fn the_rows_show_the_revisions_and_changed_date_of_the_history() {
    let prj = demo_project();
    let item = library::items(&prj).unwrap().items.remove(0);
    let fs = MemoryFs::shared();
    let dir = std::path::PathBuf::from("/mem/pane/plant");
    let line = |seq: u64, time: &str, hash: &str, prev: &str| {
        serde_json::json!({ "v": 1, "copy": "aaaa0000", "seq": seq, "client": "0", "session": "aaaa0000-s", "time": time, "front_end": "editor", "author": "ann", "command": "save", "library": [{ "kind": item.kind, "id": item.id, "key": item.key, "hash": hash, "prev": [prev] }] }).to_string()
    };
    fs.create_dir_all(&dir.join("history/0")).unwrap();
    let text = format!("{}\n{}\nbroken\n", line(1, "2026-12-07T14:05:09.120Z", "old", "older"), line(2, "2026-12-08T09:30:00.000Z", &item.hash, "old"));
    fs.write(&dir.join("history/0/2026-12-07-aaaa0000-s.jsonl"), text.as_bytes()).unwrap();
    let listing = Listing::of(&prj, Some(history::library(&*fs, &dir)));
    let row = listing.rows.iter().find(|r| r.id == item.id).unwrap();
    assert_eq!((row.revisions, row.outside), (2, false));
    assert_eq!(row.changed_text(), time_text("2026-12-08T09:30:00.000Z"));
    assert_eq!(listing.revisions(&row.kind, &row.id).len(), 2);
    assert_eq!(listing.notes.len(), 1, "the damaged line: {:?}", listing.notes);
    assert!(time_text("2026-12-08T09:30:00.000Z").starts_with("2026-12-08 09:30"));
    assert_eq!(time_text("someday"), "someday");
}

#[test]
fn the_listing_is_made_again_after_a_change() {
    let mut session = Session::new(demo_project(), None);
    let mut st = LibraryItemsUi::default();
    let before = st.listing(&session).rows.len();
    session.edit(openecraft_core::engine::Origin::Editor, "add_symbol", |p| p.symbols.push(openecraft_core::model::symlib::UserSymbol { key: "user:new".into(), name: "New".into(), ..Default::default() }));
    assert_eq!(st.listing(&session).rows.len(), before + 1);
}
