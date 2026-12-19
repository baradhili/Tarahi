//! #32 W2.4 acceptance: the link batch writes both halves — the
//! minted `_VisDM_` Property rows on the shape and the
//! `RowMap`/`RowKeyValue` records into `recordsets.xml` — and ONE
//! undo reverts the whole batch, byte-identically.
//!
//! The fixture is synthetic (no Microsoft content): a one-page,
//! one-shape package with a dc-data-authored recordset embedded
//! through the W2.2 path (`authored_data` → save), re-parsed so the
//! data parts are modeled (W2.3) — the exact `dc data import -o
//! --base` flow the W2.5 CLI will drive.

use dc_core::datalink::link_data_row;
use dc_core::scope::Scope;
use dc_core::Editor;

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
</Types>"#;

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;

const DOCUMENT: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets>
<StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/>
  <Cell N='LineColor' V='0'/>
  <Cell N='FillForegnd' V='1'/>
  <Cell N='FillPattern' V='1'/>
</StyleSheet>
</StyleSheets>
</VisioDocument>"#;

const DOC_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</Relationships>"#;

const PAGES: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;

const PAGES_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;

const PAGE1: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1' F='Width*0.5'/><Cell N='LocPinY' V='0.5' F='Height*0.5'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0' F='Width*0'/><Cell N='Y' V='0' F='Height*0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='2' F='Width*1'/><Cell N='Y' V='0' F='Height*0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='2' F='Width*1'/><Cell N='Y' V='1' F='Height*1'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0' F='Width*0'/><Cell N='Y' V='1' F='Height*1'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0' F='Width*0'/><Cell N='Y' V='0' F='Height*0'/></Row>
  </Section>
  <Text>hello world</Text>
</Shape>
<Shape ID='2' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='2'/><Cell N='PinY' V='2'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='0.5' F='Width*0.5'/><Cell N='LocPinY' V='0.5' F='Height*0.5'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='1'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='1'/><Cell N='Y' V='1'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='1'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
</Shape>
</Shapes>
</PageContents>"#;

fn write_fixture(path: &std::path::Path) {
    let file = std::fs::File::create(path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", ROOT_RELS),
        ("visio/document.xml", DOCUMENT),
        ("visio/_rels/document.xml.rels", DOC_RELS),
        ("visio/pages/pages.xml", PAGES),
        ("visio/pages/_rels/pages.xml.rels", PAGES_RELS),
        ("visio/pages/page1.xml", PAGE1),
    ] {
        w.start_file(name, opts).unwrap();
        std::io::Write::write_all(&mut w, data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
}

/// The snapshot recordset the fixture embeds — the same shape the
/// corpus witness carries (a numeric key and a string column), with
/// an absent cell on row 2 to cover the ADO-null mint.
fn recordset() -> dc_data::Recordset {
    dc_data::Recordset::build(
        "steps".into(),
        vec!["Step_ID".into(), "Name".into()],
        vec![
            vec![
                dc_data::Value::Number(100.0),
                dc_data::Value::String("Draft".into()),
            ],
            vec![dc_data::Value::Number(200.0), dc_data::Value::Empty],
        ],
    )
    .unwrap()
}

/// The embedded-then-reparsed linked document (data parts modeled),
/// plus the tempdir keeping it alive.
fn linked_doc() -> (Editor, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let mut ed = Editor::open(&fixture).unwrap();
    let authored = dc_data::author(&recordset(), Some("Step_ID"), "2026-12-19T00:00:00").unwrap();
    ed.doc.authored_data = Some(vsdx::AuthoredDataParts {
        recordsets_xml: authored.recordsets_xml,
        cache_xml: authored.cache_xml,
    });
    let embedded = tmp.path().join("embedded.vsdx");
    ed.save_as(&embedded).unwrap();
    let ed = Editor::open(&embedded).unwrap();
    assert!(
        ed.doc.data_parts.is_some(),
        "the embedded data parts must parse into the model (W2.3)"
    );
    (ed, tmp)
}

fn part_text(path: &std::path::Path, name: &str) -> String {
    let pkg = vsdx::Package::open(path).unwrap();
    String::from_utf8(pkg.part(name).unwrap().to_vec()).unwrap()
}

#[test]
fn link_writes_both_halves_and_one_undo_reverts_the_batch() {
    let (mut ed, tmp) = linked_doc();

    // The untouched baseline: the same modeled document saved before
    // any link — what an undone link must reproduce byte for byte.
    let baseline = tmp.path().join("baseline.vsdx");
    ed.save_as(&baseline).unwrap();

    // The link: recordset 1, the row keying Step_ID=200, onto
    // page:0/shape:1. One Editor step — one undo later.
    let cmd = link_data_row(&ed.doc, 1, "200", Scope::parse("page:0/shape:1").unwrap()).unwrap();
    let (label, _) = ed.apply(cmd).unwrap();
    assert!(label.contains("link recordset 1 row 2"), "{label}");

    // Shape side, in the model: the Property section carries both
    // minted rows with the witnessed anatomy.
    {
        let shape = ed
            .doc
            .pages
            .iter()
            .find(|p| p.id == 0)
            .unwrap()
            .shapes
            .first()
            .unwrap();
        let sec = shape
            .sheet
            .section("Property", 0)
            .expect("the Property section materialized");
        let numeric = sec
            .rows
            .iter()
            .find(|r| r.n.as_deref() == Some("_VisDM_Step_ID"))
            .expect("the numeric minted row");
        assert_eq!(numeric.cell("Value").unwrap().v.as_deref(), Some("200"));
        assert_eq!(numeric.cell("Value").unwrap().u, None);
        assert_eq!(numeric.cell("Label").unwrap().v.as_deref(), Some("Step_ID"));
        assert_eq!(numeric.cell("Type").unwrap().v.as_deref(), Some("2"));
        assert_eq!(numeric.cell("Type").unwrap().f, None);
        assert_eq!(numeric.cell("DataLinked").unwrap().v.as_deref(), Some("1"));
        assert_eq!(numeric.cell("LangID").unwrap().v.as_deref(), Some("en-US"));
        let string = sec
            .rows
            .iter()
            .find(|r| r.n.as_deref() == Some("_VisDM_Name"))
            .expect("the string minted row");
        // Row 2's Name cell is the ADO null — minted empty with the
        // string unit.
        assert_eq!(string.cell("Value").unwrap().v.as_deref(), Some(""));
        assert_eq!(string.cell("Value").unwrap().u.as_deref(), Some("STR"));
        assert_eq!(string.cell("Type").unwrap().v.as_deref(), Some("0"));
        assert_eq!(
            string.cell("Type").unwrap().f.as_deref(),
            Some("No Formula")
        );
    }

    // Container side, in the model: the RowMap binding and the placed
    // row's RowKeyValue.
    {
        let rs = &ed.doc.data_parts.as_ref().unwrap().recordsets[0];
        assert_eq!(rs.row_maps.len(), 1);
        assert_eq!(
            (
                rs.row_maps[0].row_id,
                rs.row_maps[0].page_id,
                rs.row_maps[0].shape_id
            ),
            (2, 0, 1)
        );
        let key = rs.primary_key.as_ref().unwrap();
        assert_eq!(key.row_values.len(), 1);
        assert_eq!(key.row_values[0].row_id, 2);
        assert_eq!(key.row_values[0].value, "200");
    }

    // Both halves reach the SAVED package: the serialized minted row
    // carries the full witnessed cell order, and recordsets.xml the
    // binding records.
    let linked = tmp.path().join("linked.vsdx");
    ed.save_as(&linked).unwrap();
    let page = part_text(&linked, "visio/pages/page1.xml");
    let numeric_row = page
        .find("<Row N=\"_VisDM_Step_ID\">")
        .expect("the minted numeric row serialized");
    let end = linked_row_end(&page, numeric_row);
    assert_eq!(
        &page[numeric_row..end],
        "<Row N=\"_VisDM_Step_ID\">\
         <Cell N=\"Value\" V=\"200\"/>\
         <Cell N=\"Prompt\" V=\"\" F=\"No Formula\"/>\
         <Cell N=\"Label\" V=\"Step_ID\"/>\
         <Cell N=\"Format\" V=\"\" F=\"No Formula\"/>\
         <Cell N=\"SortKey\" V=\"\" F=\"No Formula\"/>\
         <Cell N=\"Type\" V=\"2\"/>\
         <Cell N=\"Invisible\" V=\"0\" F=\"No Formula\"/>\
         <Cell N=\"Verify\" V=\"0\" F=\"No Formula\"/>\
         <Cell N=\"DataLinked\" V=\"1\"/>\
         <Cell N=\"LangID\" V=\"en-US\"/>\
         <Cell N=\"Calendar\" V=\"0\" F=\"No Formula\"/>\
         </Row>"
    );
    let recordsets = part_text(&linked, "visio/data/recordsets.xml");
    assert!(
        recordsets.contains("<RowMap RowID=\"2\" PageID=\"0\" ShapeID=\"1\"/>"),
        "the RowMap record landed in recordsets.xml"
    );
    assert!(
        recordsets.contains("<RowKeyValue RowID=\"2\" Value=\"200\"/>"),
        "the placed row's RowKeyValue landed on the PrimaryKey"
    );

    // ONE undo reverts the batch — both halves, byte-identically.
    let undone_label = ed.undo().unwrap().map(|(l, _)| l).unwrap();
    assert!(
        undone_label.contains("link recordset 1 row 2"),
        "{undone_label}"
    );
    assert!(!ed.history.can_undo(), "exactly one undo step");
    let undone = tmp.path().join("undone.vsdx");
    ed.save_as(&undone).unwrap();
    let baseline_bytes = std::fs::read(&baseline).unwrap();
    let undone_bytes = std::fs::read(&undone).unwrap();
    assert_eq!(
        baseline_bytes, undone_bytes,
        "one undo restored the pre-link package byte for byte"
    );
}

/// The end of the minted row that starts at `start` — the closing
/// `</Row>` the serializer writes.
fn linked_row_end(page: &str, start: usize) -> usize {
    page[start..]
        .find("</Row>")
        .map(|i| start + i + "</Row>".len())
        .expect("the minted row closes")
}

#[test]
fn relink_is_idempotent_and_redo_reapplies() {
    let (mut ed, tmp) = linked_doc();
    let scope = Scope::parse("page:0/shape:1").unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "200", scope.clone()).unwrap())
        .unwrap();
    // A second link of the SAME row+shape: one history step more, but
    // no duplicate records and no duplicate minted rows.
    ed.apply(link_data_row(&ed.doc, 1, "200", scope.clone()).unwrap())
        .unwrap();
    let rs = ed.doc.data_parts.as_ref().unwrap().recordsets[0].clone();
    assert_eq!(rs.row_maps.len(), 1);
    assert_eq!(rs.primary_key.as_ref().unwrap().row_values.len(), 1);
    let shape = &ed.doc.pages.iter().find(|p| p.id == 0).unwrap().shapes[0];
    let sec = shape.sheet.section("Property", 0).unwrap();
    assert_eq!(
        sec.rows
            .iter()
            .filter(|r| r.n.as_deref() == Some("_VisDM_Step_ID"))
            .count(),
        1
    );
    // Undo both steps, redo one: the records come back exactly.
    ed.undo().unwrap();
    ed.undo().unwrap();
    assert!(ed.redo().unwrap().is_some());
    let rs = &ed.doc.data_parts.as_ref().unwrap().recordsets[0];
    assert_eq!(rs.row_maps.len(), 1);
    assert_eq!(rs.primary_key.as_ref().unwrap().row_values.len(), 1);
    // And the minted shape side survived undo+redo whole.
    let shape = &ed.doc.pages.iter().find(|p| p.id == 0).unwrap().shapes[0];
    let sec = shape.sheet.section("Property", 0).unwrap();
    assert_eq!(sec.rows.len(), 2);
    let _ = tmp;
}

#[test]
fn a_second_shape_linking_the_same_row_keeps_rowkeyvalue_singleton() {
    // The cardinality rule: one row → many shapes. The fixture's two
    // shapes link the same row onto both — two RowMaps, one
    // RowKeyValue, and each shape carries its own minted rows.
    let (mut ed, tmp) = linked_doc();
    ed.apply(link_data_row(&ed.doc, 1, "200", Scope::parse("page:0/shape:1").unwrap()).unwrap())
        .unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "200", Scope::parse("page:0/shape:2").unwrap()).unwrap())
        .unwrap();
    let rs = ed.doc.data_parts.as_ref().unwrap().recordsets[0].clone();
    assert_eq!(rs.row_maps.len(), 2);
    assert_eq!(
        rs.primary_key.as_ref().unwrap().row_values.len(),
        1,
        "one RowKeyValue per placed ROW, not per shape"
    );
    // Both halves still save whole.
    let out = tmp.path().join("two-shapes.vsdx");
    ed.save_as(&out).unwrap();
    let recordsets = part_text(&out, "visio/data/recordsets.xml");
    assert!(recordsets.contains("<RowMap RowID=\"2\" PageID=\"0\" ShapeID=\"1\"/>"));
    assert!(recordsets.contains("<RowMap RowID=\"2\" PageID=\"0\" ShapeID=\"2\"/>"));
    assert_eq!(
        recordsets.matches("<RowKeyValue").count(),
        1,
        "{recordsets}"
    );
    let page = part_text(&out, "visio/pages/page1.xml");
    assert!(page.contains("<Row N=\"_VisDM_Step_ID\">"));
    // TWO undo steps (one per link) empty the records again.
    ed.undo().unwrap();
    ed.undo().unwrap();
    let rs = &ed.doc.data_parts.as_ref().unwrap().recordsets[0];
    assert_eq!(rs.row_maps.len(), 0);
    assert_eq!(rs.primary_key.as_ref().unwrap().row_values.len(), 0);
}

#[test]
fn linking_a_second_row_replaces_the_shapes_binding() {
    // The cardinality rule's other half end to end: shape 1 links
    // key 200 (row 2), then key 100 (row 1) — the saved package
    // carries ONE RowMap for the shape, naming row 1, and the
    // shape's minted rows carry ROW 1's values (CodeRabbit round 1).
    let (mut ed, tmp) = linked_doc();
    let scope = Scope::parse("page:0/shape:1").unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "200", scope.clone()).unwrap())
        .unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "100", scope).unwrap())
        .unwrap();
    let out = tmp.path().join("relinked.vsdx");
    ed.save_as(&out).unwrap();
    let recordsets = part_text(&out, "visio/data/recordsets.xml");
    assert!(
        recordsets.contains("<RowMap RowID=\"1\" PageID=\"0\" ShapeID=\"1\"/>"),
        "{recordsets}"
    );
    assert!(
        !recordsets.contains("<RowMap RowID=\"2\""),
        "the replaced binding is gone: {recordsets}"
    );
    assert!(
        recordsets.contains("<RowKeyValue RowID=\"1\" Value=\"100\"/>"),
        "{recordsets}"
    );
    assert!(
        !recordsets.contains("RowID=\"2\""),
        "the orphaned row 2 left the PrimaryKey with its binding: {recordsets}"
    );
    let page = part_text(&out, "visio/pages/page1.xml");
    assert!(
        page.contains("<Cell N=\"Value\" V=\"100\"/>"),
        "the minted rows carry row 1's values"
    );
    assert!(page.contains("<Cell N=\"Value\" V=\"Draft\" U=\"STR\"/>"));
    // And the two steps undo independently, in reverse.
    ed.undo().unwrap();
    let rs = ed.doc.data_parts.as_ref().unwrap().recordsets[0].clone();
    assert_eq!(rs.row_maps.len(), 1);
    assert_eq!(rs.row_maps[0].row_id, 2);
}

#[test]
fn a_failed_link_leaves_no_records_and_no_history_entry() {
    // CodeRabbit round 1, question 2, pinned: a link onto an absent
    // shape fails INSIDE the batch (the shape writes error after the
    // container records applied), and the Macro's rollback plus
    // History's push-only-on-success leave the document exactly as
    // it was — no records, nothing to undo.
    let (mut ed, tmp) = linked_doc();
    let baseline = tmp.path().join("baseline.vsdx");
    ed.save_as(&baseline).unwrap();
    let cmd = link_data_row(&ed.doc, 1, "200", Scope::parse("page:0/shape:999").unwrap()).unwrap();
    assert!(ed.apply(cmd).is_err(), "the absent shape fails the batch");
    assert!(
        !ed.history.can_undo(),
        "no history entry for a failed apply"
    );
    let rs = ed.doc.data_parts.as_ref().unwrap().recordsets[0].clone();
    assert!(rs.row_maps.is_empty(), "the rolled-back container records");
    assert!(
        rs.primary_key.as_ref().unwrap().row_values.is_empty(),
        "the rolled-back RowKeyValue"
    );
    let out = tmp.path().join("after-failure.vsdx");
    ed.save_as(&out).unwrap();
    assert_eq!(
        std::fs::read(&baseline).unwrap(),
        std::fs::read(&out).unwrap(),
        "the failed batch left the package byte-identical"
    );
}

#[test]
fn link_errors_name_the_miss() {
    let (ed, _tmp) = linked_doc();
    // Unknown recordset, key miss, non-shape scope. `.err()` over
    // `unwrap_err` — the Ok side (Macro) is not Debug.
    let err = link_data_row(&ed.doc, 9, "200", Scope::parse("page:0/shape:1").unwrap())
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("no data recordset with ID 9"), "{err}");
    let err = link_data_row(&ed.doc, 1, "999", Scope::parse("page:0/shape:1").unwrap())
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("no cached row"), "{err}");
    assert!(link_data_row(&ed.doc, 1, "200", Scope::parse("doc").unwrap()).is_err());
    // A recordset imported WITHOUT a key cannot link (W2.2's
    // authored contract: linking requires one) — a recordset whose
    // only column repeats authors no PrimaryKey. Built from the raw
    // fixture: the embedded one already carries data parts, and a
    // second embed is refused by the write path.
    let tmp2 = tempfile::tempdir().unwrap();
    let fixture = tmp2.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let mut ed = Editor::open(&fixture).unwrap();
    let authored = dc_data::author(
        &dc_data::Recordset::build(
            "dup".into(),
            vec!["dup".into()],
            vec![
                vec![dc_data::Value::String("a".into())],
                vec![dc_data::Value::String("a".into())],
            ],
        )
        .unwrap(),
        None,
        "2026-12-19T00:00:00",
    )
    .unwrap();
    ed.doc.authored_data = Some(vsdx::AuthoredDataParts {
        recordsets_xml: authored.recordsets_xml,
        cache_xml: authored.cache_xml,
    });
    let path = tmp2.path().join("no-key.vsdx");
    ed.save_as(&path).unwrap();
    let ed2 = Editor::open(&path).unwrap();
    let err = link_data_row(&ed2.doc, 1, "a", Scope::parse("page:0/shape:1").unwrap())
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("no PrimaryKey"), "{err}");
}
