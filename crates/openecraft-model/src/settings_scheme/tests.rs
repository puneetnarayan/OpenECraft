use super::*;

#[test]
fn the_layers_carry_the_line_types_they_name() {
    let mut a = Project::default();
    a.line_types.push(LineTypeDef { name: "Phantom".into(), pattern: vec![10.0, -2.0], color_index: 3, ..Default::default() });
    a.layers.push(Layer { line_type_name: "Phantom".into(), ..Layer::new("Hidden") });
    let json = export_layers(&a);
    let mut b = Project::default();
    b.line_types.push(LineTypeDef { name: "Phantom".into(), pattern: vec![1.0, -1.0], ..Default::default() });
    assert_eq!(apply(&mut b, &json).unwrap(), vec!["Line types", "Layers"]);
    assert_eq!(b.line_types, a.line_types, "the entry of the file replaces the one of its name");
    assert_eq!(b.layers[0].line_type_name, "Phantom");
    // Without a table the file is written as before.
    assert!(!export_layers(&Project::default()).contains("line_types"));
}
