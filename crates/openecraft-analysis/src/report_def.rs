//! Reports built from formats (roadmap 3.20, `docs/roadmap/plans/3-20-report-definitions.md`):
//! a [`ReportDef`] gives the same [`Table`] as a report function.

use openecraft_core::block_format::{self, describe, evaluate_text};
use openecraft_core::format_lang::Value;
use openecraft_core::forms::{ReportDef, ReportRoot};
use openecraft_core::model::{natural_cmp, Project};
use openecraft_core::properties::Object;
use openecraft_core::table::Table;
use std::cmp::Ordering;

/// The table of a report definition; a format that does not parse is refused.
pub fn run(prj: &Project, def: &ReportDef) -> Result<Table, String> {
    let formats = std::iter::once(&def.filter).chain(def.sorts.iter().map(|s| &s.format)).chain(def.columns.iter().map(|c| &c.format));
    for f in formats.filter(|f| !f.trim().is_empty()) {
        block_format::parse(f).map_err(|e| describe(f, &e))?;
    }
    let eval = |obj: &Object, text: &str| -> Value {
        match evaluate_text(prj, obj, text) {
            Ok(c) => c.value,
            Err(e) => Value::Error(describe(text, &e)),
        }
    };
    let mut rows = objects(prj, def.root)
        .into_iter()
        .filter(|(obj, _)| def.filter.trim().is_empty() || eval(obj, &def.filter).truth())
        .map(|(obj, target)| {
            let keys = def.sorts.iter().map(|s| eval(&obj, &s.format)).collect();
            (obj, target, keys)
        })
        .collect::<Vec<(Object, Option<(usize, u64)>, Vec<Value>)>>();
    rows.sort_by(|a, b| {
        def.sorts.iter().zip(a.2.iter().zip(&b.2)).map(|(s, (x, y))| if s.descending { compare(y, x) } else { compare(x, y) }).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
    });
    let cells: Vec<Vec<String>> = rows.iter().map(|(obj, _, _)| def.columns.iter().map(|c| if c.format.trim().is_empty() { String::new() } else { eval(obj, &c.format).text() }).collect()).collect();
    let shown: Vec<usize> = (0..def.columns.len()).filter(|&i| !def.columns[i].optional || cells.iter().any(|r| !r[i].is_empty())).collect();
    let mut t = Table::new(shown.iter().map(|&i| def.columns[i].header.clone()));
    t.widths = shown.iter().map(|&i| if def.columns[i].width > 0.0 { def.columns[i].width } else { 1.0 }).collect();
    for ((_, target, _), row) in rows.iter().zip(cells) {
        t.push(shown.iter().map(|&i| row[i].clone()).collect(), *target);
    }
    Ok(t)
}

/// The objects of a kind in the order of the project, each with the place a row jumps to.
fn objects(prj: &Project, root: ReportRoot) -> Vec<(Object, Option<(usize, u64)>)> {
    match root {
        ReportRoot::Page => prj.pages.iter().enumerate().map(|(i, p)| (Object::Page(p.id), Some((i, 0)))).collect(),
        ReportRoot::Function => prj.pages.iter().enumerate().flat_map(|(i, p)| p.symbols.iter().map(move |s| (Object::Function(s.id), Some((i, s.id))))).collect(),
        ReportRoot::Device => prj.all_tags().into_iter().map(|t| (Object::Device(t), None)).collect(),
        ReportRoot::Cable => prj.cables.iter().map(|c| (Object::Cable(c.tag.clone()), None)).collect(),
        ReportRoot::Part => prj.parts.iter().map(|p| (Object::Part(p.number.clone()), None)).collect(),
    }
}

/// Numbers by value, everything else by its text in natural order.
fn compare(a: &Value, b: &Value) -> Ordering {
    match (a.num(), b.num()) {
        (Ok(x), Ok(y)) => x.total_cmp(&y),
        _ => natural_cmp(&a.text(), &b.text()),
    }
}

#[cfg(test)]
mod tests;
