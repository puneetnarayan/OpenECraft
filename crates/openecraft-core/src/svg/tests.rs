use super::*;
use crate::geom::p;
use crate::model::*;

#[test]
fn symbol_bitmap_preserves_affine_corners_in_svg() {
    let image = ImageItem {
        file: crate::document::Document { name: "sample.png".into(), data: "AA==".to_string().into() },
        ..Default::default()
    };
    let corners = [p(12., 20.), p(12., 26.), p(8., 26.), p(8., 20.)];
    let svg = drawing_svg(30., 30., |draw| draw.image_quad(&image, &corners));
    assert!(svg.contains("matrix(0.000000 6.000000 -4.000000 0.000000 12.000000 20.000000)"));
    assert!(svg.contains("data:image/png;base64,AA=="));
}

#[test]
fn a_spline_is_written_as_cubic_curves() {
    let mut prj = Project::default();
    let id = prj.new_id();
    let pts = vec![p(20.0, 20.0), p(40.0, 30.0), p(60.0, 20.0)];
    prj.pages[0].shapes.push(Shape { id, kind: ShapeKind::Polyline, pts, spline: true, ..Default::default() });
    let svg = page_svg_with(&prj, &crate::analysis::Analysis::build(&prj), 0);
    let path = svg.lines().find(|l| l.starts_with("<path d=\"M20.00,20.00 C")).unwrap_or_else(|| panic!("{svg}"));
    // One curve per pair of neighbouring points, ending at the points.
    assert_eq!(path.matches(" C").count(), 2, "{path}");
    assert!(path.contains(" 40.00,30.00 C") && path.contains(" 60.00,20.00\""), "{path}");
    assert!(path.contains("fill=\"none\""), "{path}");
    // Closed and filled: a closed path, filled.
    let s = &mut prj.pages[0].shapes[0];
    (s.kind, s.fill) = (ShapeKind::Polygon, true);
    let svg = page_svg_with(&prj, &crate::analysis::Analysis::build(&prj), 0);
    let paths: Vec<&str> = svg.lines().filter(|l| l.starts_with("<path d=\"M20.00,20.00 C")).collect();
    assert_eq!(paths.len(), 2, "the fill and the outline: {paths:?}");
    assert!(paths.iter().all(|l| l.contains(" Z\"") && l.matches(" C").count() == 3), "{paths:?}");
    assert!(!paths[0].contains("fill=\"none\""), "{paths:?}");
}

#[test]
fn arrow_heads_are_written_as_polygons_beside_the_line() {
    let mut prj = Project::default();
    let id = prj.new_id();
    prj.pages[0].shapes.push(Shape { id, a: p(20.0, 20.0), b: p(60.0, 20.0), start_arrow: LineEnd::Open, end_arrow: LineEnd::Filled, ..Default::default() });
    let svg = page_svg_with(&prj, &crate::analysis::Analysis::build(&prj), 0);
    assert!(svg.contains("<polyline points=\"22.50,19.17 20.00,20.00 22.50,20.83\" fill=\"none\""), "{svg}");
    let filled: Vec<&str> = svg.lines().filter(|l| l.starts_with("<polygon points=\"57.50,20.83 60.00,20.00 57.50,19.17\"")).collect();
    assert_eq!(filled.len(), 2, "the fill and the outline: {svg}");
    assert!(svg.contains("<line x1=\"20.00\" y1=\"20.00\" x2=\"57.50\" y2=\"20.00\""), "{svg}");
}

#[test]
fn a_line_type_of_the_table_is_written_as_its_strokes() {
    let mut prj = Project::default();
    prj.line_types.push(crate::graphics::LineTypeDef { name: "Long".into(), pattern: vec![3.0, -1.0], ..Default::default() });
    let id = prj.new_id();
    prj.pages[0].shapes.push(Shape { id, a: p(20.0, 20.0), b: p(60.0, 20.0), line_type: "Long".into(), dashed: true, ..Default::default() });
    let svg = page_svg_with(&prj, &crate::analysis::Analysis::build(&prj), 0);
    assert!(svg.contains("<polyline points=\"20.00,20.00 23.00,20.00\""), "{svg}");
    assert!(svg.contains("<polyline points=\"56.00,20.00 59.00,20.00\""), "{svg}");
}
