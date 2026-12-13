use super::*;
// uses of the module

#[test]
fn device_tag_field_applies_a_complete_tag_once() {
    let here = Dt { function: "A1".into(), ..Default::default() };
    // Typed relative to the page: the page structure completes it.
    assert_eq!(tag_edit("-K2", "=A1-K1", &here, false), TagEdit::Move("=A1-K2".into()));
    assert_eq!(tag_edit(" -K2 ", "=A1-K1", &here, false), TagEdit::Move("=A1-K2".into()));
    // The same device, Esc and an empty field change nothing.
    assert_eq!(tag_edit("-K1", "=A1-K1", &here, false), TagEdit::Keep);
    assert_eq!(tag_edit("-K2", "=A1-K1", &here, true), TagEdit::Keep);
    assert_eq!(tag_edit("", "=A1-K1", &here, false), TagEdit::Keep);
    assert_eq!(tag_edit("  ", "", &here, false), TagEdit::Keep);
    // Another structure typed in full is kept.
    assert_eq!(tag_edit("=B2-K1", "=A1-K1", &here, false), TagEdit::Move("=B2-K1".into()));
}

#[test]
fn device_tag_note_warns_of_an_empty_tag() {
    let here = Dt::default();
    let idx = Index::default();
    assert!(tag_note_of("", "-K1", &here, &idx).is_some_and(|(_, error)| error));
    assert!(tag_note_of("-K1", "-K1", &here, &idx).is_none());
    assert!(tag_note_of("-K9", "-K1", &here, &idx).is_some_and(|(_, error)| !error));
}

#[test]
fn connection_point_fields_fit_their_designations() {
    // One connection point (a device connection point): as wide as the other fields,
    // wider for a longer designation (padding 6: 12 points of frame, 2 for the cursor).
    assert_eq!(pin_column_widths(&[40.0], 6.0, 60.0), [120.0]);
    assert_eq!(pin_column_widths(&[150.0], 6.0, 60.0), [164.0]);
    // Several: short pins keep the narrow fields of the rows of four, longer ones
    // grow with their text up to a quarter of the row, never below two characters.
    assert_eq!(pin_column_widths(&[12.0, 45.0, 300.0], 6.0, 100.0), [32.0, 59.0, 100.0]);
    assert_eq!(pin_column_widths(&[45.0, 8.0], 6.0, 20.0), [32.0, 32.0]);
    // A larger padding (tablet mode) widens the fields by its frame.
    assert_eq!(pin_column_widths(&[45.0, 8.0], 12.0, 100.0), [71.0, 44.0]);
}

#[test]
fn connection_point_fields_line_up_in_columns() {
    // `1, 2, X2:15, 4 / 5, X4.24V, 7, 8`: one width per column, the widest of it.
    let widths = pin_column_widths(&[8.0, 8.0, 40.0, 8.0, 8.0, 50.0, 8.0, 8.0, 30.0], 6.0, 100.0);
    assert_eq!(widths, [44.0, 64.0, 54.0, 32.0]);
}

#[test]
fn a_long_designation_gets_a_field_wide_enough() {
    // `X4.24V` in the editor's body font is wider than the old fixed 32 points; its
    // text area (the field less the frame of the button padding on both sides) holds
    // it with the editor's spacing and with the larger one of tablet mode.
    let ctx = egui::Context::default();
    openecraft_shell::style::apply(&ctx);
    for tablet in [false, true] {
        openecraft_shell::style::touch(&ctx, tablet);
        let (mut width, mut padding) = (0.0, 0.0);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = egui::TextStyle::Body.resolve(ui.style());
            width = ui.painter().layout_no_wrap("X4.24V".into(), font, egui::Color32::WHITE).size().x;
            padding = ui.spacing().button_padding.x;
        })
        .drop_without_applying_deltas();
        assert!(width > 20.0, "{width}");
        let fields = pin_column_widths(&[8.0, width], padding, 200.0);
        assert!(fields[1] - 2.0 * padding > width, "{tablet}: {fields:?} {width}");
        assert!(pin_column_widths(&[width], padding, 200.0)[0] >= 120.0);
    }
}

fn app() -> (App, egui::Context) {
    let ctx = egui::Context::default();
    let mut app = App::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    app.session = crate::session::Session::new(openecraft_core::sample::demo_project(), None);
    app.set_workspace(crate::workspaces::Workspace::Schematic);
    (app, ctx)
}

/// One frame of the pane for the selection of the app.
fn draw(app: &mut App, ctx: &egui::Context) {
    // The pointer moves over the pane: a frame with input, as the user makes them.
    let events = vec![egui::Event::PointerMoved(egui::pos2(100., 100.))];
    ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500., 900.))), events, ..Default::default() }, |ui| {
        let idx = std::mem::take(&mut app.session.index);
        egui::ScrollArea::vertical().show(ui, |ui| app.properties(ui, &idx));
        app.session.index = idx;
    })
    .drop_without_applying_deltas();
}

/// The ids selected: the first symbol with the tag, the wires of the cable, ...
fn select(app: &mut App, ids: &[u64]) {
    app.editor.selection = ids.iter().copied().collect();
}

#[test]
fn showing_the_pane_writes_nothing() {
    let (mut app, ctx) = app();
    let prj = &app.session.prj;
    let page = prj.pages.iter().position(|pg| pg.symbols.iter().any(|s| s.tag == "-K1") && pg.wires.iter().any(|w| w.cable == "-W1")).unwrap_or(1);
    let symbols: Vec<u64> = prj.pages[page].symbols.iter().filter(|s| !s.tag.is_empty()).map(|s| s.id).collect();
    let wires: Vec<u64> = prj.pages[page].wires.iter().map(|w| w.id).collect();
    let cabled: Vec<u64> = prj.pages[page].wires.iter().filter(|w| !w.cable.is_empty()).map(|w| w.id).collect();
    let before = Project::clone(&app.session.prj);
    app.session.page = page;
    let mut selections: Vec<Vec<u64>> = vec![Vec::new(), cabled.clone(), wires.iter().copied().take(3).collect(), symbols.iter().copied().take(2).collect()];
    selections.extend(symbols.iter().map(|&id| vec![id]));
    selections.extend(wires.iter().take(8).map(|&id| vec![id]));
    for selection in selections {
        select(&mut app, &selection);
        for tab in [PropTab::Device, PropTab::Display, PropTab::Parts, PropTab::Properties, PropTab::Connections] {
            app.props_tab = tab;
            // Twice: the second frame sees what the first one left behind.
            draw(&mut app, &ctx);
            draw(&mut app, &ctx);
            assert!(!app.session.has_open_ops(), "{selection:?} {tab:?}");
        }
    }
    assert_eq!(Project::clone(&app.session.prj), before);
    assert!(!app.session.can_undo());
}

#[test]
fn showing_the_pane_writes_nothing_in_a_project_with_numbers_that_are_not_numbers() {
    let (mut app, ctx) = app();
    let mut prj = Project::clone(&app.session.prj);
    let page = 1;
    prj.pages[page].symbols[0].pos = openecraft_core::geom::p(f32::NAN, 0.0);
    let (wire, symbol) = (prj.pages[page].wires[0].id, prj.pages[page].symbols.iter().find(|s| !s.tag.is_empty()).unwrap().id);
    prj.pages[page].wires[0].core_offset = Some(openecraft_core::geom::p(f32::NAN, 1.0));
    app.session = crate::session::Session::new(prj, None);
    app.session.page = page;
    for id in [wire, symbol] {
        select(&mut app, &[id]);
        for tab in [PropTab::Device, PropTab::Properties] {
            app.props_tab = tab;
            draw(&mut app, &ctx);
            draw(&mut app, &ctx);
            assert!(!app.session.has_open_ops(), "{id} {tab:?}");
        }
    }
    assert!(!app.session.can_undo());
}

#[test]
fn the_pane_with_the_devices_and_properties_plugins_off_writes_nothing_and_draws() {
    let (mut app, ctx) = app();
    app.plugins.set_enabled("devices", false);
    app.plugins.set_enabled("properties", false);
    let prj = &app.session.prj;
    let (page, id) = prj.pages.iter().enumerate().find_map(|(i, pg)| pg.symbols.iter().find(|s| s.tag == "-K1").map(|s| (i, s.id))).unwrap();
    let before = Project::clone(prj);
    app.session.page = page;
    select(&mut app, &[id]);
    for tab in [PropTab::Device, PropTab::Properties] {
        app.props_tab = tab;
        draw(&mut app, &ctx);
        draw(&mut app, &ctx);
    }
    assert!(!app.session.has_open_ops() && !app.session.can_undo());
    assert_eq!(Project::clone(&app.session.prj), before);
}

/// Terminal 1 shows itself and the terminals after it in the strip in its number and connection
/// point fields (#796); showing them, with designations set on the others, writes nothing.
#[test]
fn the_connection_points_of_the_following_terminals_are_shown_without_writing() {
    let (mut app, ctx) = app();
    let list = openecraft_core::strips::terminals(&app.session.prj, "-X1");
    assert!(list.len() > 2);
    let mut prj = Project::clone(&app.session.prj);
    for t in &list[1..] {
        prj.pages[t.page].symbols[t.sym].pins = vec!["a".into(), "b".into()];
    }
    app.session = crate::session::Session::new(prj, None);
    let before = Project::clone(&app.session.prj);
    app.session.page = list[0].page;
    select(&mut app, &[list[0].id]);
    app.props_tab = PropTab::Device;
    draw(&mut app, &ctx);
    draw(&mut app, &ctx);
    assert!(!app.session.has_open_ops());
    assert_eq!(Project::clone(&app.session.prj), before);
    assert!(!app.session.can_undo());
}

#[test]
fn the_designations_of_a_strip_are_one_text_with_a_mark_between_terminals() {
    let pins = |v: &[&str]| v.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    let strip = [pins(&["a", "b"]), pins(&["a", ""]), pins(&["", ""])];
    let text = strip_pins_text(strip.iter().map(Vec::as_slice));
    assert_eq!(text, "a/b ¶ a/ ¶ ");
    assert_eq!(parse_strip_pins(&text, 3), [pins(&["a", "b"]), pins(&["a", ""]), pins(&[])]);
    // `|` separates terminals too; a terminal left out gets none, one too many is dropped.
    assert_eq!(parse_strip_pins("a / b | c/d", 3), [pins(&["a", "b"]), pins(&["c", "d"]), pins(&[])]);
    assert_eq!(parse_strip_pins("a/b¶c/d¶e/f", 2), [pins(&["a", "b"]), pins(&["c", "d"])]);
}

/// What was typed into the strip fields of terminal 1 and not applied by Enter (the
/// selection went to another symbol) is applied once when the pane shows that symbol.
#[test]
fn a_strip_text_typed_without_enter_is_applied_when_the_selection_changes() {
    let (mut app, ctx) = app();
    let list = openecraft_core::strips::terminals(&app.session.prj, "-X1");
    let (first, other) = (&list[0], &list[list.len() - 1]);
    ctx.data_mut(|d| d.insert_temp(StripSlot::Pins.id(), (first.id, "a/b ¶ c/d".to_string())));
    app.session.page = other.page;
    select(&mut app, &[other.id]);
    app.props_tab = PropTab::Device;
    draw(&mut app, &ctx);
    let pins = |t: &openecraft_core::strips::Terminal| app.session.prj.pages[t.page].symbols[t.sym].pins.clone();
    assert_eq!((pins(&list[0]), pins(&list[1])), (vec!["a".to_string(), "b".to_string()], vec!["c".to_string(), "d".to_string()]));
    assert!(ctx.data(|d| d.get_temp::<(u64, String)>(StripSlot::Pins.id())).is_none(), "handed over once");
    assert!(app.session.can_undo());
}
