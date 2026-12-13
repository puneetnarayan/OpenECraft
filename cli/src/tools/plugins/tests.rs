use crate::testing::*;
use crate::tools::{lookup, Entry};
use serde_json::json;

#[test]
fn plugins_are_listed_and_can_be_disabled() {
    let mut s = new_session();
    let out = run(&mut s, "plugins", json!({})).unwrap();
    let stats = out["plugins"].as_array().unwrap().iter().find(|p| p["id"] == "statistics").unwrap();
    assert_eq!(stats["enabled"], true);
    assert_eq!(stats["commands"], json!(["project_statistics"]));
    assert!(matches!(lookup(&s, "project_statistics"), Some(Entry::Plugin(_))));

    run(&mut s, "plugins", json!({ "disable": "statistics" })).unwrap();
    assert!(lookup(&s, "project_statistics").is_none());
    assert!(run(&mut s, "plugins", json!({ "enable": "nothing" })).is_err());
}

#[test]
fn plugin_commands_reports_and_exports_are_tools() {
    let mut s = new_session();
    run(&mut s, "new_project", json!({ "demo": true, "discard": true })).unwrap();
    let cmd = lookup(&s, "project_statistics").unwrap();
    let stats = crate::tools::call(&mut s, cmd, &Default::default()).unwrap();
    assert!(stats["pages"].as_u64().unwrap() > 0);
    let report = run(&mut s, "report", json!({ "kind": "project_statistics" })).unwrap();
    assert_eq!(report["headers"], json!(["Figure", "Count"]));
    let tags = run(&mut s, "export", json!({ "format": "device_tags" })).unwrap();
    assert!(tags.as_str().unwrap().lines().count() > 1);
}

struct PagePane;

impl openecraft_api::Plugin for PagePane {
    fn info(&self) -> openecraft_api::Info {
        openecraft_api::Info { id: "page_pane".into(), name: openecraft_api::Text::Borrowed("Page pane"), version: "1".into(), description: openecraft_api::Text::Borrowed("") }
    }

    fn register(&self, reg: &mut openecraft_api::Registry) -> Result<(), String> {
        reg.pane("page_count", "Pages", "How many pages", |prj| {
            let mut t = openecraft_api::Table::new(["Pages"]);
            t.push(vec![prj.pages.len().to_string()], None);
            Ok(t)
        });
        Ok(())
    }
}

#[test]
fn the_panes_of_plugins_are_listed_and_read_by_plugin_pane() {
    let mut s = new_session();
    s.plugins.add(&PagePane, openecraft_api::Origin::BuiltIn).unwrap();
    let out = run(&mut s, "plugins", json!({})).unwrap();
    let p = out["plugins"].as_array().unwrap().iter().find(|p| p["id"] == "page_pane").unwrap();
    assert_eq!(p["panes"], json!([{ "name": "page_count", "title": "Pages", "help": "How many pages" }]));
    run(&mut s, "new_project", json!({ "demo": true, "discard": true })).unwrap();
    let pages = s.project().unwrap().pages.len().to_string();
    let t = run(&mut s, "plugin_pane", json!({ "name": "page_count" })).unwrap();
    assert_eq!((t["headers"].clone(), t["rows"].clone()), (json!(["Pages"]), json!([[pages]])));
    assert!(run(&mut s, "plugin_pane", json!({ "name": "nothing" })).is_err());
}
