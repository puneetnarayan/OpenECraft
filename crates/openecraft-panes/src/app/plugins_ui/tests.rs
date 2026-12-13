use super::*;
use openecraft_api::{Info, Origin, Plugin, Plugins, Registry, Text};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Counted(Arc<AtomicUsize>);

impl Plugin for Counted {
    fn info(&self) -> Info {
        Info { id: "counted".into(), name: Text::Borrowed("Counted"), version: "1".into(), description: Text::Borrowed("") }
    }

    fn register(&self, reg: &mut Registry) -> Result<(), String> {
        let runs = self.0.clone();
        reg.pane("runs", "Runs", "", move |_| {
            runs.fetch_add(1, Ordering::SeqCst);
            Ok(Table::new(["Runs"]))
        });
        Ok(())
    }
}

#[test]
fn a_plugin_pane_is_made_again_only_when_the_project_changes() {
    let runs = Arc::new(AtomicUsize::new(0));
    let mut plugins = Plugins::default();
    plugins.add(&Counted(runs.clone()), Origin::BuiltIn).unwrap();
    let (prj, mut st, ctx) = (openecraft_core::sample::demo_project(), PluginsUi::default(), egui::Context::default());
    let mut draw = |rev: u64| {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            plugin_panes(ui, &mut st, &plugins, &prj, rev);
        })
        .drop_without_applying_deltas();
    };
    draw(1);
    draw(1);
    assert_eq!(runs.load(Ordering::SeqCst), 1, "the same revision keeps the table");
    draw(2);
    assert_eq!(runs.load(Ordering::SeqCst), 2, "a new revision makes it again");
}
