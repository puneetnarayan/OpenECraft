//! Plan 3.25: what the analysis reads is in the page files, so the graphics files of a
//! project (`openecraft_core::storage::graphics`) change none of its results.

use openecraft_analysis::{checked_analysis, reports};
use openecraft_core::document::Document;
use openecraft_core::model::{Dimension, ImageItem, Page, PageKind, Project, ReportId, Shape};
use openecraft_core::sample::{demo_project, EXAMPLES};
use openecraft_core::storage::{self, graphics};

#[test]
fn the_analysis_equals_the_analysis_without_the_graphics_files() {
    let mut drawn = 0;
    for prj in std::iter::once(demo_project()).chain(EXAMPLES.iter().map(|e| (e.build)())).map(with_drawing) {
        let name = prj.info.name.clone();
        let mut files = storage::split(&prj).unwrap();
        let before = files.len();
        files.retain(|path, _| !path.ends_with(graphics::EXT));
        drawn += before - files.len();
        let (bare, _) = storage::join(&files).unwrap();
        let (mut a, mut b) = (checked_analysis(&prj), checked_analysis(&bare));
        assert!(a.netlist == b.netlist && a.open == b.open, "netlist of {name}");
        assert!(a.index == b.index, "index of {name}");
        assert!(a.connections == b.connections && a.ends == b.ends, "connections of {name}");
        assert!(a.wiring == b.wiring && a.open_wires == b.open_wires && a.duct_fill == b.duct_fill, "wiring of {name}");
        assert!(a.routing == b.routing && a.field == b.field, "routing of {name}");
        assert!(a.issues == b.issues, "issues of {name}");
        // Not the revision marks nor their report: they compare whole pages with the released
        // revision, drawing included (docs/architecture/storage.md).
        let all = reports::builtin();
        a.set_reports(all.iter().cloned());
        b.set_reports(all.iter().cloned());
        for r in all.iter().filter(|r| !r.name.starts_with("revision")) {
            assert!(a.report(&prj, ReportId::new(&r.name)) == b.report(&bare, ReportId::new(&r.name)), "report {} of {name}", r.name);
        }
    }
    assert!(drawn > 0, "the samples have drawn content");
}

/// The samples draw nothing: a line, a dimension and a picture on every page, and a document page.
fn with_drawing(mut prj: Project) -> Project {
    for i in 0..prj.pages.len() {
        let ids = [prj.new_id(), prj.new_id(), prj.new_id()];
        let pg = &mut prj.pages[i];
        pg.graphics_mut().shapes_mut().push(Shape { id: ids[0], ..Default::default() });
        pg.graphics_mut().dimensions_mut().push(Dimension { id: ids[1], ..Default::default() });
        pg.graphics_mut().images_mut().push(ImageItem { id: ids[2], file: Document::new("photo.png", b"png bytes"), ..Default::default() });
    }
    let id = prj.new_id();
    let mut doc = Page::new(id, "D1", "Data sheet", PageKind::Document);
    *doc.graphics_mut().document_mut() = Some(Document::new("sheet.pdf", b"%PDF-1.4 test"));
    prj.pages.push(doc);
    prj
}
