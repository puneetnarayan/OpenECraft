use super::*;
use crate::reports::table;
use openecraft_core::analysis::Analysis;
use openecraft_core::forms::{ReportColumn, ReportSort};
use openecraft_core::model::ReportKind;
use openecraft_core::sample::{demo_project, EXAMPLES};

fn col(header: &str, format: &str, width: f32) -> ReportColumn {
    ReportColumn { header: header.into(), format: format.into(), width, optional: false }
}

/// The table of contents as a definition.
fn table_of_contents() -> ReportDef {
    ReportDef {
        name: "table_of_contents".into(),
        root: ReportRoot::Page,
        columns: vec![
            col("Page", "page.name", 1.0),
            ReportColumn { optional: true, ..col("Document kind", "page.document", 1.0) },
            col("Description", "page.description", 4.0),
            col("Type", "page.type", 2.0),
            col("Devices", "page.symbols", 1.0),
        ],
        ..ReportDef::default()
    }
}

/// The equality harness of the plan (decision 5): a definition gives the table of the
/// report function, cell by cell, on the demo and on every example project.
fn assert_same(def: &ReportDef, kind: ReportKind) {
    let projects = std::iter::once(("demo", demo_project())).chain(EXAMPLES.iter().map(|e| (e.key, (e.build)())));
    for (name, prj) in projects {
        let old = table(&prj, &Analysis::build(&prj), kind);
        let new = run(&prj, def).unwrap();
        assert_eq!(new.headers, old.headers, "{name}: headers");
        assert_eq!(new.widths, old.widths, "{name}: widths");
        for (i, (a, b)) in new.rows.iter().zip(&old.rows).enumerate() {
            assert_eq!(a, b, "{name}: row {i}");
        }
        assert_eq!(new.rows.len(), old.rows.len(), "{name}: rows");
        assert_eq!(new.targets, old.targets, "{name}: targets");
    }
}

#[test]
fn the_table_of_contents_runs_from_a_definition_equal_to_its_function() {
    assert_same(&table_of_contents(), ReportKind::TableOfContents);
}

#[test]
fn a_filter_and_sorts_choose_and_order_the_rows() {
    let prj = demo_project();
    let def = ReportDef {
        filter: "page.symbols > 0".into(),
        sorts: vec![ReportSort { format: "page.symbols".into(), descending: true }],
        columns: vec![col("Page", "page.name", 1.0), col("Devices", "page.symbols", 1.0)],
        ..ReportDef::default()
    };
    let t = run(&prj, &def).unwrap();
    let counts: Vec<usize> = t.rows.iter().map(|r| r[1].parse().unwrap()).collect();
    assert!(!counts.is_empty() && counts.iter().all(|&n| n > 0));
    assert!(counts.windows(2).all(|w| w[0] >= w[1]), "{counts:?}");
    assert_eq!(counts.len(), prj.pages.iter().filter(|p| !p.symbols.is_empty()).count());
}

#[test]
fn a_format_that_does_not_parse_is_refused_and_an_empty_optional_column_left_out() {
    let prj = demo_project();
    let bad = ReportDef { columns: vec![col("Page", "page.name &", 1.0)], ..ReportDef::default() };
    assert!(run(&prj, &bad).is_err());
    let def = ReportDef { columns: vec![col("Page", "page.name", 0.0), ReportColumn { optional: true, ..col("Nothing", "\"\"", 1.0) }], ..ReportDef::default() };
    let t = run(&prj, &def).unwrap();
    assert_eq!(t.headers.len(), 1);
    assert_eq!(t.widths, vec![1.0]);
}
