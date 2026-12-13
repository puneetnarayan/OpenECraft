use super::*;

fn drawn() -> Page {
    let mut pg = Page::default();
    pg.shapes.push(Shape { id: 1, ..Default::default() });
    pg.dimensions.push(Dimension { id: 5, ..Default::default() });
    pg.images.push(ImageItem { id: 2, ..Default::default() });
    pg.ref_drawings.push(RefDrawing { id: 3, ..Default::default() });
    pg.document = Some(Document { name: "a.pdf".into(), ..Default::default() });
    pg
}

#[test]
fn graphics_read_every_drawn_field() {
    let pg = drawn();
    let g = pg.graphics();
    assert_eq!(g.document().map(|d| d.name.as_str()), Some("a.pdf"));
    assert_eq!(g.shapes().iter().map(|s| s.id).collect::<Vec<_>>(), [1]);
    assert_eq!(g.dimensions().iter().map(|d| d.id).collect::<Vec<_>>(), [5]);
    assert_eq!(g.images().iter().map(|i| i.id).collect::<Vec<_>>(), [2]);
    assert_eq!(g.ref_drawings().iter().map(|r| r.id).collect::<Vec<_>>(), [3]);
    assert!(!g.is_empty());
}

#[test]
fn graphics_mut_writes_the_page() {
    let mut pg = drawn();
    pg.graphics_mut().shapes_mut().push(Shape { id: 4, ..Default::default() });
    pg.graphics_mut().dimensions_mut().clear();
    pg.graphics_mut().images_mut().clear();
    let refs = pg.graphics_mut().ref_drawings_mut();
    refs.clear();
    *pg.graphics_mut().document_mut() = None;
    assert_eq!(pg.shapes.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 4]);
    assert!(pg.dimensions.is_empty() && pg.images.is_empty() && pg.ref_drawings.is_empty() && pg.document.is_none());
    pg.graphics_mut().shapes_mut().clear();
    assert!(!pg.has_graphics(), "nothing drawn is left");
}

#[test]
fn loaded_graphics_are_ready_and_loaded() {
    let pg = drawn();
    assert_eq!(pg.graphics_ready(), Some(pg.graphics()));
    assert_eq!(pg.graphics_if_loaded(), Some(pg.graphics()));
    assert_eq!(pg.with_graphics(|g| g.shapes().len() + g.images().len()), 2);
}

#[test]
fn graphics_compare_the_drawn_fields_only() {
    let (a, mut b) = (drawn(), drawn());
    b.name = "Other".into();
    b.texts.push(Default::default());
    assert_eq!(a.graphics(), b.graphics());
    b.graphics_mut().shapes_mut()[0].id = 9;
    assert_ne!(a.graphics(), b.graphics());
}

#[test]
fn a_page_has_graphics_when_any_drawn_field_holds_something() {
    assert!(!Page::default().has_graphics());
    assert!(Page::default().graphics().is_empty());
    let only = |f: fn(&mut Page)| {
        let mut pg = Page::default();
        f(&mut pg);
        pg.has_graphics()
    };
    assert!(only(|p| p.document = Some(Document::default())));
    assert!(only(|p| p.shapes.push(Shape::default())));
    assert!(only(|p| p.dimensions.push(Dimension::default())));
    assert!(only(|p| p.images.push(ImageItem::default())));
    assert!(only(|p| p.ref_drawings.push(RefDrawing::default())));
    // Engineering alone is no drawn content.
    assert!(!only(|p| p.texts.push(Default::default())));
}

#[test]
fn assign_copies_every_drawn_field() {
    let from = drawn();
    let mut pg = Page { name: "2".into(), ..Default::default() };
    pg.texts.push(Default::default());
    pg.graphics_mut().assign(from.graphics());
    assert_eq!(pg.graphics(), from.graphics());
    assert_eq!((pg.name.as_str(), pg.texts.len()), ("2", 1), "the engineering stays");
    pg.graphics_mut().assign(Page::default().graphics());
    assert!(!pg.has_graphics());
}

#[test]
fn the_parts_follow_the_names_of_the_fields() {
    let shown = format!("{:?}", drawn().graphics());
    let at: Vec<usize> = PageGraphics::FIELDS.iter().map(|f| shown.find(&format!("{f}: ")).unwrap_or_else(|| panic!("{f} in {shown}"))).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{shown}");
    assert!(shown.contains("a.pdf"));
}

#[test]
fn the_same_engineering_leaves_the_drawn_fields_out() {
    let (drawn, plain) = (drawn(), Page::default());
    assert!(drawn.same_engineering(&plain) && plain.same_engineering(&drawn) && drawn != plain);
    let mut other = plain.clone();
    other.texts.push(Default::default());
    assert!(!drawn.same_engineering(&other));
    other = plain.clone();
    other.other = "#A".into();
    assert!(!plain.same_engineering(&other), "the other aspect is compared too");
}

/// Every field of `Page` has a side, and the drawn side is the one list of them. A new field
/// does not compile here until it is listed: as drawn it has to be one of
/// `PageGraphics::FIELDS` (and so of `Graphics` and the graphics file, whose test in
/// openecraft-core, storage/graphics, compares them); `same_engineering` leaves out exactly
/// the drawn fields and compares every other one.
#[test]
fn every_page_field_has_a_side() {
    macro_rules! sides {
        ($($field:ident: $side:literal),* $(,)?) => {{
            let Page { $($field: _),* } = Page::default();
            vec![$((stringify!($field), $side)),*]
        }};
    }
    let sides = sides!(
        id: "engineering",
        name: "engineering",
        description: "engineering",
        section: "engineering",
        assignment: "engineering",
        function: "engineering",
        installation: "engineering",
        location: "engineering",
        other: "engineering",
        product: "engineering",
        designation: "engineering",
        locked: "engineering",
        generated: "engineering",
        condition: "engineering",
        title_block: "engineering",
        frame: "engineering",
        scale: "engineering",
        grid: "engineering",
        document: "graphics",
        kind: "engineering",
        plan: "engineering",
        model: "engineering",
        report: "engineering",
        symbols: "engineering",
        wires: "engineering",
        texts: "engineering",
        shapes: "graphics",
        dimensions: "graphics",
        images: "graphics",
        ref_drawings: "graphics",
        conn_defs: "engineering",
        cable_defs: "engineering",
        junctions: "engineering",
        values: "engineering",
        macro_boxes: "engineering",
        structure_boxes: "engineering",
        regions: "engineering",
        moved_lines: "engineering",
        extra: "engineering",
    );
    assert!(sides.iter().all(|(_, side)| ["engineering", "graphics"].contains(side)), "{sides:?}");
    let side = |name: &str| sides.iter().filter(|(_, s)| *s == name).map(|(f, _)| *f).collect::<Vec<_>>();
    let (engineering, drawn) = (side("engineering"), side("graphics"));
    assert_eq!(drawn, PageGraphics::FIELDS, "a drawn field without an accessor of `PageGraphics`");
    // `same_engineering` names every field (it does not compile otherwise): the ones it binds
    // to `_` are the drawn ones, and it compares each of the others with the other page's.
    let text = include_str!("../page_graphics.rs");
    let body: Vec<&str> = text[text.find("pub fn same_engineering(").unwrap()..].lines().map(str::trim_end).take_while(|l| *l != "    }").collect();
    let left_out: Vec<&str> = body.iter().filter_map(|l| l.trim().strip_suffix(": _,")).collect();
    assert_eq!(left_out, drawn, "`same_engineering` leaves out a field that is not drawn, or compares a drawn one");
    for field in engineering {
        let compared = body.iter().any(|l| l.ends_with(&format!("== other.{field}")));
        assert!(compared, "`same_engineering` does not compare {field}");
    }
}
