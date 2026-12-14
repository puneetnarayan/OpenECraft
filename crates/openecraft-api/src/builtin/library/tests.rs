use super::*;
use crate::builtin::testing::*;
use openecraft_core::model::symlib::UserSymbol;

#[test]
fn list_library_items_gives_kind_key_id_and_hash_through_the_plugins() {
    let mut s = demo_session();
    s.project_mut().unwrap().symbols.push(UserSymbol { key: "user:x".into(), name: "X".into(), ..Default::default() });
    let all = run(&mut s, "list_library_items", json!({})).unwrap();
    let items = all["items"].as_array().unwrap();
    let expected = library::items(s.project().unwrap()).unwrap();
    assert_eq!(items.len(), expected.items.len());
    assert_eq!(all["skipped"], json!([]));
    let symbol = items.iter().find(|i| i["kind"] == "symbol" && i["key"] == "user:x").unwrap().clone();
    assert_eq!(symbol["id"], s.project().unwrap().library_id("symbol", "user:x"));
    assert_eq!(symbol["hash"].as_str().unwrap().len(), 64);
    // Only one kind; the hash follows the content.
    let symbols = run(&mut s, "list_library_items", json!({ "kind": "symbol" })).unwrap();
    assert!(symbols["items"].as_array().unwrap().iter().all(|i| i["kind"] == "symbol"));
    s.project_mut().unwrap().symbols.iter_mut().find(|u| u.key == "user:x").unwrap().name = "Y".into();
    let edited = run(&mut s, "list_library_items", json!({ "kind": "symbol" })).unwrap();
    let after = edited["items"].as_array().unwrap().iter().find(|i| i["key"] == "user:x").unwrap().clone();
    assert_ne!(after["hash"], symbol["hash"]);
    assert_eq!(after["id"], symbol["id"]);
    let unknown = run(&mut s, "list_library_items", json!({ "kind": "nothing" })).unwrap_err();
    assert!(unknown.contains("nothing") && unknown.contains("title_block, plot_frame") && unknown.contains("dictionary"), "{unknown}");
    // A repeated symbol key: both entries are skipped, the others are still listed.
    let twin = s.project().unwrap().symbols.iter().find(|u| u.key == "user:x").unwrap().clone();
    s.project_mut().unwrap().symbols.push(twin);
    let repeated = run(&mut s, "list_library_items", json!({ "kind": "symbol" })).unwrap();
    assert_eq!(repeated["skipped"], json!([{ "kind": "symbol", "key": "user:x", "reason": "repeated_key" }, { "kind": "symbol", "key": "user:x", "reason": "repeated_key" }]));
    assert!(repeated["items"].as_array().unwrap().iter().all(|i| i["key"] != "user:x"));
    assert_eq!(repeated["items"].as_array().unwrap().len(), symbols["items"].as_array().unwrap().len() - 1);
}

#[test]
fn list_library_items_only_reads() {
    assert_eq!(crate::builtin::effect("list_library_items"), crate::Effect::Read);
    let mut s = demo_session();
    let before = s.project().unwrap().clone();
    run(&mut s, "list_library_items", json!({})).unwrap();
    assert!(*s.project().unwrap() == before);
}

// The by-name imports keep the project's newer revisions (3.13 PR 6).

use openecraft_core::engine::Origin;
use openecraft_core::forms::{Form, FormItem};
use openecraft_core::fsys::{Fs, MemoryFs};
use openecraft_core::geom::p;
use openecraft_core::sample::demo_project;
use openecraft_core::model::properties::PropDef;
use openecraft_core::properties::ObjectClass;
use openecraft_core::store::history::{Name, Writer};
use openecraft_core::store::layout::ProjectFolderStore;
use openecraft_core::store::{Changeset, ProjectStore};
use std::path::PathBuf;

/// A project folder on a memory file system holding `prj`, then `edits` of it, each saved with
/// a writer of revision lines: the file system, the folder and the project as saved last.
fn folder_with(name: &str, prj: Project, edits: &[&dyn Fn(&mut Project)]) -> (Fs, PathBuf, Project) {
    let fs: Fs = MemoryFs::shared();
    let manifest = PathBuf::from(format!("/mem/{name}/Plant.oecproj"));
    ProjectFolderStore::create_in(&fs, &manifest, &prj).unwrap();
    let mut prj = ProjectFolderStore::open_in(&fs, &manifest).unwrap().load().unwrap().project;
    let mut w = Writer::new(Origin::Cli, Name::Session("s".into())).with_record(Default::default());
    for edit in edits {
        let mut next = prj.clone();
        edit(&mut next);
        let mut store = ProjectFolderStore::open_in(&fs, &manifest).unwrap();
        store.load().unwrap();
        store.commit_with(&Changeset::between(Some(&prj), &next).unwrap(), Some(&mut w)).unwrap();
        prj = next;
    }
    (fs, manifest.parent().unwrap().to_path_buf(), prj)
}

fn block(name: &str, width: f32) -> Form {
    Form { name: name.into(), items: vec![FormItem::Line { a: p(0.0, 0.0), b: p(10.0, 0.0), width, color: None, dashed: false, show: Default::default() }] }
}

#[test]
fn a_form_library_with_an_older_revision_of_a_title_block_keeps_the_projects() {
    let mut prj = demo_project();
    prj.forms.title_blocks.push(block("TB", 0.1));
    let (fs, dir, prj) = folder_with("forms", prj, &[&|p| p.forms.title_blocks.iter_mut().find(|f| f.name == "TB").unwrap().items = block("TB", 0.2).items]);
    // The first revision and a new block: the old one is left out and named, the new one taken.
    let mut lib = FormLibrary { title_blocks: vec![block("TB", 0.1), block("New", 0.5)], ..Default::default() };
    let older = forms_without_older(&*fs, Some(&dir), &prj, &mut lib).unwrap();
    assert_eq!(older, vec!["title_block:TB".to_string()]);
    assert_eq!(lib.title_blocks.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["New"]);
    let mut merged = prj.clone();
    assert_eq!(forms::merge(&mut merged, lib).title_blocks, 1);
    assert_eq!(merged.forms.title_blocks.iter().find(|f| f.name == "TB").unwrap(), &block("TB", 0.2));
    // A revision the project does not know is newer: taken as before.
    let mut lib = FormLibrary { title_blocks: vec![block("TB", 0.3)], ..Default::default() };
    assert!(forms_without_older(&*fs, Some(&dir), &prj, &mut lib).unwrap().is_empty());
    assert_eq!(lib.title_blocks, [block("TB", 0.3)]);
    // A project not in a folder has no history: nothing is left out.
    let mut lib = FormLibrary { title_blocks: vec![block("TB", 0.1)], ..Default::default() };
    assert!(forms_without_older(&*fs, None, &prj, &mut lib).unwrap().is_empty());
    assert_eq!(lib.title_blocks.len(), 1);
}

fn zone(name: &str) -> properties::Library {
    properties::Library { properties: vec![PropDef { key: "user.zone".into(), name: name.into(), class: ObjectClass::Device, ..Default::default() }], ..Default::default() }
}

#[test]
fn a_property_library_with_an_older_revision_of_a_definition_keeps_the_projects() {
    let mut prj = demo_project();
    properties::merge_library(&mut prj, zone("Zone"));
    let (fs, dir, prj) = folder_with("properties", prj, &[&|p| {
        properties::merge_library(p, zone("Zone 2"));
    }]);
    let mut lib = zone("Zone");
    assert_eq!(properties_without_older(&*fs, Some(&dir), &prj, &mut lib).unwrap(), vec!["property:user.zone".to_string()]);
    assert!(lib.properties.is_empty());
    let mut lib = zone("Zone 3");
    assert!(properties_without_older(&*fs, Some(&dir), &prj, &mut lib).unwrap().is_empty());
    let mut merged = prj.clone();
    assert_eq!(properties::merge_library(&mut merged, lib), 1);
    assert_eq!(merged.property_db.properties.iter().find(|d| d.key == "user.zone").unwrap().name, "Zone 3");
}
