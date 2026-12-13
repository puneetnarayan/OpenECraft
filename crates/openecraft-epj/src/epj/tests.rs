use super::*;

#[test]
fn page_names_are_numbers_with_sub_pages_and_unique() {
    let page = |id: &str, sub: &str| xml::parse(&format!("<O4 A1101=\"{id}\" A1102=\"{sub}\"/>")).unwrap();
    let mut used = BTreeSet::new();
    assert_eq!(page_name(&page("1 1:7", ""), &mut used), ("7".into(), false));
    assert_eq!(page_name(&page("1 1:7", "a"), &mut used), ("7.a".into(), false));
    // The same number again, in whatever structure: the number with a count.
    assert_eq!(page_name(&page("1 1:7", ""), &mut used), ("7_2".into(), true));
    assert_eq!(page_name(&page("2 5:7", ""), &mut used), ("7_3".into(), true));
    assert_eq!(page_name(&page("", ""), &mut used), ("1".into(), false));
}

#[test]
fn the_header_ends_before_the_first_library() {
    let text = "<?xml version=\"1.0\"?>\n<EplanPxfRoot Type=\"Project\">\n <ESymLib Name=\"A\" ID=\"0\"/>\n <O76 A1426=\"5\"/>\n <O46 A1=\"46/1\"/>\n <ESymLib Name=\"late\" ID=\"9\"/>\n</EplanPxfRoot>";
    let header = header(text).unwrap();
    assert_eq!(header.all("ESymLib").count(), 1);
    assert_eq!(header.all("O76").count(), 1);
}

#[test]
fn the_header_stop_is_a_whole_record_name() {
    // `<O45` and `<O4` + digits are other records: only `<O4 ` stops the header.
    let text = "<EplanPxfRoot Type=\"Project\"><ESymLib Name=\"A\" ID=\"0\"/><O76 A1426=\"5\"/><O461 A1=\"x\"/><ESymLib Name=\"B\" ID=\"1\"/><O4 A1=\"4/1\"/><ESymLib Name=\"C\" ID=\"2\"/></EplanPxfRoot>";
    assert_eq!(header(text).unwrap().all("ESymLib").count(), 2);
}

#[test]
fn a_form_has_its_size_in_millimetres() {
    let text = "<O21 A902=\"F1\"><P11 P12033=\"420\" P12034=\"297\"/></O21><O21 A902=\"empty\"/><O21 A902=\"G\"><P11 P12033=\"594\" P12034=\"420\"/></O21><O21 A902=\"none\"><P11/></O21>";
    let forms = forms(text);
    assert_eq!(forms.get("F1"), Some(&(420.0, 297.0)));
    assert_eq!(forms.get("G"), Some(&(594.0, 420.0)));
    assert_eq!(forms.len(), 2);
}

#[test]
fn the_sheet_is_the_form_times_the_scale() {
    let forms = BTreeMap::from([("F".to_string(), (420.0, 297.0))]);
    let page = |p11: &str| xml::parse(&format!("<O4><P11 {p11}/></O4>")).unwrap();
    assert_eq!(sheet(&page("P11016=\"F\""), &forms), Some((420.0, 297.0)));
    assert_eq!(sheet(&page("P11016=\"F\" P11048=\"1.2\""), &forms), Some((504.0, 356.4)));
    assert_eq!(sheet(&page("P11016=\"other\""), &forms), None);
    assert_eq!(sheet(&page(""), &forms), None);
}

#[test]
fn a_function_is_tagged_by_its_designation() {
    let function = |inner: &str| xml::parse(&format!("<O17>{inner}</O17>")).unwrap();
    assert_eq!(ema::designation_of(&function("<P150 P20013=\"K\" P20014=\"11\"/>")), "-K11");
    // Not numbered, unknown letters, no designation: no tag.
    assert_eq!(ema::designation_of(&function("<P150 P20013=\"K\"/>")), "");
    assert_eq!(ema::designation_of(&function("<P150 P20013=\"?K\" P20014=\"1\"/>")), "");
    assert_eq!(ema::designation_of(&function("")), "");
    // The second designation of the function is used when the first one has none.
    assert_eq!(ema::designation_of(&function("<P150 P20013=\"K\"/><P144 P20013=\"Q\" P20014=\"2\"/>")), "-Q2");
}

#[test]
fn a_function_names_its_parts_with_their_counts() {
    let function = |inner: &str| xml::parse(&format!("<O17>{inner}</O17>")).unwrap();
    let el = function(r#"<P11 P20100_2="ACME.B-2" P20100_1="ACME.A-1" P20101_1="3" P20100_3=" "/>"#);
    let pairs: Vec<(String, u32)> = ema::part_refs(&el).into_iter().map(|r| (r.number, r.count)).collect();
    assert_eq!(pairs, [("ACME.A-1".to_string(), 3), ("ACME.B-2".to_string(), 1)]);
    // A function without part numbers names no parts.
    let plain = function(r#"<P11 P20006="X"/><P150 P20013="H" P20014="1"/>"#);
    assert!(ema::part_refs(&plain).is_empty());
}

#[test]
fn the_structure_of_a_page_is_the_numbers_before_its_page_number() {
    let page = |id: &str| xml::parse(&format!("<O4 A1101=\"{id}\"/>")).unwrap();
    assert_eq!(structure_key(&page("2 5:6")), "2 5");
    assert_eq!(structure_key(&page("2  5:10")), "2 5");
    assert_eq!(structure_key(&page("A:6")), "A");
    assert_eq!(structure_key(&page("7")), "");
    assert_eq!(structure_key(&page("TESTING")), "");
}

#[test]
fn the_parts_of_the_export_records_are_read() {
    let text = "<EplanPxfRoot Type=\"Project\">\n\
 <O117 A1=\"117/907\"><P11 P22001=\"ACME.RELAY-1\" P22002=\"RELAY\" P22007=\"ACME\"/><S99x5 A3=\"0\"/></O117>\n\
 <O117 A1=\"117/908\"><P11 P22001=\"ACME.KONTAKTOR-1\" P22007=\"ACME\"/><S99x5 A1381=\"200\" A1382=\"1\" A1383=\"1\"><P11 P20030=\"X1\" P21000_1=\"13\" P21000_2=\"14\"/></S99x5></O117>\n\
 <O117 A1=\"117/909\"><P11 P22001=\"ACME.RELAY-1\" P22007=\"OTHER\"/></O117>\n\
</EplanPxfRoot>";
    let parts = parts(text);
    // Two records of the same part number give one part, the first of them.
    assert_eq!(parts.len(), 2);
    assert_eq!((parts[0].number.as_str(), parts[0].manufacturer.as_str()), ("ACME.RELAY-1", "ACME"));
    // The S99x5 without a connection point is the main function: no template.
    assert!(parts[0].functions.is_empty());
    assert_eq!((parts[1].number.as_str(), parts[1].manufacturer.as_str()), ("ACME.KONTAKTOR-1", "ACME"));
    let f = &parts[1].functions;
    assert_eq!(f.len(), 1);
    assert_eq!((f[0].kind, f[0].pins.as_str(), f[0].description.as_str()), (openecraft_parts::FnKind::Generic, "X1.13\n14", ""));
}

/// A small project export with a terminal strip: two functions of the terminal category
/// on one strip and a plain function on another.
const STRIP_EXPORT: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<EplanPxfRoot Name="ACME" Type="Project">
 <ESymLib Name="LIB" ID="1"/>
 <O21 A902="Form"><P11 P12033="420" P12034="297"/></O21>
 <O46 A1="46/1">
  <O20 A1="20/1" A241="Terminal" A242="20">
   <O45 A1="45/1">
    <S48x823 A861="0" A862="0/0" A863="1"/>
    <S48x823 A861="1" A862="0/10" A863="2"/>
   </O45>
  </O20>
  <O20 A1="20/2" A241="Relay" A242="21">
   <O45 A1="45/2">
    <S48x823 A861="0" A862="0/0" A863="1"/>
    <S48x823 A861="1" A862="0/10" A863="2"/>
   </O45>
  </O20>
 </O46>
 <O4 A1="4/1" A47="1" A1101="1 1:1" A1102="">
  <P11 P11016="Form"/>
  <O17 A1="17/1" A1261="1" A1262="20" A1263="0" A185="1;2" A1381="100"><P11 P20030="1"/><P150 P20013="X" P20014="1"/><S40x1201 A762="100/200"/></O17>
  <O17 A1="17/2" A1261="1" A1262="20" A1263="0" A185="1;2" A1381="100"><P11 P20030="2"/><P150 P20013="X" P20014="1"/><S40x1201 A762="140/200"/></O17>
  <O17 A1="17/3" A1261="1" A1262="21" A1263="0" A185="1;2"><P150 P20013="R" P20014="1"/><S40x1201 A762="180/200"/></O17>
 </O4>
</EplanPxfRoot>"#;

#[test]
fn a_function_of_the_terminal_category_is_a_terminal_of_its_strip() {
    let imported = import(STRIP_EXPORT.as_bytes()).unwrap();
    let project = &imported.project;
    let func = |s: &crate::model::SymbolInst| project.symbols.iter().find(|d| d.key == s.sym).map(|d| d.func);
    let strip: Vec<_> = project.pages[0].symbols.iter().filter(|s| s.tag == "-X1").collect();
    assert_eq!(strip.len(), 2);
    // Both placements of the strip are terminals: neither is demoted to an auxiliary
    // function because they share the tag of the strip.
    let kinds: Vec<_> = strip.iter().copied().map(func).collect();
    assert!(kinds.iter().all(|f| *f == Some(crate::symbols::Func::Terminal)), "{kinds:?}");
    assert_eq!(strip.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["1", "2"]);
    // A function of another category stays what it is.
    let relay = project.pages[0].symbols.iter().find(|s| s.tag == "-R1").unwrap();
    assert!(matches!(func(relay), Some(crate::symbols::Func::Main { .. })), "{:?}", func(relay));
    // The export names no order, jumpers, levels or spares of the strip.
    assert!(project.strips.is_empty());
}

#[test]
fn a_segment_touches_a_point_on_it_only() {
    let q = |x, y| crate::geom::p(x, y);
    assert!(touches(q(0., 0.), q(0., 10.), q(0., 5.)));
    // At an end it stops no wire: the break point sits on a connection point.
    assert!(!touches(q(0., 0.), q(0., 10.), q(0.3, 10.)));
    assert!(!touches(q(0., 0.), q(0., 10.), q(0., 0.)));
    assert!(touches(q(0., 0.), q(0., 10.), q(0.3, 5.)));
    assert!(!touches(q(0., 0.), q(0., 10.), q(2., 5.)));
    assert!(!touches(q(0., 0.), q(0., 10.), q(0., 11.)));
}
