//! Integration tests for the M4 editing core: command layer, undo/redo,
//! raw-preservation guarantees, and page-set reconciliation in the writer.
//!
//! Fixtures are synthetic (no Microsoft content), written to a temp
//! package and parsed back so edits run against a retained source
//! package — the real editing scenario.

use dc_core::commands::{
    AddConnect, AddLayer, AddPage, AddShape, ChangeShape, DuplicatePage, GroupShapes, MovePage,
    RemoveConnect, RemoveLayer, RemovePage, RemoveShape, RenameLayer, RenamePage, RowSel, SetCell,
    SetRowCell, SetSectionRows, SetText, UngroupShape,
};
use dc_core::connects::{Connect, ConnectsHost, ConnectsOwner};
use dc_core::layers::{layer_name, layer_rows};
use dc_core::scope::{sheet as scope_sheet, Scope};
use dc_core::{Command as _, Editor, History};
use vsdx::model::{Cell, Document, IndexChild, Shape};

// ---------------------------------------------------------------------------
// Synthetic fixture
// ---------------------------------------------------------------------------

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/>
<Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/>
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
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;

const PAGES: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11'/>
  <Section N='Layer'>
    <Row IX='0'>
      <Cell N='Name' V='Connector'/><Cell N='Color' V='255'/><Cell N='Status' V='0'/>
      <Cell N='Visible' V='1'/><Cell N='Print' V='1'/><Cell N='Active' V='0'/>
      <Cell N='Lock' V='0'/><Cell N='Snap' V='1'/><Cell N='Glue' V='1'/>
      <Cell N='NameUniv' V='Connector'/><Cell N='ColorTrans' V='0'/>
    </Row>
  </Section>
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
  <Cell N='LineWeight' V='0.02083333333333333'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0' F='Width*0'/><Cell N='Y' V='0' F='Height*0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='2' F='Width*1'/><Cell N='Y' V='0' F='Height*0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='2' F='Width*1'/><Cell N='Y' V='1' F='Height*1'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0' F='Width*0'/><Cell N='Y' V='1' F='Height*1'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0' F='Width*0'/><Cell N='Y' V='0' F='Height*0'/></Row>
  </Section>
  <Text>hello world</Text>
</Shape>
<Shape ID='2' NameU='BoxFromMaster' Type='Shape' Master='7'>
  <Cell N='PinX' V='2'/><Cell N='PinY' V='2'/>
</Shape>
</Shapes>
<Connects>
<Connect FromSheet='1' FromCell='BeginX' FromPart='9' ToSheet='2' ToCell='PinX' ToPart='0'/>
</Connects>
</PageContents>"#;

/// The page with a top-level group (ID 2) of two parsed members —
/// member 3 references sibling 4 (in-tree), member 4 references the
/// outside shape 1 and carries a section-LEVEL cell formula referencing
/// member 3. The duplicate tests reopen a saved copy of this page.
const PAGE1_GROUPED: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
</Shape>
<Shape ID='2' Type='Group' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='1'/><Cell N='PinY' V='1'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='0'/><Cell N='LocPinY' V='0'/>
  <Shapes>
  <Shape ID='3' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
    <Cell N='PinX' V='0' F='Sheet.4!PinX*2'/><Cell N='PinY' V='0'/>
    <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  </Shape>
  <Shape ID='4' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
    <Cell N='PinX' V='1' F='Sheet.1!PinX'/><Cell N='PinY' V='0'/>
    <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
    <Section N='Geometry' IX='0'>
      <Cell N='NoShow' F='Sheet.3!User.Hide'/>
      <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    </Section>
  </Shape>
  </Shapes>
</Shape>
</Shapes>
</PageContents>"#;

const MASTERS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Box'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='LineWeight' V='0.015625'/>
</PageSheet>
<Rel r:id='rId1'/>
</Master>
</Masters>"#;

const MASTERS_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
</Relationships>"#;

const MASTER1: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Cell N='LineWeight' V='0.015625'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='1'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='1'/><Cell N='Y' V='1'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='1'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
</Shape>
</Shapes>
<Connects>
<Connect FromSheet='60' FromCell='EndX' FromPart='12' ToSheet='51' ToCell='Connections.X1' ToPart='100'/>
<Connect FromSheet='60' FromCell='BeginX' FromPart='9' ToSheet='59' ToCell='Connections.X1' ToPart='100'/>
</Connects>
</MasterContents>"#;

/// Write the fixture package and return its path (inside `tmp`).
fn fixture(tmp: &std::path::Path) -> std::path::PathBuf {
    let path = tmp.join("fixture.vsdx");
    write_fixture(&path, &[]);
    path
}

/// The fixture package with further stored parts beside the standard
/// ones; an `extra` entry whose name matches a standard part REPLACES
/// it (a same-named zip entry twice is an invalid archive).
fn fixture_with(tmp: &std::path::Path, extra: &[(&str, &str)]) -> std::path::PathBuf {
    let path = tmp.join("fixture-with-extra.vsdx");
    write_fixture(&path, extra);
    path
}

fn write_fixture(path: &std::path::Path, extra: &[(&str, &str)]) {
    let file = std::fs::File::create(path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    let standard = [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", ROOT_RELS),
        ("visio/document.xml", DOCUMENT),
        ("visio/_rels/document.xml.rels", DOC_RELS),
        ("visio/pages/pages.xml", PAGES),
        ("visio/pages/_rels/pages.xml.rels", PAGES_RELS),
        ("visio/pages/page1.xml", PAGE1),
        ("visio/masters/masters.xml", MASTERS),
        ("visio/masters/_rels/masters.xml.rels", MASTERS_RELS),
        ("visio/masters/master1.xml", MASTER1),
    ];
    let mut parts: Vec<(&str, &str)> = standard
        .iter()
        .copied()
        .filter(|(name, _)| !extra.iter().any(|(e, _)| e == name))
        .collect();
    parts.extend_from_slice(extra);
    for (name, data) in parts {
        w.start_file(name, opts).unwrap();
        std::io::Write::write_all(&mut w, data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
}

/// Parsed fixture document.
fn open_fixture() -> (Editor, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let path = fixture(tmp.path());
    let ed = Editor::open(&path).unwrap();
    (ed, tmp)
}

fn part_bytes(path: &std::path::Path, name: &str) -> Vec<u8> {
    vsdx::Package::open(path)
        .unwrap()
        .part(name)
        .unwrap()
        .to_vec()
}

// ---------------------------------------------------------------------------
// History semantics (code-built document, no package)
// ---------------------------------------------------------------------------

fn bare_doc() -> Document {
    let mut sheet = vsdx::model::Sheet::default();
    sheet.set_cell("LineWeight", Cell::value("0.01"));
    let mut shape = Shape {
        id: 1,
        type_: Some("Shape".into()),
        ..Shape::default()
    };
    shape.sheet.set_cell("PinX", Cell::value("1"));
    let page = vsdx::model::Page {
        id: 0,
        name: "P1".into(),
        attrs: vec![("ID".into(), "0".into()), ("NameU".into(), "P1".into())],
        children: vec![IndexChild::Sheet {
            tag: "PageSheet".into(),
            sheet,
        }],
        shapes: vec![shape],
        ..vsdx::model::Page::default()
    };
    Document {
        pages: vec![page],
        ..Document::default()
    }
}

#[test]
fn history_undo_redo_and_labels() {
    let mut doc = bare_doc();
    let mut h = History::new(10);
    h.apply(
        Box::new(SetCell::new(
            Scope::PageSheet { page: 0 },
            "LineWeight",
            Cell::value("0.05"),
        )),
        &mut doc,
    )
    .unwrap();
    h.apply(
        Box::new(SetCell::new(
            Scope::Shape { page: 0, shape: 1 },
            "PinX",
            Cell::value("9"),
        )),
        &mut doc,
    )
    .unwrap();
    assert_eq!(h.undo_labels().len(), 2);
    assert!(!h.can_redo());

    let label = h.undo(&mut doc).unwrap().unwrap();
    assert!(label.0.contains("PinX"));
    assert_eq!(
        doc.pages[0].shapes[0]
            .sheet
            .cell("PinX")
            .unwrap()
            .v
            .as_deref(),
        Some("1")
    );
    let _ = h.redo(&mut doc).unwrap().unwrap();
    assert_eq!(
        doc.pages[0].shapes[0]
            .sheet
            .cell("PinX")
            .unwrap()
            .v
            .as_deref(),
        Some("9")
    );

    // A new apply clears redo.
    h.apply(
        Box::new(SetCell::new(
            Scope::Shape { page: 0, shape: 1 },
            "PinX",
            Cell::value("8"),
        )),
        &mut doc,
    )
    .unwrap();
    assert!(!h.can_redo());
    // Three applied commands → three undos back to the pristine sheet.
    for _ in 0..3 {
        assert!(h.undo(&mut doc).unwrap().is_some());
    }
    assert!(!h.can_undo());
    assert_eq!(
        doc.pages[0]
            .sheet()
            .unwrap()
            .cell("LineWeight")
            .unwrap()
            .v
            .as_deref(),
        Some("0.01")
    );
    assert_eq!(
        doc.pages[0].shapes[0]
            .sheet
            .cell("PinX")
            .unwrap()
            .v
            .as_deref(),
        Some("1")
    );
}

#[test]
fn history_limit_truncates_oldest() {
    let mut doc = bare_doc();
    let mut h = History::new(2);
    for v in ["0.1", "0.2", "0.3"] {
        h.apply(
            Box::new(SetCell::new(
                Scope::PageSheet { page: 0 },
                "LineWeight",
                Cell::value(v),
            )),
            &mut doc,
        )
        .unwrap();
    }
    assert_eq!(h.undo_labels().len(), 2);
    assert!(h.undo(&mut doc).unwrap().is_some());
    assert!(h.undo(&mut doc).unwrap().is_some());
    assert!(h.undo(&mut doc).unwrap().is_none());
    // After two undos we are back at 0.1 (the first edit fell off).
    assert_eq!(
        doc.pages[0]
            .sheet()
            .unwrap()
            .cell("LineWeight")
            .unwrap()
            .v
            .as_deref(),
        Some("0.1")
    );
}

// ---------------------------------------------------------------------------
// Raw-preservation guarantee: an undone edit is byte-invisible
// ---------------------------------------------------------------------------

#[test]
fn set_cell_is_surgical_and_undo_is_byte_exact() {
    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    let base = tmp.path().join("base.vsdx");
    ed.save_as(&base).unwrap();

    ed.apply(SetCell::new(
        Scope::Shape { page: 0, shape: 1 },
        "LineWeight",
        Cell::value("0.05"),
    ))
    .unwrap();
    let edited = tmp.path().join("edited.vsdx");
    ed.save_as(&edited).unwrap();

    // Only the shape's page part differs (canonically); everything else is byte-identical.
    for name in [
        "[Content_Types].xml",
        "_rels/.rels",
        "visio/document.xml",
        "visio/_rels/document.xml.rels",
        "visio/pages/pages.xml",
        "visio/pages/_rels/pages.xml.rels",
        "visio/masters/masters.xml",
        "visio/masters/_rels/masters.xml.rels",
        "visio/masters/master1.xml",
    ] {
        assert_eq!(
            part_bytes(&base, name),
            part_bytes(&edited, name),
            "{name} changed"
        );
    }
    assert_ne!(
        vsdx::canonical_form(&part_bytes(&base, "visio/pages/page1.xml")),
        vsdx::canonical_form(&part_bytes(&edited, "visio/pages/page1.xml"))
    );

    // Re-parsed edit shows the new value.
    let reparsed = vsdx::parse::parse(&edited).unwrap();
    let shape1 = vsdx::model::find_shape_by_id(&reparsed.pages[0].shapes, 1).unwrap();
    assert_eq!(
        shape1.sheet.cell("LineWeight").unwrap().v.as_deref(),
        Some("0.05")
    );
    // Untouched cell keeps formula + attrs.
    assert_eq!(
        shape1.sheet.cell("LocPinX").unwrap().f.as_deref(),
        Some("Width*0.5")
    );

    // Undo → byte-identical package to the baseline.
    ed.undo().unwrap();
    let undone = tmp.path().join("undone.vsdx");
    ed.save_as(&undone).unwrap();
    let names = vsdx::Package::open(&base).unwrap();
    let out = vsdx::Package::open(&undone).unwrap();
    assert_eq!(names.part_names(), out.part_names());
    for name in names.part_names() {
        assert_eq!(
            names.part(name).unwrap(),
            out.part(name).unwrap(),
            "{name} differs after undo"
        );
    }
}

#[test]
fn set_cell_on_absent_cell_undo_removes_it() {
    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    ed.apply(SetCell::new(
        Scope::Shape { page: 0, shape: 1 },
        "RotateCmd",
        Cell::value("1"),
    ))
    .unwrap();
    let shape = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert!(shape.sheet.cell("RotateCmd").is_some());
    ed.undo().unwrap();
    let shape = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert!(shape.sheet.cell("RotateCmd").is_none());
    let _ = tmp;
}

/// #293: writing into a `Del="1"` row un-deletes it (the Expected
/// rule — an edit that needs the row again drops `Del`), so a reroute
/// reusing an inherited-deleted row lands alive and Visio-visible.
/// Undo restores the CELL value; the row stays un-deleted (it is now
/// locally owned).
#[test]
fn set_row_cell_undeletes_a_deleted_row() {
    let mut doc = bare_doc();
    let mut sec = vsdx::model::Section {
        name: "Geometry".into(),
        ix: 0,
        ..vsdx::model::Section::default()
    };
    sec.rows.push(vsdx::model::Row {
        t: Some("MoveTo".into()),
        ix: 1,
        cells: vec![
            ("X".to_string(), Cell::value("0")),
            ("Y".to_string(), Cell::value("0")),
        ],
        ..vsdx::model::Row::default()
    });
    sec.rows.push(vsdx::model::Row {
        t: Some("LineTo".into()),
        ix: 2,
        cells: vec![
            ("X".to_string(), Cell::value("1")),
            ("Y".to_string(), Cell::value("0")),
        ],
        ..vsdx::model::Row::default()
    });
    sec.rows.push(vsdx::model::Row {
        t: Some("LineTo".into()),
        ix: 3,
        attrs: vec![("Del".to_string(), "1".to_string())],
        cells: vec![
            ("X".to_string(), Cell::value("1")),
            ("Y".to_string(), Cell::value("-1")),
        ],
        ..vsdx::model::Row::default()
    });
    doc.pages[0].shapes[0]
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(sec));
    let mut ed = Editor::new(doc);
    let scope = Scope::Shape { page: 0, shape: 1 };
    ed.apply(SetRowCell::new(
        scope.clone(),
        "Geometry",
        0,
        RowSel::Ix(3),
        "Y",
        Cell::value("0"),
    ))
    .unwrap();
    let s = scope_sheet(&ed.doc, &scope).unwrap();
    let row = s.sections_named("Geometry")[0].row_by_ix(3).unwrap();
    assert!(
        !row.is_deleted(),
        "the write un-deleted the row: attrs {:?}",
        row.attrs
    );
    assert_eq!(row.cell("Y").unwrap().v.as_deref(), Some("0"));
    // Undo restores the cell value AND the row's prior deletion
    // state — the exact-restoration contract covers attributes (#294
    // review).
    ed.undo().unwrap();
    let s = scope_sheet(&ed.doc, &scope).unwrap();
    let row = s.sections_named("Geometry")[0].row_by_ix(3).unwrap();
    assert_eq!(row.cell("Y").unwrap().v.as_deref(), Some("-1"));
    assert!(row.is_deleted(), "undo restores the deletion marker");
}

#[test]
fn set_row_cell_and_undo() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let scope = Scope::Shape { page: 0, shape: 1 };
    let old = {
        let s = scope_sheet(&ed.doc, &scope).unwrap();
        s.sections_named("Geometry")[0]
            .row_by_ix(2)
            .unwrap()
            .cell("X")
            .unwrap()
            .clone()
    };
    ed.apply(SetRowCell::new(
        scope.clone(),
        "Geometry",
        0,
        RowSel::Ix(2),
        "X",
        Cell::value("1.5"),
    ))
    .unwrap();
    let s = scope_sheet(&ed.doc, &scope).unwrap();
    assert_eq!(
        s.sections_named("Geometry")[0]
            .row_by_ix(2)
            .unwrap()
            .cell("X")
            .unwrap()
            .v
            .as_deref(),
        Some("1.5")
    );
    // formula preserved by replace? set semantics: new cell has no formula → V only.
    // undo restores the original cell exactly (including F and attrs).
    ed.undo().unwrap();
    let s = scope_sheet(&ed.doc, &scope).unwrap();
    assert_eq!(
        s.sections_named("Geometry")[0]
            .row_by_ix(2)
            .unwrap()
            .cell("X")
            .unwrap(),
        &old
    );
}

#[test]
fn set_text_escapes_and_round_trips() {
    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    ed.apply(SetText::new(
        Scope::Shape { page: 0, shape: 1 },
        "a & b <c>",
    ))
    .unwrap();
    let out = tmp.path().join("text.vsdx");
    ed.save_as(&out).unwrap();
    let reparsed = vsdx::parse::parse(&out).unwrap();
    let shape = vsdx::model::find_shape_by_id(&reparsed.pages[0].shapes, 1).unwrap();
    assert_eq!(shape.sheet.text.as_deref(), Some("a & b <c>"));
    // undo restores the original raw text exactly
    ed.undo().unwrap();
    assert_eq!(
        ed.doc.pages[0].shapes[0].sheet.text_raw.as_deref(),
        Some("hello world")
    );
}

// ---------------------------------------------------------------------------
// Page set: add / remove / rename / move through the writer
// ---------------------------------------------------------------------------

#[test]
fn add_page_materializes_part_rels_and_content_type() {
    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    let base = tmp.path().join("base.vsdx");
    ed.save_as(&base).unwrap();

    ed.apply(AddPage::new("Page-2")).unwrap();
    let new_id = ed.doc.pages[1].id;
    assert_eq!(new_id, 1);
    assert_eq!(ed.doc.pages[1].part, "visio/pages/page2.xml");
    let out = tmp.path().join("added.vsdx");
    ed.save_as(&out).unwrap();

    let pkg = vsdx::Package::open(&out).unwrap();
    let names: Vec<&str> = pkg.part_names();
    assert!(names.contains(&"visio/pages/page2.xml"));
    let rels = String::from_utf8(
        pkg.part("visio/pages/_rels/pages.xml.rels")
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(rels.contains("page2.xml"));
    let ct = String::from_utf8(pkg.part("[Content_Types].xml").unwrap().to_vec()).unwrap();
    assert!(ct.contains("/visio/pages/page2.xml"));

    // Untouched parts stay byte-identical.
    for name in [
        "visio/document.xml",
        "visio/pages/page1.xml",
        "visio/masters/master1.xml",
    ] {
        assert_eq!(
            part_bytes(&base, name),
            part_bytes(&out, name),
            "{name} changed"
        );
    }

    // Re-parse: two pages, the new one empty with its name.
    let reparsed = vsdx::parse::parse(&out).unwrap();
    assert_eq!(reparsed.pages.len(), 2);
    assert_eq!(reparsed.pages[1].name, "Page-2");

    // Removing the added page returns the package to the original part set,
    // with the index canonically equal and the original parts byte-equal.
    ed.apply(RemovePage::new(new_id)).unwrap();
    let reverted = tmp.path().join("reverted.vsdx");
    ed.save_as(&reverted).unwrap();
    let a = vsdx::Package::open(&base).unwrap();
    let b = vsdx::Package::open(&reverted).unwrap();
    assert_eq!(a.part_names(), b.part_names());
    assert_eq!(
        vsdx::canonical_form(a.part("visio/pages/pages.xml").unwrap()),
        vsdx::canonical_form(b.part("visio/pages/pages.xml").unwrap())
    );
    for name in [
        "visio/document.xml",
        "visio/pages/page1.xml",
        "visio/masters/masters.xml",
    ] {
        assert_eq!(
            a.part(name).unwrap(),
            b.part(name).unwrap(),
            "{name} changed"
        );
    }
}

/// #618: the last page never removes — `RemovePage` refuses at the
/// command door (the GUI contract, enforced where every consumer
/// meets it), so no `Editor` consumer can save a zero-page package.
#[test]
fn remove_page_refuses_the_last_page() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let err = ed.apply(RemovePage::new(0)).unwrap_err();
    assert!(
        err.to_string()
            .contains("a document keeps at least one page"),
        "unexpected error: {err:#}"
    );
    // The refusal landed nothing: the page is still there, and the
    // failed apply left no history entry.
    assert_eq!(ed.doc.pages.len(), 1);
    assert!(ed.undo().unwrap().is_none());
}

#[test]
fn remove_page_undo_restores_it() {
    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    // A second page first (#618): the last page refuses, so the
    // remove/undo cycle runs on a two-page document.
    ed.apply(AddPage::new("Page-2")).unwrap();
    ed.apply(RemovePage::new(0)).unwrap();
    assert_eq!(ed.doc.pages.len(), 1);
    let out = tmp.path().join("nopage1.vsdx");
    ed.save_as(&out).unwrap();
    let pkg = vsdx::Package::open(&out).unwrap();
    assert!(!pkg.part_names().contains(&"visio/pages/page1.xml"));
    assert!(pkg.part_names().contains(&"visio/pages/page2.xml"));
    let ct = String::from_utf8(pkg.part("[Content_Types].xml").unwrap().to_vec()).unwrap();
    assert!(!ct.contains("page1.xml"));

    ed.undo().unwrap();
    assert_eq!(ed.doc.pages.len(), 2);
    assert_eq!(ed.doc.pages[0].name, "Page-1");
    assert_eq!(ed.doc.pages[0].part, "visio/pages/page1.xml");
}

/// #137: a geometry vertex edit is one reversible row-cell pair —
/// SetRowCell on a synthetic polyline's row, single undo restores.
#[test]
fn geometry_row_cell_edit_single_undo() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let page0 = ed.doc.pages[0].id;
    let polyline = vsdx::model::Shape {
        id: 60,
        type_: Some("Shape".into()),
        sheet: {
            let mut s = vsdx::model::Sheet::default();
            s.set_cell("PinX", Cell::value("3"));
            s.set_cell("PinY", Cell::value("5"));
            s.set_cell("Width", Cell::value("2"));
            s.set_cell("Height", Cell::value("2"));
            s.children
                .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                    name: "Geometry".into(),
                    ix: 0,
                    rows: vec![
                        vsdx::model::Row {
                            ix: 1,
                            t: Some("MoveTo".into()),
                            cells: vec![
                                ("X".into(), Cell::value("0")),
                                ("Y".into(), Cell::value("0")),
                            ],
                            ..vsdx::model::Row::default()
                        },
                        vsdx::model::Row {
                            ix: 2,
                            t: Some("LineTo".into()),
                            cells: vec![
                                ("X".into(), Cell::value("2")),
                                ("Y".into(), Cell::value("2")),
                            ],
                            ..vsdx::model::Row::default()
                        },
                    ],
                    ..vsdx::model::Section::default()
                }));
            s
        },
        ..vsdx::model::Shape::default()
    };
    ed.apply(AddShape {
        page: page0,
        parent: None,
        shape: polyline,
    })
    .unwrap();
    let row_y = |ed: &dc_core::Editor| {
        ed.doc.pages[0]
            .shapes
            .iter()
            .find(|s| s.id == 60)
            .unwrap()
            .sheet
            .sections_named("Geometry")
            .iter()
            .find(|s| s.ix == 0)
            .unwrap()
            .rows
            .iter()
            .find(|r| r.ix == 2)
            .unwrap()
            .cell("Y")
            .and_then(|c| c.numeric())
            .unwrap()
    };
    assert_eq!(row_y(&ed), 2.0);
    let scope = dc_core::Scope::Shape {
        page: page0,
        shape: 60,
    };
    let mut cmds: Vec<Box<dyn dc_core::Command>> = vec![
        Box::new(dc_core::SetRowCell::new(
            scope.clone(),
            "Geometry",
            0,
            dc_core::commands::RowSel::Ix(2),
            "X",
            Cell::value("1.5"),
        )),
        Box::new(dc_core::SetRowCell::new(
            scope,
            "Geometry",
            0,
            dc_core::commands::RowSel::Ix(2),
            "Y",
            Cell::value("0.5"),
        )),
    ];
    ed.apply(dc_core::Macro::new(
        "move vertex",
        std::mem::take(&mut cmds),
    ))
    .unwrap();
    assert_eq!(row_y(&ed), 0.5, "the vertex moved");
    ed.undo().unwrap();
    assert_eq!(row_y(&ed), 2.0, "one undo restored the vertex");
}

/// #138: a container delete strips its members' membership rows in
/// the same Macro (one undo restores container and rows), and the
/// container carries the styled heading band (band + NoFill body
/// geometry, base-title row, count heading).
#[test]
fn container_delete_cleans_membership_rows() {
    use dc_core::commands::add_container;

    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    let page0 = ed.doc.pages[0].id;
    // Two plain members to wrap.
    ed.apply(AddShape {
        page: page0,
        parent: None,
        shape: vsdx::model::Shape {
            id: 50,
            type_: Some("Shape".into()),
            sheet: {
                let mut s = vsdx::model::Sheet::default();
                s.set_cell("PinX", Cell::value("2"));
                s.set_cell("PinY", Cell::value("5"));
                s.set_cell("Width", Cell::value("1"));
                s.set_cell("Height", Cell::value("1"));
                s
            },
            ..vsdx::model::Shape::default()
        },
    })
    .unwrap();
    ed.apply(AddShape {
        page: page0,
        parent: None,
        shape: vsdx::model::Shape {
            id: 51,
            type_: Some("Shape".into()),
            sheet: {
                let mut s = vsdx::model::Sheet::default();
                s.set_cell("PinX", Cell::value("4"));
                s.set_cell("PinY", Cell::value("5"));
                s.set_cell("Width", Cell::value("1"));
                s.set_cell("Height", Cell::value("1"));
                s
            },
            ..vsdx::model::Shape::default()
        },
    })
    .unwrap();
    let cid = dc_core::commands::next_shape_id(&ed.doc, page0);
    ed.apply(add_container(
        page0,
        cid,
        &[50, 51],
        (1.0, 4.0, 4.0, 3.0),
        "Panel",
    ))
    .unwrap();

    // Styled band (#138 §2): two geometry sections — the band filled,
    // the body NoFill — the base-title row, and the count heading.
    {
        let cont = ed.doc.pages[0].shapes.iter().find(|s| s.id == cid).unwrap();
        let geos = cont.sheet.sections_named("Geometry");
        assert_eq!(geos.len(), 2, "band + body sections");
        assert!(geos[0].cells.is_empty(), "the band carries fill");
        assert!(
            geos[1]
                .cells
                .iter()
                .any(|(n, c)| n == "NoFill" && c.numeric() == Some(1.0)),
            "the body is outline-only"
        );
        let title = cont
            .sheet
            .sections_named("User")
            .iter()
            .find_map(|sec| {
                sec.named_row("msvSDContainerTitle")
                    .and_then(|r| r.cell("Value"))
                    .and_then(|c| c.v.clone())
            })
            .unwrap();
        assert_eq!(title, "Panel");
        assert_eq!(cont.sheet.text.as_deref(), Some("Panel (2)"));
    }

    // Delete with cleanup folded in (the GUI's delete_one shape):
    let mut cmds: Vec<Box<dyn dc_core::Command>> = vec![Box::new(RemoveShape::new(page0, cid))];
    cmds.extend(dc_core::container_membership_cleanup(
        &ed.doc,
        page0,
        &[cid],
    ));
    ed.apply(dc_core::Macro::new("delete container", cmds))
        .unwrap();
    let rows = |ed: &dc_core::Editor| {
        ed.doc.pages[0]
            .shapes
            .iter()
            .flat_map(|s| s.sheet.sections_named("User"))
            .filter(|sec| sec.named_row("msvSDContainerShape").is_some())
            .count()
    };
    assert_eq!(rows(&ed), 0, "no dangling membership rows after delete");
    assert!(
        ed.doc.pages[0].shapes.iter().all(|s| s.id != cid),
        "the container is gone"
    );

    // Save → reparse keeps the cleanup (no rows in the file).
    let out = tmp.path().join("cleaned.vsdx");
    ed.save_as(&out).unwrap();
    let back = dc_core::Editor::open(&out).unwrap();
    let rows_back = back.doc.pages[0]
        .shapes
        .iter()
        .flat_map(|s| s.sheet.sections_named("User"))
        .filter(|sec| sec.named_row("msvSDContainerShape").is_some())
        .count();
    assert_eq!(rows_back, 0, "the written file carries no dangling rows");

    // ONE undo restores the container and both rows together.
    ed.undo().unwrap();
    assert_eq!(rows(&ed), 2, "one undo restored the membership rows");
    assert!(ed.doc.pages[0].shapes.iter().any(|s| s.id == cid));

    // #138 branch review: deleting the container AND its members in
    // one Macro (the marquee+Delete case) must succeed — the cleanup
    // skips shapes the same delete removes, instead of erroring on
    // rows of already-removed shapes.
    let mut cmds: Vec<Box<dyn dc_core::Command>> = vec![];
    for id in [cid, 50, 51] {
        cmds.push(Box::new(RemoveShape::new(page0, id)));
    }
    cmds.extend(dc_core::container_membership_cleanup(
        &ed.doc,
        page0,
        &[cid, 50, 51],
    ));
    ed.apply(dc_core::Macro::new("delete container + members", cmds))
        .unwrap();
    assert!(
        ed.doc.pages[0]
            .shapes
            .iter()
            .all(|s| ![cid, 50, 51].contains(&s.id)),
        "the container and both members are gone, no error"
    );
    ed.undo().unwrap();
    assert_eq!(
        rows(&ed),
        2,
        "undo brings back container, members, and rows"
    );

    // #95 branch review: into_group with the parent among the members
    // refuses BEFORE any mutation — nothing detaches.
    let g1 = dc_core::commands::next_shape_id(&ed.doc, page0);
    ed.apply(dc_core::commands::GroupShapes::new(page0, vec![50, 51]))
        .unwrap();
    let bad = dc_core::commands::GroupShapes::into_group(page0, vec![50, g1], g1, (0.0, 0.0));
    let err = ed.apply(bad).unwrap_err();
    assert!(err.to_string().contains("own member"), "{err}");
    // 50 and 51 stay nested inside g1 (top-level holds only g1).
    assert!(
        ed.doc.pages[0]
            .shapes
            .iter()
            .all(|s| ![50, 51].contains(&s.id)),
        "50 and 51 stayed grouped inside {g1} — nothing mutated"
    );
    assert!(
        ed.doc.pages[0].shapes.iter().any(|s| s.id == g1),
        "the group itself is untouched"
    );
}

/// #69: a group resize scales its members — literal Xform cells
/// (positions, loc-pins, sizes) scale by the group's factors; a
/// GUARDed member keeps its size while its position still scales;
/// nested groups recurse with the same factors.
#[test]
fn scale_group_members_scales_literals_guards_and_nesting() {
    use dc_core::scale_group_members;

    // Literal member cell helper.
    let lit = |v: &str| Cell::value(v);
    let member = |id: i64, guard_width: bool| {
        let mut m = Shape {
            id,
            type_: Some("Shape".into()),
            ..Shape::default()
        };
        m.sheet.set_cell("PinX", lit("1"));
        m.sheet.set_cell("PinY", lit("0.5"));
        m.sheet.set_cell("Width", lit("2"));
        m.sheet.set_cell("Height", lit("1"));
        if guard_width {
            let mut c = Cell::value("2");
            c.f = Some("GUARD(2)".into());
            m.sheet.set_cell("Width", c);
        }
        m
    };
    // Nested group N holding member 3.
    let mut nested = Shape {
        id: 2,
        type_: Some("Group".into()),
        ..Shape::default()
    };
    nested.sheet.set_cell("Width", lit("2"));
    nested.sheet.set_cell("Height", lit("1"));
    nested.sub_shapes.push(member(3, false));
    // Outer group G holding member 1 (guarded width) and N.
    let mut outer = Shape {
        id: 10,
        type_: Some("Group".into()),
        ..Shape::default()
    };
    outer.sub_shapes.push(member(1, true));
    outer.sub_shapes.push(nested);

    let doc = Document {
        pages: vec![vsdx::model::Page {
            id: 0,
            name: "P1".into(),
            shapes: vec![outer],
            ..vsdx::model::Page::default()
        }],
        ..bare_doc()
    };
    // Double the width, halve the height.
    let cmds = scale_group_members(&doc, 0, 10, 2.0, 0.5);
    let mut ed = dc_core::Editor::new(doc);
    ed.apply(dc_core::Macro::new("scale members", cmds))
        .unwrap();

    let page = &ed.doc.pages[0];
    let cell = |sid: i64, n: &str| {
        vsdx::model::find_shape_by_id(&page.shapes, sid)
            .unwrap()
            .sheet
            .cell(n)
            .and_then(|c| c.numeric())
            .unwrap()
    };
    // Member 1: GUARDed Width keeps 2; everything else scales.
    assert_eq!(
        cell(1, "Width"),
        2.0,
        "the GUARDed size keeps its dimension"
    );
    assert_eq!(cell(1, "Height"), 0.5, "the free size axis scales");
    assert_eq!(cell(1, "PinX"), 2.0, "position scales under the guard");
    assert_eq!(cell(1, "PinY"), 0.25);
    // Nested group's own Xform scales, and its member follows with the
    // SAME factors (once — the no-scale convention means the child
    // group's Width scaling does not propagate on its own).
    assert_eq!(cell(2, "Width"), 4.0, "the nested group's frame scales");
    assert_eq!(
        cell(3, "Width"),
        4.0,
        "the nested member scales exactly once"
    );
    assert_eq!(cell(3, "PinY"), 0.25);

    // One undo reverts every member edit.
    ed.undo().unwrap();
    let page = &ed.doc.pages[0];
    let cell = |sid: i64, n: &str| {
        vsdx::model::find_shape_by_id(&page.shapes, sid)
            .unwrap()
            .sheet
            .cell(n)
            .and_then(|c| c.numeric())
            .unwrap()
    };
    assert_eq!(cell(1, "PinX"), 1.0, "one undo restored the members");
    assert_eq!(cell(3, "Width"), 2.0);
}

/// #475 S12 (closing round): a width-locked child group keeps its
/// size AND its local pin — `LocPin` is local to the geometry the
/// lock held, so scaling it by the frame factor would shift the
/// contents off the pin (only the POSITION cells scale; the locked
/// axis's subtree factor is the kept size's own ratio, 1.0).
#[test]
fn scale_keeps_a_locked_child_groups_local_pin() {
    let lit = |v: &str| Cell::value(v);
    // The width-locked child group: literal size, pin local to it.
    let mut locked = Shape {
        id: 2,
        type_: Some("Group".into()),
        ..Shape::default()
    };
    locked.sheet.set_cell("LockWidth", lit("1"));
    locked.sheet.set_cell("PinX", lit("3"));
    locked.sheet.set_cell("PinY", lit("1"));
    locked.sheet.set_cell("LocPinX", lit("1"));
    locked.sheet.set_cell("LocPinY", lit("0.5"));
    locked.sheet.set_cell("Width", lit("2"));
    locked.sheet.set_cell("Height", lit("1"));
    let mut leaf = Shape {
        id: 3,
        type_: Some("Shape".into()),
        ..Shape::default()
    };
    leaf.sheet.set_cell("PinX", lit("1"));
    leaf.sheet.set_cell("LocPinX", lit("0.5"));
    leaf.sheet.set_cell("Width", lit("1"));
    leaf.sheet.set_cell("Height", lit("0.5"));
    locked.sub_shapes.push(leaf);
    let mut outer = Shape {
        id: 10,
        type_: Some("Group".into()),
        ..Shape::default()
    };
    outer.sub_shapes.push(locked);
    let doc = Document {
        pages: vec![vsdx::model::Page {
            id: 0,
            name: "P1".into(),
            shapes: vec![outer],
            ..vsdx::model::Page::default()
        }],
        ..bare_doc()
    };

    let cmds = dc_core::scale_group_members(&doc, 0, 10, 2.0, 2.0);
    let mut ed = dc_core::Editor::new(doc);
    ed.apply(dc_core::Macro::new("scale members", cmds))
        .unwrap();
    let cell = |sid: i64, n: &str| {
        vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid)
            .unwrap()
            .sheet
            .cell(n)
            .and_then(|c| c.numeric())
            .unwrap()
    };
    // The locked axis keeps size, local pin AND subtree together.
    assert_eq!(cell(2, "Width"), 2.0, "the locked size keeps");
    assert_eq!(
        cell(2, "LocPinX"),
        1.0,
        "the local pin keeps with the size it is local to"
    );
    assert_eq!(cell(2, "PinX"), 6.0, "the position still scales");
    assert_eq!(cell(2, "Height"), 2.0, "the free size axis scales");
    assert_eq!(cell(2, "LocPinY"), 1.0, "the free axis's pin scales");
    assert_eq!(
        cell(3, "Width"),
        1.0,
        "the locked axis's subtree keeps (the S10 cancellation)"
    );
    assert_eq!(cell(3, "Height"), 1.0, "the free axis's subtree scales");
}

/// #475 S12 (closing round): a master-backed child group whose LOCKED
/// size is formula-driven still grows with the frame — the cache
/// refresh's authoritative path recomputes it — so the member walk
/// scales its subtree by the formula's own growth ratio instead of a
/// blanket no-op: the frame must not grow without its contents.
#[test]
fn scale_follows_a_locked_formula_driven_groups_growth() {
    let c = |v: &str, f: Option<&str>| Cell {
        v: Some(v.to_string()),
        f: f.map(|s| s.to_string()),
        ..Cell::default()
    };
    // Master 0: a 4×2 root group with a sub GROUP whose Width stretches
    // with the master root (Sheet.1!Width*0.5) and a plain literal
    // Height.
    let mut mroot = Shape {
        id: 1,
        type_: Some("Group".into()),
        ..Shape::default()
    };
    mroot.sheet.set_cell("Width", Cell::value("4"));
    mroot.sheet.set_cell("Height", Cell::value("2"));
    let mut msub = Shape {
        id: 2,
        type_: Some("Group".into()),
        ..Shape::default()
    };
    for (n, v, f) in [
        ("PinX", "1", None),
        ("PinY", "0.5", None),
        ("Width", "2", Some("Sheet.1!Width*0.5")),
        ("Height", "1", None),
        ("LocPinX", "1", Some("Width*0.5")),
        ("LocPinY", "0.5", None),
    ] {
        msub.sheet.set_cell(n, c(v, f));
    }
    mroot.sub_shapes.push(msub);

    // Instance: the root carries master 0 at its own dims (2×1); the
    // sub is pinned to master shape 2, carries the F='Inh' snapshots
    // real instances ship, and — the point — a LockWidth: the size is
    // the master's to recompute, and the walk must follow it.
    let mut iroot = Shape {
        id: 10,
        type_: Some("Group".into()),
        master: Some(0),
        ..Shape::default()
    };
    iroot.sheet.set_cell("Width", Cell::value("2"));
    iroot.sheet.set_cell("Height", Cell::value("1"));
    let mut isub = Shape {
        id: 11,
        type_: Some("Group".into()),
        master: Some(0),
        master_shape: Some(2),
        ..Shape::default()
    };
    for (n, v, f) in [
        ("PinX", "0.5", Some("Inh")),
        ("PinY", "0.5", Some("Inh")),
        ("Width", "1", Some("Inh")),
        ("Height", "1", Some("Inh")),
        ("LocPinX", "0.5", Some("Inh")),
        ("LocPinY", "0.5", Some("Inh")),
    ] {
        isub.sheet.set_cell(n, c(v, f));
    }
    isub.sheet.set_cell("LockWidth", Cell::value("1"));
    // A literal member inside the locked group: its scaling is the
    // assertion — the growth the formula produces, not a no-op.
    let mut ileaf = Shape {
        id: 12,
        type_: Some("Shape".into()),
        ..Shape::default()
    };
    for (n, v) in [
        ("PinX", "0.5"),
        ("PinY", "0.5"),
        ("Width", "0.5"),
        ("Height", "0.5"),
    ] {
        ileaf.sheet.set_cell(n, Cell::value(v));
    }
    isub.sub_shapes.push(ileaf);
    iroot.sub_shapes.push(isub);

    let doc = Document {
        pages: vec![vsdx::model::Page {
            id: 0,
            name: "P1".into(),
            shapes: vec![iroot],
            ..vsdx::model::Page::default()
        }],
        masters: vec![vsdx::model::Master {
            id: 0,
            name_u: Some("StretchG".into()),
            shapes: vec![mroot],
            ..vsdx::model::Master::default()
        }],
        ..bare_doc()
    };

    // Double both axes of the resized root.
    let cmds = dc_core::scale_group_members(&doc, 0, 10, 2.0, 2.0);
    let mut ed = dc_core::Editor::new(doc);
    ed.apply(dc_core::Macro::new("scale members", cmds))
        .unwrap();
    let cell = |sid: i64, n: &str| {
        vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid)
            .unwrap()
            .sheet
            .cell(n)
            .and_then(|c| c.numeric())
            .unwrap()
    };
    // The stretch formula doubles with the frame (2 → 4 at the master
    // root's new dims): the locked group's literal member follows the
    // growth, exactly as its `F='Inh'` caches will once the refresh
    // recomputes them.
    assert_eq!(
        cell(12, "Width"),
        1.0,
        "the literal member follows the locked group's formula growth"
    );
    assert_eq!(
        cell(12, "PinX"),
        1.0,
        "the member's position follows the same subtree factor"
    );
    // The free (unlocked) axis scales by the frame factor as always.
    assert_eq!(cell(12, "Height"), 1.0);
}

/// #475 S12 closing round, CodeRabbit round 2: the same fixture with
/// the child group's Width a LOCAL LITERAL (an instance override —
/// the walk's lock keeps it) instead of the inherited snapshot. The
/// subtree follows the frame's OWN growth — the literal never grows,
/// so the members keep inside a frame that stayed — while the
/// master's stretch formula stays live for genuinely inherited sizes
/// (the sibling test above).
#[test]
fn scale_keeps_a_locked_literal_groups_subtree() {
    let c = |v: &str, f: Option<&str>| Cell {
        v: Some(v.to_string()),
        f: f.map(|s| s.to_string()),
        ..Cell::default()
    };
    // Master 0: a 4×2 root group with a sub GROUP whose Width
    // stretches with the master root (Sheet.1!Width*0.5) — a formula
    // the INSTANCE overrides with its own locked literal.
    let mut mroot = Shape {
        id: 1,
        type_: Some("Group".into()),
        ..Shape::default()
    };
    mroot.sheet.set_cell("Width", Cell::value("4"));
    mroot.sheet.set_cell("Height", Cell::value("2"));
    let mut msub = Shape {
        id: 2,
        type_: Some("Group".into()),
        ..Shape::default()
    };
    for (n, v, f) in [
        ("PinX", "1", None),
        ("PinY", "0.5", None),
        ("Width", "2", Some("Sheet.1!Width*0.5")),
        ("Height", "1", None),
        ("LocPinX", "1", Some("Width*0.5")),
        ("LocPinY", "0.5", None),
    ] {
        msub.sheet.set_cell(n, c(v, f));
    }
    mroot.sub_shapes.push(msub);

    // Instance: the root carries master 0 at 2×1; the sub is pinned
    // to master shape 2 and — the point — carries a LOCAL literal
    // Width of 1 with a LockWidth: the walk keeps the literal, and
    // the growth the subtree follows must derive from that literal,
    // not from the master formula behind the inherited size.
    let mut iroot = Shape {
        id: 10,
        type_: Some("Group".into()),
        master: Some(0),
        ..Shape::default()
    };
    iroot.sheet.set_cell("Width", Cell::value("2"));
    iroot.sheet.set_cell("Height", Cell::value("1"));
    let mut isub = Shape {
        id: 11,
        type_: Some("Group".into()),
        master: Some(0),
        master_shape: Some(2),
        ..Shape::default()
    };
    for (n, v, f) in [
        ("PinX", "0.5", Some("Inh")),
        ("PinY", "0.5", Some("Inh")),
        ("Width", "1", None),
        ("Height", "1", Some("Inh")),
        ("LocPinX", "0.5", Some("Inh")),
        ("LocPinY", "0.5", Some("Inh")),
    ] {
        isub.sheet.set_cell(n, c(v, f));
    }
    isub.sheet.set_cell("LockWidth", Cell::value("1"));
    let mut ileaf = Shape {
        id: 12,
        type_: Some("Shape".into()),
        ..Shape::default()
    };
    for (n, v) in [
        ("PinX", "0.5"),
        ("PinY", "0.5"),
        ("Width", "0.5"),
        ("Height", "0.5"),
    ] {
        ileaf.sheet.set_cell(n, Cell::value(v));
    }
    isub.sub_shapes.push(ileaf);
    iroot.sub_shapes.push(isub);

    let doc = Document {
        pages: vec![vsdx::model::Page {
            id: 0,
            name: "P1".into(),
            shapes: vec![iroot],
            ..vsdx::model::Page::default()
        }],
        masters: vec![vsdx::model::Master {
            id: 0,
            name_u: Some("StretchG".into()),
            shapes: vec![mroot],
            ..vsdx::model::Master::default()
        }],
        ..bare_doc()
    };

    // Double both axes of the resized root.
    let cmds = dc_core::scale_group_members(&doc, 0, 10, 2.0, 2.0);
    let mut ed = dc_core::Editor::new(doc);
    ed.apply(dc_core::Macro::new("scale members", cmds))
        .unwrap();
    let cell = |sid: i64, n: &str| {
        vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid)
            .unwrap()
            .sheet
            .cell(n)
            .and_then(|c| c.numeric())
            .unwrap()
    };
    // The locked literal frame stays 1: the walk never writes it.
    assert_eq!(
        cell(11, "Width"),
        1.0,
        "the lock keeps the instance's literal size"
    );
    // The literal member inside keeps its size and place — the frame
    // that stayed is the members' whole world.
    assert_eq!(
        cell(12, "Width"),
        0.5,
        "the member keeps inside the literal frame the lock held"
    );
    assert_eq!(cell(12, "PinX"), 0.5);
    // The free (unlocked) axis scales by the frame factor as always,
    // and the locked group's POSITION keeps scaling too (a lock
    // keeps size, not place).
    assert_eq!(cell(12, "Height"), 1.0);
    assert_eq!(cell(11, "PinX"), 1.0);
}

/// PR #659 round: the OWNED-formula arm between the two siblings — a
/// locked child group whose Width carries a real formula of its own
/// (`V="1" F="Sheet.1!Width*0.5"`) grows with the frame (the growth
/// rule's own-ownership branch), but the walk's lock skip left the
/// formula's numeric V cache at 1 — the renderer reads the cache
/// first, so the child drew 1 wide while its contents doubled.
/// `SetCellCache` now re-lands the formula's new answer as the V,
/// formula preserved; a locked literal still stays untouched (the
/// sibling test above pins that arm).
#[test]
fn scale_refreshes_a_locked_formula_owned_sizes_cache() {
    let c = |v: &str, f: Option<&str>| Cell {
        v: Some(v.to_string()),
        f: f.map(|s| s.to_string()),
        ..Cell::default()
    };
    // Master 0: just the 4×2 root — the child's formula is its OWN,
    // so the master needs no sub at all (the env's `Sheet.1!Width`
    // comes from the master root's id).
    let mut mroot = Shape {
        id: 1,
        type_: Some("Group".into()),
        ..Shape::default()
    };
    mroot.sheet.set_cell("Width", Cell::value("4"));
    mroot.sheet.set_cell("Height", Cell::value("2"));

    // Instance root at 2×1; the locked child group carries the OWNED
    // stretch formula and a LockWidth, with a literal member inside.
    let mut iroot = Shape {
        id: 10,
        type_: Some("Group".into()),
        master: Some(0),
        ..Shape::default()
    };
    iroot.sheet.set_cell("Width", Cell::value("2"));
    iroot.sheet.set_cell("Height", Cell::value("1"));
    let mut isub = Shape {
        id: 11,
        type_: Some("Group".into()),
        ..Shape::default()
    };
    for (n, v, f) in [
        ("PinX", "0.5", None),
        ("PinY", "0.5", None),
        ("Width", "1", Some("Sheet.1!Width*0.5")),
        ("Height", "1", None),
        ("LocPinX", "0.5", None),
        ("LocPinY", "0.5", None),
    ] {
        isub.sheet.set_cell(n, c(v, f));
    }
    isub.sheet.set_cell("LockWidth", Cell::value("1"));
    let mut ileaf = Shape {
        id: 12,
        type_: Some("Shape".into()),
        ..Shape::default()
    };
    for (n, v) in [
        ("PinX", "0.5"),
        ("PinY", "0.5"),
        ("Width", "0.5"),
        ("Height", "0.5"),
    ] {
        ileaf.sheet.set_cell(n, Cell::value(v));
    }
    isub.sub_shapes.push(ileaf);
    iroot.sub_shapes.push(isub);

    let doc = Document {
        pages: vec![vsdx::model::Page {
            id: 0,
            name: "P1".into(),
            shapes: vec![iroot],
            ..vsdx::model::Page::default()
        }],
        masters: vec![vsdx::model::Master {
            id: 0,
            name_u: Some("OwnStretchG".into()),
            shapes: vec![mroot],
            ..vsdx::model::Master::default()
        }],
        ..bare_doc()
    };

    // Double both axes of the resized root.
    let cmds = dc_core::scale_group_members(&doc, 0, 10, 2.0, 2.0);
    let mut ed = dc_core::Editor::new(doc);
    ed.apply(dc_core::Macro::new("scale members", cmds))
        .unwrap();
    let sh = |sid: i64| vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid).unwrap();
    let cell = |sid: i64, n: &str| sh(sid).sheet.cell(n).and_then(|c| c.numeric()).unwrap();
    // The regression: the owned formula's numeric cache follows its
    // own growth (1 → 2 at the root's new dims) — the frame no
    // longer draws a width its contents outgrew.
    assert_eq!(
        cell(11, "Width"),
        2.0,
        "the owned formula's V cache refreshes to its new answer"
    );
    // The formula is preserved — it stays the value's source.
    assert_eq!(
        sh(11).sheet.cell("Width").and_then(|c| c.f.as_deref()),
        Some("Sheet.1!Width*0.5"),
        "the cache refresh never touches the formula"
    );
    // The subtree follows the same growth, as the walk always made it.
    assert_eq!(
        cell(12, "Width"),
        1.0,
        "the literal member follows the growth"
    );
    assert_eq!(
        cell(12, "PinX"),
        1.0,
        "the member's position follows it too"
    );
    assert_eq!(
        cell(12, "Height"),
        1.0,
        "the free axis scales by the frame factor"
    );
}

/// #68: a new page's PageSheet is seeded from its source — size
/// always, the scale cells only when the source carries them — with
/// the document's last page as the default source, an explicit page
/// via `seeded_from`, and the capture replaying exactly across redo.
#[test]
fn add_page_seeds_sheet_setup_from_source() {
    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    let cell = |ed: &Editor, page: usize, n: &str| -> Option<f64> {
        ed.doc.pages[page]
            .sheet()
            .and_then(|s| s.cell(n))
            .and_then(|c| c.numeric())
    };

    // Default source = the document's last page: the fixture's letter
    // sheet. Scale cells the source lacks are not invented.
    ed.apply(AddPage::new("Page-2")).unwrap();
    assert_eq!(
        cell(&ed, 1, "PageWidth"),
        Some(8.5),
        "width seeded from the source page"
    );
    assert_eq!(
        cell(&ed, 1, "PageHeight"),
        Some(11.0),
        "height seeded from the source page"
    );
    assert_eq!(cell(&ed, 1, "PageScale"), None, "no scale cells invented");

    // Save → reparse: the seeded cells persist in the written package.
    let out = tmp.path().join("seeded.vsdx");
    ed.save_as(&out).unwrap();
    let back = Editor::open(&out).unwrap();
    assert_eq!(cell(&back, 1, "PageWidth"), Some(8.5));
    assert_eq!(cell(&back, 1, "PageHeight"), Some(11.0));

    // An explicit source beats the last-page default: grow page 2,
    // then add from page 0.
    ed.apply(SetCell::new(
        Scope::PageSheet { page: 1 },
        "PageWidth",
        Cell::value("5"),
    ))
    .unwrap();
    ed.apply(AddPage::seeded_from("Page-3", 0)).unwrap();
    assert_eq!(
        cell(&ed, 2, "PageWidth"),
        Some(8.5),
        "seeded_from pins the source page"
    );
    ed.undo().unwrap(); // drop Page-3

    // The default source follows the last page (now 5 in wide), and
    // undo/redo replay the captured setup exactly.
    ed.apply(AddPage::new("Page-4")).unwrap();
    assert_eq!(
        cell(&ed, 2, "PageWidth"),
        Some(5.0),
        "the default source is the last page"
    );
    ed.undo().unwrap();
    assert_eq!(
        ed.doc.pages.len(),
        2,
        "undo removes the seeded page cleanly"
    );
    ed.redo().unwrap();
    assert_eq!(ed.doc.pages.len(), 3, "redo brings it back");
    assert_eq!(
        cell(&ed, 2, "PageWidth"),
        Some(5.0),
        "redo replays the captured setup"
    );

    // A stale explicit source errors instead of silently seeding from
    // the last page (#68 review).
    assert!(ed.apply(AddPage::seeded_from("Bad", 999)).is_err());
    assert_eq!(ed.doc.pages.len(), 3, "the failed add changed nothing");
}

#[test]
fn rename_and_move_page() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    ed.apply(AddPage::new("Page-2")).unwrap();
    ed.apply(AddPage::new("Page-3")).unwrap();
    ed.apply(RenamePage::new(1, "Middle")).unwrap();
    assert_eq!(ed.doc.pages[1].name, "Middle");
    assert!(ed.doc.pages[1]
        .attrs
        .iter()
        .any(|(k, v)| k == "NameU" && v == "Middle"));
    ed.undo().unwrap();
    assert_eq!(ed.doc.pages[1].name, "Page-2");
    assert!(ed.doc.pages[1]
        .attrs
        .iter()
        .any(|(k, v)| k == "NameU" && v == "Page-2"));

    ed.apply(MovePage { from: 2, to: 0 }).unwrap();
    let names: Vec<&str> = ed.doc.pages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["Page-3", "Page-1", "Page-2"]);
    ed.undo().unwrap();
    let names: Vec<&str> = ed.doc.pages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["Page-1", "Page-2", "Page-3"]);
}

#[test]
fn duplicate_page_clones_content_with_fresh_identity() {
    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    ed.apply(DuplicatePage::new(0)).unwrap();
    assert_eq!(ed.doc.pages.len(), 2);
    let src = &ed.doc.pages[0];
    let copy = &ed.doc.pages[1];
    assert_ne!(copy.id, src.id, "fresh page id");
    assert_eq!(copy.part, "visio/pages/page2.xml", "own part");
    assert_eq!(copy.name, src.name, "name kept; the UI renames");
    assert_eq!(copy.shapes.len(), src.shapes.len(), "shapes deep-cloned");
    assert_eq!(
        copy.shapes[0].id, src.shapes[0].id,
        "shape ids are page-local"
    );
    let rid_of = |p: &vsdx::model::Page| {
        p.children.iter().find_map(|c| match c {
            vsdx::model::IndexChild::Rel(attrs) => attrs
                .iter()
                .find(|(k, _)| k == "r:id")
                .map(|(_, v)| v.clone()),
            _ => None,
        })
    };
    assert_ne!(rid_of(copy).unwrap(), rid_of(src).unwrap(), "fresh r:id");

    // Save → reparse: the duplicate is materialized as its own part
    // with the cloned shapes.
    let out = tmp.path().join("dup.vsdx");
    ed.save_as(&out).unwrap();
    let pkg = vsdx::Package::open(&out).unwrap();
    assert!(pkg.part_names().contains(&"visio/pages/page2.xml"));
    let reparsed = vsdx::parse::parse(&out).unwrap();
    assert_eq!(reparsed.pages.len(), 2);
    assert_eq!(
        reparsed.pages[1].shapes.len(),
        reparsed.pages[0].shapes.len(),
        "clone keeps every shape"
    );

    // Undo returns to one page; redo re-materializes the copy.
    ed.undo().unwrap();
    assert_eq!(ed.doc.pages.len(), 1);
    ed.redo().unwrap();
    assert_eq!(ed.doc.pages.len(), 2);
}

#[test]
fn multi_page_save_reload_preserves_names_order_and_edits() {
    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    ed.apply(AddPage::new("Middle")).unwrap();
    // Edit page 2 through its own duplicate of the source shape.
    ed.apply(DuplicatePage::new(0)).unwrap();
    let page2 = ed.doc.pages[1].id;
    let sid = ed.doc.pages[1].shapes[0].id;
    // Scope addresses pages by ID, not index.
    ed.apply(SetText::new(
        Scope::Shape {
            page: page2,
            shape: sid,
        },
        "page two edit",
    ))
    .unwrap();
    ed.apply(RenamePage::new(page2, "Renamed-2")).unwrap();
    ed.apply(MovePage { from: 1, to: 0 }).unwrap();

    let out = tmp.path().join("multi.vsdx");
    ed.save_as(&out).unwrap();
    let re = vsdx::parse::parse(&out).unwrap();
    let names: Vec<&str> = re.pages.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["Renamed-2", "Page-1", "Middle"],
        "order survives"
    );
    let text = |p: &vsdx::model::Page| {
        p.shapes[0]
            .sheet
            .text
            .as_deref()
            .unwrap_or_default()
            .to_string()
    };
    assert_eq!(text(&re.pages[0]), "page two edit", "edit follows its page");
    assert_ne!(text(&re.pages[1]), "page two edit", "source untouched");
}

// ---------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------

#[test]
fn add_and_remove_shape_undo() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let id = dc_core::commands::next_shape_id(&ed.doc, 0);
    assert_eq!(id, 3);
    let mut shape = Shape {
        id,
        type_: Some("Shape".into()),
        ..Shape::default()
    };
    shape.sheet.set_cell("PinX", Cell::value("1"));
    ed.apply(AddShape {
        page: 0,
        parent: None,
        shape,
    })
    .unwrap();
    assert!(vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 3).is_some());
    ed.undo().unwrap();
    assert!(vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 3).is_none());

    ed.apply(RemoveShape::new(0, 2)).unwrap();
    assert!(vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).is_none());
    ed.undo().unwrap();
    let restored = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    assert_eq!(restored.name_u.as_deref(), Some("BoxFromMaster"));
    assert_eq!(restored.master, Some(7));
}

// ---------------------------------------------------------------------------
// Connections
// ---------------------------------------------------------------------------

#[test]
fn connects_parse_store_idempotent_and_editable() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;

    // Page-level: one connection from the fixture.
    let conns = ConnectsOwner::Page(0).read_connects(&ed.doc).unwrap();
    assert_eq!(conns.list.len(), 1);
    assert_eq!(conns.list[0].from_cell, "BeginX");
    assert_eq!(conns.list[0].from_part, 9);
    assert_eq!(conns.list[0].to_cell, "PinX");

    // Master-level: two connections, corpus-shaped.
    let mconns = ConnectsOwner::Master(7).read_connects(&ed.doc).unwrap();
    assert_eq!(mconns.list.len(), 2);
    assert_eq!(mconns.list[0].from_sheet, 60);
    assert_eq!(mconns.list[0].to_part, 100);
    assert_eq!(mconns.list[1].from_part, 9);

    // Unmodified parse → store is byte-stable (inner XML unchanged).
    let before_inner = ed.doc.pages[0]
        .contents_raw
        .iter()
        .find(|r| r.name == "Connects")
        .map(|r| r.inner.clone())
        .unwrap();
    let c = ConnectsOwner::Page(0).read_connects(&ed.doc).unwrap();
    ConnectsOwner::Page(0)
        .host(&mut ed.doc)
        .unwrap()
        .set_connects(&c);
    let after_inner = ed.doc.pages[0]
        .contents_raw
        .iter()
        .find(|r| r.name == "Connects")
        .map(|r| r.inner.clone())
        .unwrap();
    assert_eq!(before_inner, after_inner);

    // Add + undo round the package.
    ed.apply(AddConnect {
        owner: ConnectsOwner::Page(0),
        connect: Connect::new(2, "EndX", 12, 1, "PinX", 0),
    })
    .unwrap();
    assert_eq!(
        ConnectsOwner::Page(0)
            .read_connects(&ed.doc)
            .unwrap()
            .list
            .len(),
        2
    );
    ed.undo().unwrap();
    assert_eq!(
        ConnectsOwner::Page(0)
            .read_connects(&ed.doc)
            .unwrap()
            .list
            .len(),
        1
    );

    // RemoveConnect by index.
    ed.apply(RemoveConnect::new(ConnectsOwner::Page(0), 0))
        .unwrap();
    assert!(ConnectsOwner::Page(0)
        .read_connects(&ed.doc)
        .unwrap()
        .list
        .is_empty());
    // An empty Connects is dropped entirely.
    assert!(!ed.doc.pages[0]
        .contents_raw
        .iter()
        .any(|r| r.name == "Connects"));
    ed.undo().unwrap();
    assert_eq!(
        ConnectsOwner::Page(0)
            .read_connects(&ed.doc)
            .unwrap()
            .list
            .len(),
        1
    );
}

#[test]
fn connects_edit_survives_save_and_reparse() {
    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    ed.apply(AddConnect {
        owner: ConnectsOwner::Page(0),
        connect: Connect::new(2, "EndX", 12, 1, "PinX", 0),
    })
    .unwrap();
    let out = tmp.path().join("conn.vsdx");
    ed.save_as(&out).unwrap();
    let reparsed = vsdx::parse::parse(&out).unwrap();
    let conns = reparsed.pages[0].connects();
    assert_eq!(conns.list.len(), 2);
    assert_eq!(conns.list[1].from_cell, "EndX");
    assert_eq!(conns.list[1].from_part, 12);
}

// #619: the AddConnect door refuses endpoints that resolve to no
// shape on the owner — a dangling <Connect> row is never authored
// (and #497's validator-side rule then never fires on a
// Tarahi-authored package).
#[test]
fn add_connect_refuses_endpoints_that_resolve_to_nothing() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;

    // Page 0 carries shapes 1 and 2; 999 and 888 are on no sheet.
    // Each missing endpoint is refused BY NAME, mirroring the owner's
    // own `page {id} not found`, and nothing is authored — the list
    // keeps its one fixture record (a failed apply never reaches the
    // history push, so no undo step exists either).
    for (name, id, connect) in [
        (
            "FromSheet",
            999,
            Connect::new(999, "BeginX", 9, 1, "PinX", 0),
        ),
        ("ToSheet", 888, Connect::new(2, "EndX", 12, 888, "PinX", 0)),
    ] {
        let err = ed
            .apply(AddConnect {
                owner: ConnectsOwner::Page(0),
                connect,
            })
            .unwrap_err()
            .to_string();
        assert!(
            err.contains(&format!("{name} {id} not found on page:0")),
            "the refusal names the missing endpoint: {err}"
        );
        assert_eq!(
            ConnectsOwner::Page(0)
                .read_connects(&ed.doc)
                .unwrap()
                .list
                .len(),
            1,
            "the refused connect is not stored"
        );
    }

    // Master owners resolve against the master's own shapes — the
    // fixture's master 7 carries shape 1 only.
    let err = ed
        .apply(AddConnect {
            owner: ConnectsOwner::Master(7),
            connect: Connect::new(1, "BeginX", 9, 999, "PinX", 0),
        })
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("ToSheet 999 not found on master:7"),
        "the master arm refuses its missing endpoint: {err}"
    );

    // A missing OWNER is not this helper's refusal — `None`, as its
    // documented contract says (the code used to match the first
    // endpoint instead); `read_connects_editable` raises the owner's
    // own `page {id} not found` first at the door, so apply keeps
    // that message.
    assert!(ConnectsOwner::Page(99)
        .missing_connect_endpoint(&ed.doc, &Connect::new(1, "BeginX", 9, 2, "PinX", 0))
        .is_none());

    // A member at ANY depth is a resolvable endpoint: grouping the
    // page's shapes nests 1 and 2, and glue to the nested shapes
    // still authors.
    ed.apply(GroupShapes::new(0, vec![1, 2])).unwrap();
    ed.apply(AddConnect {
        owner: ConnectsOwner::Page(0),
        connect: Connect::new(2, "EndX", 12, 1, "PinX", 0),
    })
    .unwrap();
    assert_eq!(
        ConnectsOwner::Page(0)
            .read_connects(&ed.doc)
            .unwrap()
            .list
            .len(),
        2,
        "the nested members resolve as endpoints"
    );
}

// ---------------------------------------------------------------------------
// Layers
// ---------------------------------------------------------------------------

#[test]
fn layers_add_remove_rename() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let rows = layer_rows(&ed.doc, 0).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(layer_name(&rows[0]), Some("Connector"));

    ed.apply(AddLayer::new(0, "Background")).unwrap();
    let rows = layer_rows(&ed.doc, 0).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].ix, 1);
    assert_eq!(layer_name(&rows[1]), Some("Background"));
    ed.undo().unwrap();
    assert_eq!(layer_rows(&ed.doc, 0).unwrap().len(), 1);

    ed.apply(RenameLayer::new(0, 0, "FG")).unwrap();
    let rows = layer_rows(&ed.doc, 0).unwrap();
    assert_eq!(layer_name(&rows[0]), Some("FG"));
    assert_eq!(rows[0].cell("NameUniv").unwrap().v.as_deref(), Some("FG"));
    ed.undo().unwrap();
    let rows = layer_rows(&ed.doc, 0).unwrap();
    assert_eq!(layer_name(&rows[0]), Some("Connector"));

    ed.apply(RemoveLayer::new(0, 0)).unwrap();
    assert!(layer_rows(&ed.doc, 0).unwrap().is_empty());
    // Removing the last row drops the section? (implementation keeps the
    // section; only AddLayer-created sections are removed on undo.)
    ed.undo().unwrap();
    assert_eq!(layer_rows(&ed.doc, 0).unwrap().len(), 1);
}

#[test]
fn add_layer_creates_section_when_absent_and_undo_removes_it() {
    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    ed.apply(AddPage::new("P2")).unwrap();
    let new_page_id = ed.doc.pages[1].id;
    assert!(layer_rows(&ed.doc, new_page_id).unwrap().is_empty());
    ed.apply(AddLayer::new(new_page_id, "First")).unwrap();
    assert_eq!(layer_rows(&ed.doc, new_page_id).unwrap().len(), 1);
    ed.undo().unwrap();
    assert!(layer_rows(&ed.doc, new_page_id).unwrap().is_empty());
    // section fully removed → page sheet has no Layer section child
    let sheet = ed.doc.pages[1].sheet().unwrap();
    assert!(!sheet.has_sections() || sheet.sections_named("Layer").is_empty());
    let _ = tmp;
}

// ---------------------------------------------------------------------------
// Scopes / inspector
// ---------------------------------------------------------------------------

#[test]
fn scopes_parse_and_resolve() {
    let (ed, _tmp) = open_fixture();
    let ed = ed;
    assert!(Scope::parse("doc").unwrap() == Scope::Document);
    assert_eq!(
        Scope::parse("page:0").unwrap(),
        Scope::PageSheet { page: 0 }
    );
    assert_eq!(
        Scope::parse("page:0/shape:1").unwrap(),
        Scope::Shape { page: 0, shape: 1 }
    );
    assert_eq!(
        Scope::parse("master:7/shape:1").unwrap(),
        Scope::Master {
            master: 7,
            shape: Some(1)
        }
    );
    assert!(Scope::parse("bogus").is_err());
    assert!(Scope::parse("page:x").is_err());

    for s in [
        "doc",
        "page:0",
        "page:0/shape:1",
        "page:0/shape:2",
        "style:0",
        "master:7",
        "master:7/shape:1",
    ] {
        let scope = Scope::parse(s).unwrap();
        assert!(scope_sheet(&ed.doc, &scope).is_ok(), "{s} should resolve");
    }
    assert!(scope_sheet(&ed.doc, &Scope::parse("page:9").unwrap()).is_err());
    assert!(scope_sheet(&ed.doc, &Scope::parse("page:0/shape:9").unwrap()).is_err());

    // Inheritance-aware cell resolution: shape 2 (master-backed, no
    // LineWeight of its own) resolves through the master's PageSheet.
    let chain = dc_core::scope::shape_chain(&ed.doc, 0, 2).unwrap();
    let cell = ed
        .doc
        .resolve_cell(chain[chain.len() - 1], &chain, "LineWeight")
        .unwrap();
    assert_eq!(cell.v.as_deref(), Some("0.015625"));
}

#[test]
fn new_blank_roundtrips() {
    let mut ed = Editor::new_blank();
    assert_eq!(ed.doc.pages.len(), 1);
    // Starter masters ship with the blank drawing (Basic Shapes set,
    // plus the 1D Line master — GitHub #59). The exact count is the
    // template's business, not a contract: adding a starter master
    // must not fail this test.
    assert!(ed.doc.masters.len() >= 8);
    assert!(ed
        .doc
        .masters
        .iter()
        .any(|m| m.name_u.as_deref() == Some("Rectangle")));
    assert!(ed
        .doc
        .masters
        .iter()
        .any(|m| m.name_u.as_deref() == Some("Line")));
    let page = &ed.doc.pages[0];
    assert_eq!(page.name, "Page-1");
    let w = page
        .sheet()
        .and_then(|s| s.cell("PageWidth"))
        .and_then(|c| c.numeric());
    let h = page
        .sheet()
        .and_then(|s| s.cell("PageHeight"))
        .and_then(|c| c.numeric());
    assert_eq!((w, h), (Some(8.5), Some(11.0)));
    assert!(page.shapes.is_empty());

    // Save the blank doc and reopen: still one empty Letter page.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blank.vsdx");
    ed.save_as(&path).unwrap();
    let reopened = Editor::open(&path).unwrap();
    assert_eq!(reopened.doc.pages.len(), 1);
    assert!(reopened.doc.pages[0].shapes.is_empty());

    // And an edit on the fresh doc works + undoes.
    let page_id = ed.doc.pages[0].id;
    let label = ed
        .apply(dc_core::commands::SetCell::new(
            dc_core::Scope::PageSheet { page: page_id },
            "PageWidth",
            vsdx::model::Cell::value("6"),
        ))
        .unwrap();
    assert!(label.0.contains("PageWidth"));
    ed.undo().unwrap();
}

#[test]
fn resave_is_idempotent_and_leaves_no_staging_files() {
    // What is observable here: saving over an existing file repeatedly
    // keeps the destination a complete, re-openable package, and no
    // staging leftovers remain beside it. (Crash atomicity itself —
    // stage + rename never truncating in place — is craft-atomic's own
    // contract and cannot be observed without simulating a crash.)
    let mut ed = Editor::new_blank();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("atomic.vsdx");
    let page_id = ed.doc.pages[0].id;
    let _ = ed
        .apply(dc_core::commands::SetCell::new(
            dc_core::Scope::PageSheet { page: page_id },
            "PageWidth",
            vsdx::model::Cell::value("6"),
        ))
        .unwrap();
    for round in 0..2 {
        ed.save_as(&path).unwrap();
        let reopened = Editor::open(&path).unwrap();
        assert_eq!(
            reopened.doc.pages.len(),
            1,
            "round {round}: package complete"
        );
        assert!(
            std::fs::read(&path).unwrap().len() > 1000,
            "round {round}: non-trivial package"
        );
    }
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy() != "atomic.vsdx")
        .collect();
    assert!(leftovers.is_empty(), "staging files left: {leftovers:?}");
}

#[test]
fn duplicate_shape_clones_offsets_and_undoes() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let first = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: {
            let mut s = vsdx::model::Shape {
                id: first,
                ..Default::default()
            };
            s.sheet.set_cell("PinX", vsdx::model::Cell::value("2"));
            s.sheet.set_cell("PinY", vsdx::model::Cell::value("3"));
            s
        },
    })
    .unwrap();

    let new_id = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(dc_core::DuplicateShape::new(page, first, (0.25, -0.25)))
        .unwrap();
    let shapes = &ed.doc.pages.iter().find(|p| p.id == page).unwrap().shapes;
    assert_eq!(shapes.len(), 2);
    let dup = shapes.iter().find(|s| s.id == new_id).unwrap();
    let px = dup.sheet.cell("PinX").and_then(|c| c.numeric()).unwrap();
    let py = dup.sheet.cell("PinY").and_then(|c| c.numeric()).unwrap();
    assert!(
        (px - 2.25).abs() < 1e-9 && (py - 2.75).abs() < 1e-9,
        "nudged pin, got ({px},{py})"
    );

    ed.undo().unwrap();
    let shapes = &ed.doc.pages.iter().find(|p| p.id == page).unwrap().shapes;
    assert_eq!(shapes.len(), 1, "undo removes the duplicate only");
    assert_eq!(shapes[0].id, first);
}

/// #637: duplicating a group renumbers the cloned descendants — the
/// deep clone used to keep the source's IDs, so two live trees
/// collided and every first-match ID lookup resolved the copy's
/// members into the original. In-tree `Sheet.<id>!` formulas follow
/// the fresh IDs (a member's reference to a sibling names the clone's
/// sibling, at any nesting depth), references to shapes OUTSIDE the
/// subtree keep pointing at the originals, and the rewrite is
/// case-insensitive (real files write `sheet.7!` inside quoted
/// arguments) while re-emitting the canonical `Sheet.` form. Undo
/// still removes the whole clone.
#[test]
fn duplicate_group_renumbers_descendants_and_rewires_in_tree_refs() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let base = dc_core::commands::next_shape_id(&ed.doc, page);
    let (outside, gid, a, b, sub, c) = (base, base + 1, base + 2, base + 3, base + 4, base + 5);
    ed.apply(AddShape {
        page,
        parent: None,
        shape: Shape {
            id: outside,
            ..Default::default()
        },
    })
    .unwrap();
    // The group: member a references SIBLING b (in-tree), member b
    // references the OUTSIDE shape, and the nested sub's member c
    // references UNCLE a (in-tree, cross-level, lowercase `sheet.`).
    let cell = |f: String| vsdx::model::Cell {
        f: Some(f),
        ..Default::default()
    };
    let mut c_shape = Shape {
        id: c,
        ..Default::default()
    };
    c_shape
        .sheet
        .set_cell("Width", cell(format!("sheet.{a}!Width+0.5")));
    let mut sub_shape = Shape {
        id: sub,
        type_: Some("Group".into()),
        ..Default::default()
    };
    sub_shape.sub_shapes.push(c_shape);
    let mut a_shape = Shape {
        id: a,
        ..Default::default()
    };
    a_shape
        .sheet
        .set_cell("PinX", cell(format!("Sheet.{b}!PinX*2")));
    let mut b_shape = Shape {
        id: b,
        ..Default::default()
    };
    b_shape
        .sheet
        .set_cell("PinX", cell(format!("Sheet.{outside}!PinX")));
    let mut group = Shape {
        id: gid,
        type_: Some("Group".into()),
        ..Default::default()
    };
    group.sub_shapes = vec![a_shape, b_shape, sub_shape];
    ed.apply(AddShape {
        page,
        parent: None,
        shape: group,
    })
    .unwrap();

    // Duplicate the whole group: the copy lands top-level at the
    // page's next ID, members renumbered in document order beneath it.
    let new_root = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(dc_core::DuplicateShape::new(page, gid, (0.25, -0.25)))
        .unwrap();

    // No ID collisions anywhere on the page — the whole point.
    fn collect(shapes: &[Shape], ids: &mut Vec<i64>) {
        for s in shapes {
            ids.push(s.id);
            collect(&s.sub_shapes, ids);
        }
    }
    fn formula(shapes: &[Shape], id: i64, name: &str) -> String {
        vsdx::model::find_shape_by_id(shapes, id)
            .unwrap_or_else(|| panic!("shape {id} missing"))
            .sheet
            .cell(name)
            .and_then(|cel| cel.f.clone())
            .unwrap_or_else(|| panic!("shape {id} has no {name} formula"))
    }
    let page_shapes = ed
        .doc
        .pages
        .iter()
        .find(|p| p.id == page)
        .unwrap()
        .shapes
        .clone();
    let mut ids = Vec::new();
    collect(&page_shapes, &mut ids);
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(ids.len(), unique.len(), "no colliding IDs: {ids:?}");

    let clone = vsdx::model::find_shape_by_id(&page_shapes, new_root).unwrap();
    // The clone's members are fresh document-order IDs (a', b', sub',
    // then c' one level deeper); the originals keep theirs.
    assert_eq!(
        clone.sub_shapes.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![new_root + 1, new_root + 2, new_root + 3],
        "the clone's members are fresh, document-order IDs"
    );
    assert_eq!(
        clone.sub_shapes[2]
            .sub_shapes
            .iter()
            .map(|s| s.id)
            .collect::<Vec<_>>(),
        vec![new_root + 4],
        "the nested sub renumbered one level deeper"
    );
    // In-tree references follow the clone's fresh IDs at any depth;
    // the rewrite emits the canonical `Sheet.` form whatever case it
    // matched. The reference to the OUTSIDE shape stays original.
    assert_eq!(
        formula(&page_shapes, new_root + 1, "PinX"),
        format!("Sheet.{}!PinX*2", new_root + 2),
        "a's reference to sibling b follows the clone"
    );
    assert_eq!(
        formula(&page_shapes, new_root + 4, "Width"),
        format!("Sheet.{}!Width+0.5", new_root + 1),
        "c's lowercase cross-level reference to uncle a follows the clone"
    );
    assert_eq!(
        formula(&page_shapes, new_root + 2, "PinX"),
        format!("Sheet.{outside}!PinX"),
        "b's reference to the outside shape keeps pointing at the original"
    );
    // The originals are untouched, original case included.
    assert_eq!(
        formula(&page_shapes, a, "PinX"),
        format!("Sheet.{b}!PinX*2")
    );
    assert_eq!(
        formula(&page_shapes, c, "Width"),
        format!("sheet.{a}!Width+0.5")
    );
    assert_eq!(
        formula(&page_shapes, b, "PinX"),
        format!("Sheet.{outside}!PinX")
    );

    // Undo removes the whole clone and disturbs nothing else.
    ed.undo().unwrap();
    let page_shapes = ed
        .doc
        .pages
        .iter()
        .find(|p| p.id == page)
        .unwrap()
        .shapes
        .clone();
    assert!(
        page_shapes.iter().all(|s| s.id != new_root),
        "undo removes the clone"
    );
    assert_eq!(
        formula(&page_shapes, a, "PinX"),
        format!("Sheet.{b}!PinX*2")
    );
}

/// #637 against the real glue corpus: connectors1.vsdx carries two
/// 3-member groups (IDs 5 and 9) and 20 top-level connectors glued to
/// them with `Sheet.5!` / `Sheet.9!` formulas. Duplicating group 5
/// must leave the page free of ID collisions, keep the original
/// members under their IDs, and leave every connector formula
/// pointing at the ORIGINAL groups — references from OUTSIDE the
/// cloned subtree stay put, and with the renumbering in place they
/// still resolve uniquely.
#[test]
fn duplicate_corpus_group_leaves_no_id_collisions_and_keeps_outside_glue() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/imported/connectors1.vsdx");
    let mut ed = Editor::open(&path).unwrap();
    let page = ed.doc.pages[0].id;
    // The glued connectors (IDs 13..=32) sit OUTSIDE the group that is
    // about to be duplicated; keep their formulas to compare after.
    let glue_formulas = |shapes: &[Shape]| -> Vec<(i64, String, Option<String>)> {
        let mut out = Vec::new();
        for s in shapes {
            if (13..=32).contains(&s.id) {
                for child in &s.sheet.children {
                    if let vsdx::model::SheetChild::Cell(name, cel) = child {
                        if cel.f.is_some() {
                            out.push((s.id, name.clone(), cel.f.clone()));
                        }
                    }
                }
            }
        }
        out
    };
    let new_root = dc_core::commands::next_shape_id(&ed.doc, page);
    let page_shapes = ed
        .doc
        .pages
        .iter()
        .find(|p| p.id == page)
        .unwrap()
        .shapes
        .clone();
    let before = glue_formulas(&page_shapes);
    assert!(
        before.len() >= 20,
        "the corpus drawing carries glued connectors"
    );

    ed.apply(dc_core::DuplicateShape::new(page, 5, (0.25, -0.25)))
        .unwrap();

    fn collect(shapes: &[Shape], ids: &mut Vec<i64>) {
        for s in shapes {
            ids.push(s.id);
            collect(&s.sub_shapes, ids);
        }
    }
    let page_shapes = ed
        .doc
        .pages
        .iter()
        .find(|p| p.id == page)
        .unwrap()
        .shapes
        .clone();
    let mut ids = Vec::new();
    collect(&page_shapes, &mut ids);
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        ids.len(),
        unique.len(),
        "no colliding IDs after the duplicate"
    );

    // The original group 5 keeps its members; the clone carries the
    // fresh document-order block above every existing ID.
    let original = vsdx::model::find_shape_by_id(&page_shapes, 5).unwrap();
    assert_eq!(
        original.sub_shapes.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![6, 7, 8],
        "the original keeps its members"
    );
    let clone = vsdx::model::find_shape_by_id(&page_shapes, new_root).unwrap();
    assert_eq!(
        clone.sub_shapes.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![new_root + 1, new_root + 2, new_root + 3],
        "the clone's members are fresh IDs"
    );
    // Every outside connector keeps its glue formulas verbatim — they
    // still resolve to the surviving originals.
    assert_eq!(
        glue_formulas(&page_shapes),
        before,
        "outside glue formulas are untouched"
    );
}

/// #637 scope edges, corpus-verified: a cross-page-QUALIFIED
/// reference (`Pages[Other]!Sheet.N!Width`) resolves its ID on the
/// NAMED page's namespace and is NOT remapped (zero occurrences in
/// the 685-package corpus, but the documented syntax allows them),
/// while a quoted string argument that carries a live reference —
/// `SETF("Sheet.N!User.flag", 1)`; the corpus's 122 quoted
/// occurrences are all `SETF`/`GETREF` targets — MUST follow the
/// clone, or the duplicate's wiring would retarget the original.
#[test]
fn duplicate_rewrites_quoted_setf_refs_but_not_cross_page_qualified_ones() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let base = dc_core::commands::next_shape_id(&ed.doc, page);
    let (gid, m1, m2) = (base, base + 1, base + 2);
    let cell = |f: String| vsdx::model::Cell {
        f: Some(f),
        ..Default::default()
    };
    let mut m1_shape = Shape {
        id: m1,
        ..Default::default()
    };
    // The qualifier's bracket names a page that does not exist here —
    // the reference is not this page's namespace either way. The
    // NameU reference below carries `Sheet.{m2}!` only as a SUFFIX of
    // the longer name `MySheet.{m2}` — matching inside the name would
    // corrupt a by-name reference to an outside shape.
    m1_shape
        .sheet
        .set_cell("PinX", cell(format!("Pages[Other]!Sheet.{m2}!Width")));
    m1_shape
        .sheet
        .set_cell("Height", cell(format!("MySheet.{m2}!Height")));
    // A single-quoted shape NAME can carry `Sheet.N!` as part of the
    // name itself — the quoted span is a name, not a reference token.
    m1_shape
        .sheet
        .set_cell("LineWeight", cell(format!("'A Sheet.{m2}!B'!Width")));
    m1_shape
        .sheet
        .set_cell("Width", cell(format!("SETF(\"Sheet.{m2}!User.flag\",1)")));
    // Display text under a non-reference function, and a SETF whose
    // formula-to-install argument carries the reference (the corpus's
    // SETF wiring shape).
    m1_shape
        .sheet
        .set_cell("TxtWidth", cell(format!("IF(\"Sheet.{m2}!Width\",1,0)")));
    m1_shape.sheet.set_cell(
        "FillForegnd",
        cell(format!("SETF(GetRef(User.x),\"Sheet.{m2}!Width\")")),
    );
    // An installed formula with its OWN string literals: the escaped
    // `""yes""`/`""no""` are display values of the installed formula —
    // the reference OUTSIDE them is live and follows the clone.
    m1_shape.sheet.set_cell(
        "TxtPinX",
        cell(format!(
            "SETF(GetRef(User.x),\"IF(Sheet.{m2}!Width>0,\"\"yes\"\",\"\"no\"\")\")"
        )),
    );
    // …while a reference INSIDE the installed string literals is a
    // display value and stays.
    m1_shape.sheet.set_cell(
        "ShdwForegnd",
        cell(format!("SETF(GetRef(User.y),\"\"\"Sheet.{m2}!Width\"\"\")")),
    );
    // A NESTED live target one quoting level down: the installed
    // formula is itself a SETF whose target carries the reference.
    m1_shape.sheet.set_cell(
        "FillBkgnd",
        cell(format!(
            "SETF(GetRef(User.z),\"SETF(\"\"Sheet.{m2}!Width\"\",1)\")"
        )),
    );
    // A single-quoted shape NAME inside a live quoted target stays a
    // name.
    m1_shape.sheet.set_cell(
        "LinePattern",
        cell(format!("SETF(GetRef(User.w),\"'A Sheet.{m2}!B'!Width\")")),
    );
    // The formula lexer accepts whitespace before the call's `(` —
    // the function context must survive it.
    m1_shape
        .sheet
        .set_cell("Angle", cell(format!("SETF (\"Sheet.{m2}!User.flag\",1)")));
    let m2_shape = Shape {
        id: m2,
        ..Default::default()
    };
    let mut group = Shape {
        id: gid,
        type_: Some("Group".into()),
        ..Default::default()
    };
    group.sub_shapes = vec![m1_shape, m2_shape];
    ed.apply(AddShape {
        page,
        parent: None,
        shape: group,
    })
    .unwrap();

    let new_root = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(dc_core::DuplicateShape::new(page, gid, (0.25, -0.25)))
        .unwrap();
    let page_shapes = ed
        .doc
        .pages
        .iter()
        .find(|p| p.id == page)
        .unwrap()
        .shapes
        .clone();
    let formula = |shapes: &[Shape], id: i64, name: &str| -> String {
        vsdx::model::find_shape_by_id(shapes, id)
            .unwrap_or_else(|| panic!("shape {id} missing"))
            .sheet
            .cell(name)
            .and_then(|cel| cel.f.clone())
            .unwrap_or_else(|| panic!("shape {id} has no {name} formula"))
    };
    // The qualified reference keeps pointing across pages (m2's id was
    // in the map — a blind rewrite would have corrupted it), and so
    // does the by-NameU reference whose `Sheet.{m2}!` is only a name
    // suffix.
    assert_eq!(
        formula(&page_shapes, new_root + 1, "PinX"),
        format!("Pages[Other]!Sheet.{m2}!Width"),
        "the cross-page-qualified reference is not remapped"
    );
    assert_eq!(
        formula(&page_shapes, new_root + 1, "Height"),
        format!("MySheet.{m2}!Height"),
        "the `Sheet.` suffix inside a longer name is not remapped"
    );
    assert_eq!(
        formula(&page_shapes, new_root + 1, "LineWeight"),
        format!("'A Sheet.{m2}!B'!Width"),
        "the `Sheet.N!` inside a single-quoted shape name is not remapped"
    );
    // The quoted SETF target follows the clone's fresh ID — the
    // duplicate's wiring stays internal.
    assert_eq!(
        formula(&page_shapes, new_root + 1, "Width"),
        format!("SETF(\"Sheet.{}!User.flag\",1)", new_root + 2),
        "the quoted SETF target follows the clone"
    );
    // The originals keep their exact formulas.
    assert_eq!(
        formula(&page_shapes, m1, "PinX"),
        format!("Pages[Other]!Sheet.{m2}!Width")
    );
    assert_eq!(
        formula(&page_shapes, m1, "Height"),
        format!("MySheet.{m2}!Height")
    );
    assert_eq!(
        formula(&page_shapes, m1, "LineWeight"),
        format!("'A Sheet.{m2}!B'!Width")
    );
    assert_eq!(
        formula(&page_shapes, m1, "Width"),
        format!("SETF(\"Sheet.{m2}!User.flag\",1)")
    );
    // Quoted strings OUTSIDE a live-target context are display text
    // (the Fields dialog's custom-formula literal) and must not move:
    // an IF argument is not a SETF/GETREF reference.
    assert_eq!(
        formula(&page_shapes, new_root + 1, "TxtWidth"),
        format!("IF(\"Sheet.{m2}!Width\",1,0)"),
        "the quoted string under IF is display text and stays"
    );
    // …but a SETF's formula-to-install argument IS a live context —
    // the corpus's SETF wiring lives exactly there.
    assert_eq!(
        formula(&page_shapes, new_root + 1, "FillForegnd"),
        format!("SETF(GetRef(User.x),\"Sheet.{}!Width\")", new_root + 2),
        "the SETF formula argument follows the clone"
    );
    assert_eq!(
        formula(&page_shapes, m1, "TxtWidth"),
        format!("IF(\"Sheet.{m2}!Width\",1,0)")
    );
    assert_eq!(
        formula(&page_shapes, m1, "FillForegnd"),
        format!("SETF(GetRef(User.x),\"Sheet.{m2}!Width\")")
    );
    // The installed formula's reference (outside its literals) follows
    // the clone; the literals and their escaping stay verbatim.
    assert_eq!(
        formula(&page_shapes, new_root + 1, "TxtPinX"),
        format!(
            "SETF(GetRef(User.x),\"IF(Sheet.{}!Width>0,\"\"yes\"\",\"\"no\"\")\")",
            new_root + 2
        ),
        "the installed formula's live reference follows the clone"
    );
    assert_eq!(
        formula(&page_shapes, new_root + 1, "ShdwForegnd"),
        format!("SETF(GetRef(User.y),\"\"\"Sheet.{m2}!Width\"\"\")"),
        "the reference inside the installed string literal stays"
    );
    // And the originals keep both verbatim.
    assert_eq!(
        formula(&page_shapes, m1, "TxtPinX"),
        format!("SETF(GetRef(User.x),\"IF(Sheet.{m2}!Width>0,\"\"yes\"\",\"\"no\"\")\")")
    );
    assert_eq!(
        formula(&page_shapes, m1, "ShdwForegnd"),
        format!("SETF(GetRef(User.y),\"\"\"Sheet.{m2}!Width\"\"\")")
    );
    // The nested SETF target one quoting level down is live and
    // follows the clone; the single-quoted NAME inside the quoted
    // target does not; the whitespace-separated SETF is recognized.
    assert_eq!(
        formula(&page_shapes, new_root + 1, "FillBkgnd"),
        format!(
            "SETF(GetRef(User.z),\"SETF(\"\"Sheet.{}!Width\"\",1)\")",
            new_root + 2
        ),
        "the nested installed SETF target follows the clone"
    );
    assert_eq!(
        formula(&page_shapes, new_root + 1, "LinePattern"),
        format!("SETF(GetRef(User.w),\"'A Sheet.{m2}!B'!Width\")"),
        "the single-quoted name inside the quoted target stays"
    );
    assert_eq!(
        formula(&page_shapes, new_root + 1, "Angle"),
        format!("SETF (\"Sheet.{}!User.flag\",1)", new_root + 2),
        "whitespace before the call parenthesis keeps the context"
    );
    // And the originals keep all three verbatim.
    assert_eq!(
        formula(&page_shapes, m1, "FillBkgnd"),
        format!("SETF(GetRef(User.z),\"SETF(\"\"Sheet.{m2}!Width\"\",1)\")")
    );
    assert_eq!(
        formula(&page_shapes, m1, "LinePattern"),
        format!("SETF(GetRef(User.w),\"'A Sheet.{m2}!B'!Width\")")
    );
    assert_eq!(
        formula(&page_shapes, m1, "Angle"),
        format!("SETF (\"Sheet.{m2}!User.flag\",1)")
    );
}

/// #637 review: the renumber must reach the SERIALIZED attribute list.
/// Parsed shapes carry `ID` in `attrs`, and the writer emits a
/// non-empty attribute list verbatim — a clone whose attrs kept the
/// old IDs would save them and collide with the original on reopen.
/// This test duplicates a parsed group, saves the package, reopens it,
/// and asserts the fresh IDs and the remapped formulas (row cells and
/// section-level cells alike) in the REOPENED document.
#[test]
fn duplicate_serializes_fresh_ids_and_remapped_formulas() {
    let tmp = tempfile::tempdir().unwrap();
    let path = fixture_with(tmp.path(), &[("visio/pages/page1.xml", PAGE1_GROUPED)]);
    let mut ed = Editor::open(&path).unwrap();
    let page = ed.doc.pages[0].id;
    // Sanity: the fixture parsed real attribute lists — member 3
    // carries its ID in attrs (the premise of the finding).
    let page_shapes = ed.doc.pages[0].shapes.clone();
    let member3 = vsdx::model::find_shape_by_id(&page_shapes, 3).unwrap();
    assert!(
        member3.attrs.iter().any(|(k, v)| k == "ID" && v == "3"),
        "parsed shapes carry ID in attrs: {:?}",
        member3.attrs
    );
    let formula_of = |shapes: &[Shape], id: i64, name: &str| -> String {
        vsdx::model::find_shape_by_id(shapes, id)
            .unwrap_or_else(|| panic!("shape {id} missing"))
            .sheet
            .cell(name)
            .and_then(|cel| cel.f.clone())
            .unwrap_or_else(|| panic!("shape {id} has no {name} formula"))
    };

    // Duplicate the group: clone root 5, members 6 and 7.
    ed.apply(dc_core::DuplicateShape::new(page, 2, (0.25, 0.0)))
        .unwrap();
    let out = tmp.path().join("duplicated.vsdx");
    ed.save_as(&out).unwrap();

    let ed2 = Editor::open(&out).unwrap();
    assert_eq!(ed2.doc.pages[0].id, page, "the page keeps its id");
    fn collect(shapes: &[Shape], ids: &mut Vec<i64>) {
        for s in shapes {
            ids.push(s.id);
            collect(&s.sub_shapes, ids);
        }
    }
    let mut ids = Vec::new();
    collect(&ed2.doc.pages[0].shapes, &mut ids);
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        ids.len(),
        unique.len(),
        "no ID collisions in the REOPENED package: {ids:?}"
    );
    let reopened = ed2.doc.pages[0].shapes.clone();
    // The clone's members must NOT carry the old IDs in their
    // serialized attribute lists — the old 3/4 stay only on the
    // originals.
    for (id, old) in [(6i64, "3"), (7, "4")] {
        let s = vsdx::model::find_shape_by_id(&reopened, id).unwrap();
        assert!(
            !s.attrs.iter().any(|(k, v)| k == "ID" && v == old),
            "shape {id} must not carry the old ID {old} in attrs: {:?}",
            s.attrs
        );
    }
    assert!(
        vsdx::model::find_shape_by_id(&reopened, 6)
            .unwrap()
            .attrs
            .iter()
            .any(|(k, v)| k == "ID" && v == "6"),
        "the fresh ID is serialized"
    );
    // The formulas rewired in the saved package: in-tree follows the
    // fresh sibling, outside stays, and the section-LEVEL cell moved
    // with the renumber.
    assert_eq!(formula_of(&reopened, 6, "PinX"), "Sheet.7!PinX*2");
    assert_eq!(formula_of(&reopened, 7, "PinX"), "Sheet.1!PinX");
    let clone7 = vsdx::model::find_shape_by_id(&reopened, 7).unwrap();
    let noshow = clone7
        .sheet
        .children
        .iter()
        .find_map(|c| match c {
            vsdx::model::SheetChild::Section(sec) if sec.name == "Geometry" => sec.cell("NoShow"),
            _ => None,
        })
        .expect("member 4's Geometry section carries NoShow");
    assert_eq!(
        noshow.f.as_deref(),
        Some("Sheet.6!User.Hide"),
        "the section-level cell formula follows the clone"
    );
    // The originals keep their exact formulas.
    assert_eq!(formula_of(&reopened, 3, "PinX"), "Sheet.4!PinX*2");
    assert_eq!(formula_of(&reopened, 4, "PinX"), "Sheet.1!PinX");
}

/// #637 review: duplicating a MASTER-BACKED group pins each bare
/// member's resolved master child before renumbering. A bare sub-shape
/// (no `MasterShape`) resolves its master source by its own ID —
/// fresh IDs would lose the inherited cells, or silently inherit an
/// unrelated master child on a collision. The pin keeps the resolution
/// identical; members whose lookup resolved to nothing stay unpinned.
#[test]
fn duplicate_pins_bare_members_master_sources_before_renumbering() {
    // Master 7's children: ID 1 (Width 3 — the resolved member's
    // source) and ID 6 (Width 5 — an UNRELATED source whose ID is
    // exactly what the second member's fresh ID lands on). The page
    // group instantiates the master and holds a BARE child whose own
    // ID (1) matches the first source, and one whose lookup resolves
    // to nothing (no matching ID, no NameU base).
    let mut doc = vsdx::Document::default();
    let mut mchild = vsdx::model::Shape {
        id: 1,
        ..Default::default()
    };
    mchild
        .sheet
        .set_cell("Width", vsdx::model::Cell::value("3"));
    let mut msource6 = vsdx::model::Shape {
        id: 6,
        ..Default::default()
    };
    msource6
        .sheet
        .set_cell("Width", vsdx::model::Cell::value("5"));
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![mchild, msource6],
        ..Default::default()
    });
    let mut bare = vsdx::model::Shape {
        id: 1,
        // Parsed-style attrs: non-empty, and NO `MasterShape` entry —
        // the pin must still serialize (the sync appends to a
        // non-empty list; it never flips an empty one non-empty).
        attrs: vec![
            ("ID".to_string(), "1".to_string()),
            ("Type".to_string(), "Shape".to_string()),
        ],
        ..Default::default()
    };
    bare.sheet.set_cell("PinX", vsdx::model::Cell::value("0"));
    let mut unresolved = vsdx::model::Shape {
        id: 2,
        attrs: vec![
            ("ID".to_string(), "2".to_string()),
            ("Type".to_string(), "Shape".to_string()),
        ],
        ..Default::default()
    };
    unresolved
        .sheet
        .set_cell("PinX", vsdx::model::Cell::value("1"));
    let group = vsdx::model::Shape {
        id: 3,
        type_: Some("Group".into()),
        master: Some(7),
        sub_shapes: vec![bare, unresolved],
        ..Default::default()
    };
    let page_id = 1;
    doc.pages.push(vsdx::model::Page {
        id: page_id,
        name: "Page-1".into(),
        shapes: vec![group],
        ..Default::default()
    });
    let mut ed = Editor::new(doc);

    // Pre: the bare child resolves its Width from the master child;
    // the second member resolves to nothing (NOT master source 6).
    fn width(ed: &Editor, shapes: &[Shape], page_id: i64, sid: i64) -> Option<f64> {
        let sh = vsdx::model::find_shape_by_id(shapes, sid)?;
        let chain = dc_core::scope::shape_chain(&ed.doc, page_id, sid).ok()?;
        ed.doc
            .resolve_cell(sh, &chain, "Width")
            .and_then(|c| c.numeric())
    }
    assert_eq!(
        width(&ed, &ed.doc.pages[0].shapes, page_id, 1),
        Some(3.0),
        "the bare child inherits the master child's Width"
    );
    let pre_unresolved = width(&ed, &ed.doc.pages[0].shapes, page_id, 2);
    assert_ne!(
        pre_unresolved,
        Some(5.0),
        "member 2 has no master source before the duplicate"
    );

    // Duplicate the group: clone root 4, bare children 5 and 6 —
    // member 2's fresh ID 6 collides with the unrelated master source.
    ed.apply(dc_core::DuplicateShape::new(page_id, 3, (0.25, 0.0)))
        .unwrap();

    let page_shapes = ed.doc.pages[0].shapes.clone();
    let clone_bare = vsdx::model::find_shape_by_id(&page_shapes, 5).unwrap();
    assert_eq!(
        clone_bare.master_shape,
        Some(1),
        "the resolved master child is pinned before the renumber"
    );
    assert_eq!(
        width(&ed, &page_shapes, page_id, 5),
        Some(3.0),
        "the renumbered child keeps its inherited Width"
    );
    let clone_unresolved = vsdx::model::find_shape_by_id(&page_shapes, 6).unwrap();
    assert_eq!(
        clone_unresolved.master_shape,
        Some(4_294_967_295),
        "a lookup that resolved to nothing pins the no-source sentinel"
    );
    assert_eq!(
        width(&ed, &page_shapes, page_id, 6),
        pre_unresolved,
        "the fresh ID does NOT bind the unrelated master source 6"
    );
    // The original is untouched: no pin, original IDs.
    let orig_bare = vsdx::model::find_shape_by_id(&page_shapes, 1).unwrap();
    assert_eq!(orig_bare.master_shape, None);
    assert_eq!(width(&ed, &page_shapes, page_id, 1), Some(3.0));

    // Saving must not lose anything: the CODE-BUILT clone root (empty
    // attrs) serializes `Type`/`Master` from the parsed fields; the
    // pinned PARSED members (non-empty attrs, no MasterShape entry)
    // get the pin APPENDED to their attribute lists.
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("master-backed-dup.vsdx");
    ed.save_as(&out).unwrap();
    let ed2 = Editor::open(&out).unwrap();
    let clone_root = vsdx::model::find_shape_by_id(&ed2.doc.pages[0].shapes, 4).unwrap();
    assert_eq!(
        clone_root.type_.as_deref(),
        Some("Group"),
        "Type survives the save"
    );
    assert_eq!(clone_root.master, Some(7), "Master survives the save");
    let clone_bare2 = vsdx::model::find_shape_by_id(&ed2.doc.pages[0].shapes, 5).unwrap();
    assert_eq!(
        clone_bare2.master_shape,
        Some(1),
        "the resolved pin survives the save"
    );
    assert!(
        clone_bare2
            .attrs
            .iter()
            .any(|(k, v)| k == "MasterShape" && v == "1"),
        "the pin is in the serialized attribute list: {:?}",
        clone_bare2.attrs
    );
    let clone_unres2 = vsdx::model::find_shape_by_id(&ed2.doc.pages[0].shapes, 6).unwrap();
    assert_eq!(
        clone_unres2.master_shape,
        Some(4_294_967_295),
        "the sentinel survives the save"
    );
}

/// #637 review: the no-source sentinel's "never resolves" claim is
/// ENFORCED, not assumed — a master that really carries a child with
/// the sentinel ID (absurd for real files, representable per schema)
/// refuses the duplicate BEFORE any mutation, leaving the document
/// untouched.
#[test]
fn duplicate_refuses_when_the_no_source_pin_could_resolve() {
    let mut doc = vsdx::Document::default();
    let sentinel_child = vsdx::model::Shape {
        id: 4_294_967_295,
        ..Default::default()
    };
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![sentinel_child],
        ..Default::default()
    });
    let bare = vsdx::model::Shape {
        id: 1,
        ..Default::default()
    };
    let group = vsdx::model::Shape {
        id: 3,
        type_: Some("Group".into()),
        master: Some(7),
        sub_shapes: vec![bare],
        ..Default::default()
    };
    let page_id = 1;
    doc.pages.push(vsdx::model::Page {
        id: page_id,
        name: "Page-1".into(),
        shapes: vec![group],
        ..Default::default()
    });
    let mut ed = Editor::new(doc);

    // The duplicate is refused: the bare member's master lookup
    // resolves to nothing, so pinning it would need the sentinel —
    // and the consulted master carries a child with exactly that ID.
    assert!(
        ed.apply(dc_core::DuplicateShape::new(page_id, 3, (0.25, 0.0)))
            .is_err(),
        "the sentinel collision refuses the duplicate"
    );
    // Nothing changed: the source is intact with its original IDs.
    let page_shapes = ed.doc.pages[0].shapes.clone();
    assert_eq!(page_shapes.len(), 1);
    assert_eq!(page_shapes[0].id, 3);
    assert_eq!(
        page_shapes[0].sub_shapes[0].id, 1,
        "the source stayed put with original IDs"
    );
}

/// #637 review: a truncated formula (`Sheet.` or a bare `Sheet.5`)
/// must not panic the scan — parsed files carry formula text verbatim,
/// so any string reaches the remap. The token attempt advances past
/// the word; the scan then re-checks the bound and stops.
#[test]
fn duplicate_survives_truncated_sheet_formulas() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let base = dc_core::commands::next_shape_id(&ed.doc, page);
    let (gid, a, b) = (base, base + 1, base + 2);
    let cell = |f: &str| vsdx::model::Cell {
        f: Some(f.to_string()),
        ..Default::default()
    };
    let mut a_shape = Shape {
        id: a,
        ..Default::default()
    };
    a_shape.sheet.set_cell("PinX", cell("Sheet."));
    a_shape.sheet.set_cell("Width", cell(&format!("Sheet.{b}")));
    let b_shape = Shape {
        id: b,
        ..Default::default()
    };
    let mut group = Shape {
        id: gid,
        type_: Some("Group".into()),
        ..Default::default()
    };
    group.sub_shapes = vec![a_shape, b_shape];
    ed.apply(AddShape {
        page,
        parent: None,
        shape: group,
    })
    .unwrap();
    ed.apply(dc_core::DuplicateShape::new(page, gid, (0.25, 0.0)))
        .unwrap();
    // No panic above; the truncated formulas are untouched (nothing
    // matched), and the unmapped bare `Sheet.<b>` stays verbatim.
    let page_shapes = ed.doc.pages[0].shapes.clone();
    let formula = |id: i64, name: &str| -> String {
        vsdx::model::find_shape_by_id(&page_shapes, id)
            .unwrap()
            .sheet
            .cell(name)
            .and_then(|cel| cel.f.clone())
            .unwrap()
    };
    let new_root = base + 3;
    assert_eq!(formula(new_root + 1, "PinX"), "Sheet.");
    assert_eq!(formula(new_root + 1, "Width"), format!("Sheet.{b}"));
}

/// #642: duplicating a bare group nested under a master-backed
/// ANCESTOR keeps the inherited cells. The #236 top-level push takes
/// the lookup context away — `instance_source` needs a master-bearing
/// ancestor to consult the #637 pins, and the clone has none — so the
/// resolved inheritance is materialized as local content before the
/// renumbering: cells per the `resolve_cell` ownership rules (own
/// cells and cached xform snapshots stay, inherited `F='Inh'` caches
/// take the master's value), the style-id fields, and named User rows.
#[test]
fn duplicate_materializes_inheritance_lost_with_master_backed_ancestors() {
    // Master 7: child 1 is bare member 1's source (Width, formatting,
    // a style id, a User row); child 3 is the bare GROUP's own source.
    // Member 4 has no source at all.
    let mut doc = vsdx::Document::default();
    let mut mchild1 = Shape {
        id: 1,
        line_style: Some(3),
        ..Default::default()
    };
    mchild1.sheet.set_cell("Width", Cell::value("3"));
    mchild1.sheet.set_cell("FillForegnd", Cell::value("4"));
    mchild1.sheet.set_cell("LineColor", Cell::value("2"));
    mchild1
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "User".into(),
            rows: vec![vsdx::model::Row {
                n: Some("Meta".into()),
                cells: vec![
                    ("Value".to_string(), Cell::value("7")),
                    // A themed cell keeps its formula (the theme value
                    // carrier) — with a SERIALIZED attribute list, so
                    // the copy must keep the F entry too or the save
                    // loses the formula (#642 review round 6).
                    (
                        "Prompt".to_string(),
                        Cell {
                            v: Some("Themed".into()),
                            f: Some("THEMEVAL()".into()),
                            attrs: vec![
                                ("N".into(), "Prompt".into()),
                                ("V".into(), "Themed".into()),
                                ("F".into(), "THEMEVAL()".into()),
                            ],
                            ..Default::default()
                        },
                    ),
                ],
                ..Default::default()
            }],
            ..Default::default()
        }));
    // A master-namespace formula: `Sheet.9!` names MASTER-tree shape
    // 9 in the master's own context — and the cloned subtree carries
    // a page member whose ORIGINAL id is also 9, so a verbatim copy
    // would be REWRITTEN by the renumbering remap onto that unrelated
    // clone (#642 review round 4: materialize values, not formulas).
    mchild1.sheet.set_cell(
        "Height",
        Cell {
            v: Some("2".into()),
            f: Some("Sheet.9!Width".into()),
            ..Default::default()
        },
    );
    let mut mchild3 = Shape {
        id: 3,
        ..Default::default()
    };
    mchild3.sheet.set_cell("Width", Cell::value("5"));
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![mchild1, mchild3],
        ..Default::default()
    });

    // Page: master instance 2 → bare group 3 → bare members 1, 4 and
    // 9 (9 = the formula's master-tree ID above).
    let parsed = |id: i64| Shape {
        id,
        attrs: vec![
            ("ID".to_string(), id.to_string()),
            ("Type".to_string(), "Shape".to_string()),
        ],
        ..Default::default()
    };
    let mut m1 = parsed(1);
    // A cached xform snapshot (V stays instance-local under F='Inh'),
    // an OWN LineWeight (first-step winner, never overwritten), a
    // themed FillForegnd cache on a THEME-LESS page (the resolver
    // does not return it — the master step won pre-move, so the
    // master's value must land), and a local THEMEVAL cell that
    // selects the No Style fallback outright (the resolver diverts
    // it before the master step — the master's LineColor must NOT
    // displace it, #642 review round 5).
    m1.sheet.set_cell(
        "PinX",
        Cell {
            v: Some("0.5".into()),
            f: Some("Inh".into()),
            ..Default::default()
        },
    );
    m1.sheet.set_cell("LineWeight", Cell::value("0.01"));
    m1.sheet.set_cell(
        "FillForegnd",
        Cell {
            v: Some("Themed".into()),
            f: Some("Inh".into()),
            ..Default::default()
        },
    );
    m1.sheet.set_cell(
        "LineColor",
        Cell {
            v: Some("Themed".into()),
            f: Some("THEMEVAL()".into()),
            ..Default::default()
        },
    );
    let m4 = parsed(4);
    let m9 = parsed(9);
    let mut group = parsed(3);
    group.type_ = Some("Group".into());
    group.sub_shapes = vec![m1, m4, m9];
    let instance = Shape {
        id: 2,
        type_: Some("Group".into()),
        master: Some(7),
        sub_shapes: vec![group],
        ..Default::default()
    };
    let page_id = 1;
    doc.pages.push(vsdx::model::Page {
        id: page_id,
        name: "Page-1".into(),
        shapes: vec![instance],
        ..Default::default()
    });
    let mut ed = Editor::new(doc);

    fn resolved(ed: &Editor, shapes: &[Shape], page_id: i64, sid: i64, name: &str) -> Option<f64> {
        let sh = vsdx::model::find_shape_by_id(shapes, sid)?;
        let chain = dc_core::scope::shape_chain(&ed.doc, page_id, sid).ok()?;
        ed.doc
            .resolve_cell(sh, &chain, name)
            .and_then(|c| c.numeric())
    }

    // Pre: both bare shapes inherit THROUGH the master-backed
    // ancestor — the member from master child 1, the group from
    // child 3 — and the ownership rules already hold: the
    // master-namespace formula resolves through the master (Height's
    // answer is 2), and the themed cache defers to the master's 4 on
    // this theme-less page.
    let shapes = ed.doc.pages[0].shapes.clone();
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "Width"), Some(3.0));
    assert_eq!(resolved(&ed, &shapes, page_id, 3, "Width"), Some(5.0));
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "PinX"), Some(0.5));
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "LineWeight"), Some(0.01));
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "FillForegnd"), Some(4.0));
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "Height"), Some(2.0));
    // The THEMEVAL cell diverts to No Style (no style sheets in this
    // fixture → the terminal default); the master's LineColor=2 never
    // answers.
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "LineColor"), Some(0.0));

    // Duplicate the bare group: the clone lands TOP-LEVEL with fresh
    // IDs — root 10, members 11..=13 (the renumber map contains 9→13,
    // the formula's master-tree ID).
    ed.apply(dc_core::DuplicateShape::new(page_id, 3, (0.25, 0.0)))
        .unwrap();

    let shapes = ed.doc.pages[0].shapes.clone();
    let clone_m1 = vsdx::model::find_shape_by_id(&shapes, 11).unwrap();
    let clone_m4 = vsdx::model::find_shape_by_id(&shapes, 12).unwrap();

    // The inheritance SURVIVES the push — resolved from local cells
    // now (the clone root carries none to consult).
    assert_eq!(
        resolved(&ed, &shapes, page_id, 11, "Width"),
        Some(3.0),
        "the member's inherited Width materialized"
    );
    assert_eq!(
        resolved(&ed, &shapes, page_id, 10, "Width"),
        Some(5.0),
        "the bare group's own inherited Width materialized too"
    );
    // The ownership rules: the cached xform snapshot and the OWN cell
    // stay; the inherited themed cache takes the master's value
    // (theme-less, the resolver never returns the cache).
    let pin = clone_m1.sheet.cell("PinX").unwrap();
    assert_eq!(pin.v.as_deref(), Some("0.5"));
    assert_eq!(pin.f.as_deref(), Some("Inh"));
    assert_eq!(resolved(&ed, &shapes, page_id, 11, "PinX"), Some(0.5));
    assert_eq!(
        resolved(&ed, &shapes, page_id, 11, "LineWeight"),
        Some(0.01)
    );
    assert_eq!(
        clone_m1.sheet.cell("LineWeight").unwrap().f,
        None,
        "the own cell is kept verbatim, not replaced by a cache"
    );
    assert_eq!(
        resolved(&ed, &shapes, page_id, 11, "FillForegnd"),
        Some(4.0)
    );
    assert_eq!(
        clone_m1.sheet.cell("FillForegnd").unwrap().v.as_deref(),
        Some("4"),
        "the themed cache took the master's value"
    );
    // Materialized cells are VALUES: the master-namespace formula
    // cannot ride along — on the page its `Sheet.9!` would misbind,
    // and the remap holds 9→8 (a page member!), so a verbatim copy
    // would have been rewritten onto the unrelated clone. The value
    // stands alone.
    let height = clone_m1.sheet.cell("Height").unwrap();
    assert_eq!(height.v.as_deref(), Some("2"));
    assert_eq!(height.f, None, "the master-namespace formula is stripped");
    assert_eq!(resolved(&ed, &shapes, page_id, 11, "Height"), Some(2.0));
    // The THEMEVAL cell is a winning local step theme-less (No Style
    // diversion): it is kept, and the master's LineColor=2 never
    // displaces it.
    let linecolor = clone_m1.sheet.cell("LineColor").unwrap();
    assert_eq!(linecolor.v.as_deref(), Some("Themed"));
    assert_eq!(resolved(&ed, &shapes, page_id, 11, "LineColor"), Some(0.0));
    // The style id and the named User row rode along — resolvable
    // with an EMPTY chain (the lost context is not needed anymore).
    assert_eq!(clone_m1.line_style, Some(3));
    assert!(
        clone_m1
            .attrs
            .iter()
            .any(|(k, v)| k == "LineStyle" && v == "3"),
        "the style id reached the serialized attribute list: {:?}",
        clone_m1.attrs
    );
    let meta = ed
        .doc
        .effective_user_row(clone_m1, &[], "Meta")
        .and_then(|r| r.cell("Value"))
        .and_then(|c| c.v.clone());
    assert_eq!(meta.as_deref(), Some("7"));
    // The themed cell's formula survived the copy — field AND
    // serialized attribute.
    let prompt = clone_m1
        .sheet
        .sections_named("User")
        .iter()
        .find_map(|sec| sec.named_row("Meta"))
        .and_then(|r| r.cell("Prompt"))
        .unwrap();
    assert_eq!(prompt.f.as_deref(), Some("THEMEVAL()"));
    assert!(
        prompt
            .attrs
            .iter()
            .any(|(k, v)| k == "F" && v == "THEMEVAL()"),
        "the F attribute rides with the retained formula: {:?}",
        prompt.attrs
    );

    // The member whose lookup resolved to nothing gains nothing
    // (there was nothing to materialize) and stays unpinned: the #637
    // sentinel guards members under a master-backed group that
    // remains in scope, and this member's master-bearing ancestor sat
    // ABOVE the duplicated subtree — gone with the push, so no master
    // is ever consulted for the fresh IDs to collide with.
    assert_eq!(clone_m4.master_shape, None);
    assert_eq!(clone_m4.sheet.cell("Width"), None);

    // The originals are untouched — no local materialized cells; they
    // still inherit through the master.
    let orig_m1 = vsdx::model::find_shape_by_id(&shapes, 1).unwrap();
    assert_eq!(orig_m1.sheet.cell("Width"), None);
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "Width"), Some(3.0));
    let orig_group = vsdx::model::find_shape_by_id(&shapes, 3).unwrap();
    assert_eq!(orig_group.sheet.cell("Width"), None);
    assert_eq!(orig_group.line_style, None);

    // The materialized clone round-trips a save.
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("lost-context-dup.vsdx");
    ed.save_as(&out).unwrap();
    let back = Editor::open(&out).unwrap();
    let sh6 = vsdx::model::find_shape_by_id(&back.doc.pages[0].shapes, 11).unwrap();
    assert_eq!(
        sh6.sheet.cell("Width").and_then(|c| c.v.as_deref()),
        Some("3")
    );
    assert_eq!(
        sh6.sheet.cell("Height").and_then(|c| c.f.clone()),
        None,
        "the stripped formula stays stripped through a save"
    );
    // ...and the retained themed User formula keeps it through the
    // save too.
    let prompt2 = sh6
        .sheet
        .sections_named("User")
        .iter()
        .find_map(|sec| sec.named_row("Meta"))
        .and_then(|r| r.cell("Prompt"))
        .unwrap();
    assert_eq!(prompt2.f.as_deref(), Some("THEMEVAL()"));
    assert!(prompt2.attrs.iter().any(|(k, _)| k == "F"));

    // Undo removes the whole clone; the original still inherits.
    ed.undo().unwrap();
    assert!(vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 10).is_none());
    let shapes = ed.doc.pages[0].shapes.clone();
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "Width"), Some(3.0));
}

/// #642 review: a bare child under a MASTER-BACKED cloned root keeps
/// live inheritance through that root after the push — the root rides
/// along as lookup context — so the planner must not materialize it
/// from the OUTSIDE master (which would overwrite the values the
/// child's own master answers).
#[test]
fn duplicate_keeps_a_master_backed_roots_children_live() {
    // Master 7's child 1 says Width=3; master 8's child 1 says
    // Width=5. Page: master instance 2 (master 7) → inner group 3
    // (master 8) → bare member 1. The member's nearest master-bearing
    // ancestor is the INNER group (master 8), not the outer instance.
    let mut doc = vsdx::Document::default();
    let mut m7 = Shape {
        id: 1,
        ..Default::default()
    };
    m7.sheet.set_cell("Width", Cell::value("3"));
    let mut m8 = Shape {
        id: 1,
        ..Default::default()
    };
    m8.sheet.set_cell("Width", Cell::value("5"));
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![m7],
        ..Default::default()
    });
    doc.masters.push(vsdx::model::Master {
        id: 8,
        shapes: vec![m8],
        ..Default::default()
    });
    let member = Shape {
        id: 1,
        attrs: vec![
            ("ID".to_string(), "1".to_string()),
            ("Type".to_string(), "Shape".to_string()),
        ],
        ..Default::default()
    };
    let mut inner = Shape {
        id: 3,
        type_: Some("Group".into()),
        master: Some(8),
        sub_shapes: vec![member],
        ..Default::default()
    };
    inner.attrs = vec![
        ("ID".to_string(), "3".to_string()),
        ("Type".to_string(), "Group".to_string()),
        ("Master".to_string(), "8".to_string()),
    ];
    let outer = Shape {
        id: 2,
        type_: Some("Group".into()),
        master: Some(7),
        sub_shapes: vec![inner],
        ..Default::default()
    };
    let page_id = 1;
    doc.pages.push(vsdx::model::Page {
        id: page_id,
        name: "Page-1".into(),
        shapes: vec![outer],
        ..Default::default()
    });
    let mut ed = Editor::new(doc);

    // Pre: the member resolves through master 8 (the nearest
    // master-bearing ancestor), not master 7.
    let shapes = ed.doc.pages[0].shapes.clone();
    let sh1 = vsdx::model::find_shape_by_id(&shapes, 1).unwrap();
    let chain = dc_core::scope::shape_chain(&ed.doc, page_id, 1).unwrap();
    assert_eq!(
        ed.doc
            .resolve_cell(sh1, &chain, "Width")
            .and_then(|c| c.numeric()),
        Some(5.0)
    );

    // Duplicate the inner group: the clone lands top-level carrying
    // Master=8, so its member keeps resolving LIVE through it.
    ed.apply(dc_core::DuplicateShape::new(page_id, 3, (0.25, 0.0)))
        .unwrap();

    let shapes = ed.doc.pages[0].shapes.clone();
    let clone_root = vsdx::model::find_shape_by_id(&shapes, 4).unwrap();
    assert_eq!(clone_root.master, Some(8), "the clone root rides along");
    let clone_member = vsdx::model::find_shape_by_id(&shapes, 5).unwrap();
    let chain = dc_core::scope::shape_chain(&ed.doc, page_id, 5).unwrap();
    assert_eq!(
        ed.doc
            .resolve_cell(clone_member, &chain, "Width")
            .and_then(|c| c.numeric()),
        Some(5.0),
        "the member keeps its master-8 value"
    );
    assert_eq!(
        clone_member.sheet.cell("Width"),
        None,
        "nothing was materialized from the outside master 7"
    );
}

/// #642 review, the mixed-style case: the target carries an explicit
/// FillStyle and inherits its LineStyle through the lost ancestor.
/// `shape_style_for`'s generic branch prefers the target's own
/// LineStyle over its FillStyle, so filling the missing LineStyle
/// field would re-anchor every generic-branch name from the target's
/// fill onto the master child's line style — the field stays empty
/// and the target's fill keeps answering. With DISTINCT stylesheet
/// values on the two styles, the generic branch must resolve the
/// fill's value before AND after, while the line formatting that
/// only the source's line cascade carried is baked in as cells.
#[test]
fn duplicate_fills_missing_line_style_only_without_an_anchor_fill() {
    let mut doc = vsdx::Document::default();
    // Style 2 (the target's fill anchor): the generic branch's value.
    // Style 3 (the master child's line cascade): the line formatting,
    // and a DIFFERENT generic value the target must never pick up.
    let mut style2 = vsdx::model::StyleSheet {
        id: 2,
        ..Default::default()
    };
    style2.sheet.set_cell("Rounding", Cell::value("0.1"));
    let mut style3 = vsdx::model::StyleSheet {
        id: 3,
        ..Default::default()
    };
    style3.sheet.set_cell("Rounding", Cell::value("0.5"));
    style3.sheet.set_cell("LineColor", Cell::value("2"));
    style3.sheet.set_cell("LineWeight", Cell::value("0.05"));
    doc.stylesheets.push(style2);
    doc.stylesheets.push(style3);
    let mut mchild1 = Shape {
        id: 1,
        line_style: Some(3),
        ..Default::default()
    };
    mchild1.sheet.set_cell("Width", Cell::value("3"));
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![mchild1],
        ..Default::default()
    });
    let mut m1 = Shape {
        id: 1,
        fill_style: Some(2),
        attrs: vec![
            ("ID".to_string(), "1".to_string()),
            ("Type".to_string(), "Shape".to_string()),
            ("FillStyle".to_string(), "2".to_string()),
        ],
        ..Default::default()
    };
    // An inherited LineColor cache: presence is not ownership — the
    // cache defers to the cascade exactly as before the duplicate, so
    // the bake must still land (#642 review round 4).
    m1.sheet.set_cell(
        "LineColor",
        Cell {
            v: Some("1".into()),
            f: Some("Inh".into()),
            ..Default::default()
        },
    );
    let mut group = Shape {
        id: 3,
        type_: Some("Group".into()),
        sub_shapes: vec![m1],
        ..Default::default()
    };
    group.attrs = vec![
        ("ID".to_string(), "3".to_string()),
        ("Type".to_string(), "Group".to_string()),
    ];
    let instance = Shape {
        id: 2,
        type_: Some("Group".into()),
        master: Some(7),
        sub_shapes: vec![group],
        ..Default::default()
    };
    let page_id = 1;
    doc.pages.push(vsdx::model::Page {
        id: page_id,
        name: "Page-1".into(),
        shapes: vec![instance],
        ..Default::default()
    });
    let mut ed = Editor::new(doc);

    // Pre: the generic branch answers from the FILL style (0.1, never
    // the line style's 0.5); the line formatting cascades through the
    // master child's line style (style 3).
    fn resolved(ed: &Editor, shapes: &[Shape], page_id: i64, sid: i64, name: &str) -> Option<f64> {
        let sh = vsdx::model::find_shape_by_id(shapes, sid)?;
        let chain = dc_core::scope::shape_chain(&ed.doc, page_id, sid).ok()?;
        ed.doc
            .resolve_cell(sh, &chain, name)
            .and_then(|c| c.numeric())
    }
    let shapes = ed.doc.pages[0].shapes.clone();
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "Rounding"), Some(0.1));
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "LineColor"), Some(2.0));
    assert_eq!(resolved(&ed, &shapes, page_id, 1, "LineWeight"), Some(0.05));

    ed.apply(dc_core::DuplicateShape::new(page_id, 3, (0.25, 0.0)))
        .unwrap();

    let shapes = ed.doc.pages[0].shapes.clone();
    let clone_m1 = vsdx::model::find_shape_by_id(&shapes, 5).unwrap();
    assert_eq!(
        clone_m1.fill_style,
        Some(2),
        "the target's explicit fill anchor is untouched"
    );
    assert_eq!(
        clone_m1.line_style, None,
        "the LineStyle field is not filled over an anchor fill"
    );
    assert!(
        !clone_m1.attrs.iter().any(|(k, _)| k == "LineStyle"),
        "and nothing leaked into the serialized attributes"
    );
    // The generic branch still answers from the fill style.
    assert_eq!(
        resolved(&ed, &shapes, page_id, 5, "Rounding"),
        Some(0.1),
        "the generic fallback keeps the fill's value, not the line style's"
    );
    // The line formatting that only the style cascade carried is
    // baked in as local cells, so it survives the lost context —
    // including past the member's own inherited cache: the cache
    // (V=1, F='Inh') deferred to this very cascade pre-move, so the
    // bake replaces it; without that the clone would resolve 0 from
    // No Style.
    assert_eq!(
        resolved(&ed, &shapes, page_id, 5, "LineColor"),
        Some(2.0),
        "LineColor cascaded through the source's line style is baked"
    );
    assert_eq!(resolved(&ed, &shapes, page_id, 5, "LineWeight"), Some(0.05));
    assert_eq!(
        clone_m1
            .sheet
            .cell("LineColor")
            .and_then(|c| c.v.as_deref()),
        Some("2"),
        "the bake is a local cell, not a live cascade"
    );
    assert_eq!(
        clone_m1.sheet.cell("LineColor").unwrap().f,
        None,
        "baked cells are values, not formulas"
    );
    // The inherited cell values still arrive — the cell materialization
    // is unaffected by the style-field rule.
    assert_eq!(resolved(&ed, &shapes, page_id, 5, "Width"), Some(3.0));
}

/// #658's themed-document fixture: an inline package whose only extra
/// part is the Office `<a:clrScheme>` (the same synthetic scheme the
/// dc svg theme tests ship — accent1 `#5B9BD5`), plus a page whose
/// `PageSheet` carries the Theme Properties row at 33, so
/// `page_theme_resolves` answers true and the resolver's themed arms
/// arm. Values are synthetic, never Microsoft content.
fn themed_doc_with_page() -> Document {
    use std::io::Write as _;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("[Content_Types].xml", opts).unwrap();
        z.write_all(
            br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#,
        )
        .unwrap();
        z.start_file("visio/theme/theme1.xml", opts).unwrap();
        z.write_all(
            br#"<a:theme><a:themeElements><a:clrScheme name="Office">
<a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FEFFFF"/></a:lt1>
<a:accent1><a:srgbClr val="5B9BD5"/></a:accent1>
</a:clrScheme></a:themeElements></a:theme>"#,
        )
        .unwrap();
        z.finish().unwrap();
    }
    buf.set_position(0);
    let mut doc = Document {
        package: Some(vsdx::Package::from_reader(buf).unwrap()),
        ..Document::default()
    };
    let mut sheet = vsdx::model::Sheet::default();
    sheet.set_cell("ThemeIndex", Cell::value("33"));
    sheet.set_cell("ColorSchemeIndex", Cell::value("33"));
    doc.pages.push(vsdx::model::Page {
        id: 1,
        name: "Page-1".into(),
        ..vsdx::model::Page::default()
    });
    doc.pages[0].children.push(IndexChild::Sheet {
        tag: "PageSheet".to_string(),
        sheet,
    });
    doc
}

/// #658: the materialization loop dropped themed master cells that
/// WIN the master step. A master child's `FillForegnd V='Themed'
/// F='Inh'` wins resolution on a themed page (the resolver's
/// master-step themed arm) — the loop's blanket inherited-skip
/// dropped it, and the detached clone fell back to its FillStyle
/// value instead of the themed fill. The master-step acceptance rule
/// now rides in the loop: a themed inherited cell lands (ordinary
/// inherited caches stay skipped).
#[test]
fn duplicate_materializes_a_themed_master_cells_fill_winner() {
    let mut doc = themed_doc_with_page();
    let page_id = doc.pages[0].id;
    // Style 2: the fill fallback the clone would wrongly resolve —
    // No-Style-ish white.
    let mut style2 = vsdx::model::StyleSheet {
        id: 2,
        ..Default::default()
    };
    style2.sheet.set_cell("FillForegnd", Cell::value("1"));
    doc.stylesheets.push(style2);
    // Master 7's child 1: the themed fill WINNER, inherited form.
    let mut mchild1 = Shape {
        id: 1,
        fill_style: Some(2),
        ..Default::default()
    };
    mchild1.sheet.set_cell(
        "FillForegnd",
        Cell {
            v: Some("Themed".into()),
            f: Some("Inh".into()),
            ..Default::default()
        },
    );
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![mchild1],
        ..Default::default()
    });
    // Page: master instance 2 → bare group 3 → bare member 1 (the
    // fill-style anchor the clone keeps).
    let mut m1 = Shape {
        id: 1,
        fill_style: Some(2),
        attrs: vec![
            ("ID".to_string(), "1".to_string()),
            ("Type".to_string(), "Shape".to_string()),
            ("FillStyle".to_string(), "2".to_string()),
        ],
        ..Default::default()
    };
    m1.sheet.set_cell("Width", Cell::value("3"));
    let group = Shape {
        id: 3,
        type_: Some("Group".into()),
        sub_shapes: vec![m1],
        attrs: vec![
            ("ID".to_string(), "3".to_string()),
            ("Type".to_string(), "Group".to_string()),
        ],
        ..Default::default()
    };
    doc.pages[0].shapes.push(Shape {
        id: 2,
        type_: Some("Group".into()),
        master: Some(7),
        sub_shapes: vec![group],
        ..Default::default()
    });
    let mut ed = Editor::new(doc);

    // Pre: the themed page makes the master's inherited Themed cell
    // the resolution WINNER (the master-step themed arm).
    let resolve_fill = |ed: &Editor, sid: i64| {
        let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid)?;
        let chain = dc_core::scope::shape_chain(&ed.doc, page_id, sid).ok()?;
        ed.doc
            .resolve_cell_for_page(&ed.doc.pages[0], sh, &chain, "FillForegnd")
    };
    assert!(
        resolve_fill(&ed, 1).is_some_and(|c| c.is_themed()),
        "the inherited Themed master cell wins on the themed page"
    );

    ed.apply(dc_core::DuplicateShape::new(page_id, 3, (0.25, 0.0)))
        .unwrap();

    // The clone group is the new top-level shape; its member 1 is the
    // detached target.
    let clone_group = ed.doc.pages[0]
        .shapes
        .iter()
        .find(|s| s.id != 2 && s.type_.as_deref() == Some("Group"))
        .expect("the duplicate lands a new top-level group");
    let clone_m1 = &clone_group.sub_shapes[0];
    assert_eq!(
        clone_m1
            .sheet
            .cell("FillForegnd")
            .and_then(|c| c.v.as_deref()),
        Some("Themed"),
        "the themed master winner lands on the detached target"
    );
    // And the clone resolves themed — not its FillStyle's white.
    let clone_id = clone_m1.id;
    assert!(
        resolve_fill(&ed, clone_id).is_some_and(|c| c.is_themed()),
        "the detached clone keeps resolving the themed fill, not the style fallback"
    );
}

/// #658: the mixed-style line-cascade bake ignored the page theme.
/// The two-arg cascade walk is theme-less: a source line style whose
/// `LineColor` is Themed walked PAST it to No Style's numeric, and
/// that numeric snapshot overrode the themed color on the detached
/// target. The bake now rides the page-aware walk — the Themed cell
/// lands as the theme value carrier; theme-less pages keep the old
/// walk's behavior (pinned by the sibling tests above).
/// PR #659 round: only LineColor takes the themed walk — the one
/// Line* name the renderer resolves page-aware. A Themed LinePattern
/// mid-chain pins the split: the bake lands the PLAIN cascade's
/// answer for it (the renderer's plain walk would skip a baked
/// Themed cell and No Style would show through).
#[test]
fn the_line_cascade_bake_honors_the_page_theme() {
    let mut doc = themed_doc_with_page();
    let page_id = doc.pages[0].id;
    // No Style: the numeric the theme-less walk would bake.
    let mut no_style = vsdx::model::StyleSheet {
        id: 0,
        ..Default::default()
    };
    no_style.sheet.set_cell("LineColor", Cell::value("0"));
    no_style.sheet.set_cell("LinePattern", Cell::value("1"));
    // Style 2: the target's fill anchor (a distinct fill value).
    let mut style2 = vsdx::model::StyleSheet {
        id: 2,
        ..Default::default()
    };
    style2.sheet.set_cell("FillForegnd", Cell::value("1"));
    // Style 4: mid-chain plain answer — the LinePattern the plain walk
    // stops at after walking past style 3's Themed cell.
    let mut style4 = vsdx::model::StyleSheet {
        id: 4,
        ..Default::default()
    };
    style4.sheet.set_cell("LinePattern", Cell::value("0"));
    style4
        .attrs
        .push(("LineStyle".to_string(), "0".to_string()));
    // Style 3: the source's line cascade — a Themed LineColor AND a
    // Themed LinePattern chained down through style 4 to No Style.
    let mut style3 = vsdx::model::StyleSheet {
        id: 3,
        ..Default::default()
    };
    style3.sheet.set_cell(
        "LineColor",
        Cell {
            v: Some("Themed".into()),
            f: Some("THEMEVAL()".into()),
            ..Default::default()
        },
    );
    style3.sheet.set_cell(
        "LinePattern",
        Cell {
            v: Some("Themed".into()),
            f: Some("Inh".into()),
            ..Default::default()
        },
    );
    style3
        .attrs
        .push(("LineStyle".to_string(), "4".to_string()));
    doc.stylesheets.extend([no_style, style2, style3, style4]);
    // Master 7's child 1 carries only the line-style link — the line
    // color lives on the STYLE cascade, which is what the bake exists
    // to carry across the lost context.
    let mchild1 = Shape {
        id: 1,
        line_style: Some(3),
        ..Default::default()
    };
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![mchild1],
        ..Default::default()
    });
    // Page: instance 2 → group 3 → member 1 with a fill anchor and NO
    // LineStyle field (the bake branch's condition).
    let m1 = Shape {
        id: 1,
        fill_style: Some(2),
        attrs: vec![
            ("ID".to_string(), "1".to_string()),
            ("Type".to_string(), "Shape".to_string()),
            ("FillStyle".to_string(), "2".to_string()),
        ],
        ..Default::default()
    };
    let group = Shape {
        id: 3,
        type_: Some("Group".into()),
        sub_shapes: vec![m1],
        attrs: vec![
            ("ID".to_string(), "3".to_string()),
            ("Type".to_string(), "Group".to_string()),
        ],
        ..Default::default()
    };
    doc.pages[0].shapes.push(Shape {
        id: 2,
        type_: Some("Group".into()),
        master: Some(7),
        sub_shapes: vec![group],
        ..Default::default()
    });
    let mut ed = Editor::new(doc);

    // Pre: the themed cascade stops at the Themed cell — the line
    // color the resolver has been winning.
    let resolve_line = |ed: &Editor, sid: i64| {
        let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid)?;
        let chain = dc_core::scope::shape_chain(&ed.doc, page_id, sid).ok()?;
        ed.doc
            .resolve_cell_for_page(&ed.doc.pages[0], sh, &chain, "LineColor")
    };
    assert!(
        resolve_line(&ed, 1).is_some_and(|c| c.is_themed()),
        "the source's line cascade answers Themed on the themed page"
    );
    // Pre: the PLAIN resolver — the one the renderer uses for every
    // non-color Line* name — never stops at a Themed cell: it walks
    // past style 3's to style 4's "0".
    let resolve_plain = |ed: &Editor, sid: i64, name: &str| {
        let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid)?;
        let chain = dc_core::scope::shape_chain(&ed.doc, page_id, sid).ok()?;
        ed.doc.resolve_cell(sh, &chain, name)
    };
    assert_eq!(
        resolve_plain(&ed, 1, "LinePattern")
            .and_then(|c| c.numeric())
            .map(|v| v as i64),
        Some(0),
        "the plain walk answers style 4's LinePattern, not the Themed cell"
    );

    ed.apply(dc_core::DuplicateShape::new(page_id, 3, (0.25, 0.0)))
        .unwrap();

    let clone_group = ed.doc.pages[0]
        .shapes
        .iter()
        .find(|s| s.id != 2 && s.type_.as_deref() == Some("Group"))
        .expect("the duplicate lands a new top-level group");
    let clone_m1 = &clone_group.sub_shapes[0];
    assert_eq!(
        clone_m1
            .sheet
            .cell("LineColor")
            .and_then(|c| c.v.as_deref()),
        Some("Themed"),
        "the bake lands the Themed cell, not No Style's numeric"
    );
    assert_eq!(
        clone_m1
            .sheet
            .cell("LineColor")
            .and_then(|c| c.f.as_deref()),
        Some("THEMEVAL()"),
        "the theme value carrier keeps its formula"
    );
    assert_eq!(
        clone_m1
            .sheet
            .cell("LinePattern")
            .and_then(|c| c.numeric())
            .map(|v| v as i64),
        Some(0),
        "LinePattern bakes the PLAIN cascade answer — a baked Themed cell is one the renderer's plain walk would skip, and No Style would show through"
    );
    let clone_id = clone_m1.id;
    assert!(
        resolve_line(&ed, clone_id).is_some_and(|c| c.is_themed()),
        "the detached clone keeps resolving the themed line color"
    );
}

/// #642 architecture review: a generic inheritance snapshot keeps
/// PAGE relationships and table-INTERNAL state out of the clone. A
/// master-side `User.msvSDContainerShape` names a page shape ID in the
/// MASTER's context — copied, it would publish membership in an
/// unrelated top-level shape (the UI reads the row locally) — and is
/// excluded for every source shape type. The table grid markers are
/// excluded only in GROUP context (they are table state there, and a
/// copied lone `User.Rows` marker would classify the detached group as
/// a table the grid reader cannot supply); on a non-Group shape the
/// same names are ordinary custom User rows and their values are
/// preserved. An innocent named row always rides.
#[test]
fn duplicate_keeps_page_relationships_and_table_markers_out_of_the_snapshot() {
    let mut doc = vsdx::Document::default();
    let mut mchild1 = Shape {
        id: 1,
        ..Default::default()
    };
    mchild1.sheet.set_cell("Width", Cell::value("3"));
    mchild1
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "User".into(),
            rows: vec![
                vsdx::model::Row {
                    n: Some("msvSDContainerShape".into()),
                    cells: vec![("Value".to_string(), Cell::value("9"))],
                    ..Default::default()
                },
                vsdx::model::Row {
                    n: Some("Rows".into()),
                    cells: vec![("Value".to_string(), Cell::value("2"))],
                    ..Default::default()
                },
                vsdx::model::Row {
                    n: Some("Note".into()),
                    cells: vec![("Value".to_string(), Cell::value("hi"))],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }));
    // A second source whose only User row is a custom `Rows` VALUE on
    // a member that stays a plain Shape — data, not table state.
    let mut mchild4 = Shape {
        id: 4,
        ..Default::default()
    };
    mchild4
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "User".into(),
            rows: vec![vsdx::model::Row {
                n: Some("Rows".into()),
                cells: vec![("Value".to_string(), Cell::value("7"))],
                ..Default::default()
            }],
            ..Default::default()
        }));
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![mchild1, mchild4],
        ..Default::default()
    });
    let parsed = |id: i64| Shape {
        id,
        attrs: vec![
            ("ID".to_string(), id.to_string()),
            ("Type".to_string(), "Shape".to_string()),
        ],
        ..Default::default()
    };
    // Member 1 is a bare GROUP (the table-marker context); member 4 a
    // plain Shape.
    let mut m1 = parsed(1);
    m1.type_ = Some("Group".into());
    let m4 = parsed(4);
    let mut group = parsed(3);
    group.type_ = Some("Group".into());
    group.sub_shapes = vec![m1, m4];
    let instance = Shape {
        id: 2,
        type_: Some("Group".into()),
        master: Some(7),
        sub_shapes: vec![group],
        ..Default::default()
    };
    let page_id = 1;
    doc.pages.push(vsdx::model::Page {
        id: page_id,
        name: "Page-1".into(),
        // Shape 9: the UNRELATED top-level shape the membership marker
        // would bind to (the membership convention reads the row's
        // value as a PAGE id).
        shapes: vec![instance, parsed(9)],
        ..Default::default()
    });
    let mut ed = Editor::new(doc);

    // Pre: the source members' rows are master-side (nothing local).
    let shapes = ed.doc.pages[0].shapes.clone();
    let orig_m1 = vsdx::model::find_shape_by_id(&shapes, 1).unwrap();
    assert_eq!(
        orig_m1.sheet.sections_named("User").len(),
        0,
        "nothing is local before the duplicate"
    );

    // Duplicate the bare group: clone root 10, members 11 and 12.
    ed.apply(dc_core::DuplicateShape::new(page_id, 3, (0.25, 0.0)))
        .unwrap();

    let shapes = ed.doc.pages[0].shapes.clone();
    let clone_m1 = vsdx::model::find_shape_by_id(&shapes, 11).unwrap();
    let clone_m4 = vsdx::model::find_shape_by_id(&shapes, 12).unwrap();
    let user_rows = |s: &Shape, name: &str| -> bool {
        s.sheet
            .sections_named("User")
            .iter()
            .any(|sec| sec.named_row(name).is_some())
    };
    // On the GROUP member: the page relationship and the table marker
    // did NOT come along — no membership in the unrelated shape 9, no
    // phantom table grid.
    assert!(
        !user_rows(clone_m1, "msvSDContainerShape"),
        "the page-relationship marker is kept out of the snapshot"
    );
    assert!(
        !user_rows(clone_m1, "Rows"),
        "the table grid marker is kept out of the group snapshot"
    );
    // An innocent named row still rides, and so does the cell content.
    assert!(user_rows(clone_m1, "Note"));
    let chain = dc_core::scope::shape_chain(&ed.doc, page_id, 11).unwrap();
    assert_eq!(
        ed.doc
            .resolve_cell(clone_m1, &chain, "Width")
            .and_then(|c| c.numeric()),
        Some(3.0)
    );
    // On the SHAPE member the same name is ordinary custom data and is
    // preserved.
    assert!(
        user_rows(clone_m4, "Rows"),
        "a custom Rows value on a non-Group shape is preserved"
    );
    let rows_value = clone_m4
        .sheet
        .sections_named("User")
        .iter()
        .find_map(|sec| sec.named_row("Rows"))
        .and_then(|r| r.cell("Value"))
        .and_then(|c| c.v.clone());
    assert_eq!(rows_value.as_deref(), Some("7"));
    // The unrelated shape 9 is untouched and bound to nothing.
    let shape9 = vsdx::model::find_shape_by_id(&shapes, 9).unwrap();
    assert_eq!(shape9.sheet.sections_named("User").len(), 0);
}

/// #236: a duplicate of a NESTED member lands top-level (apply pushes
/// the clone to page.shapes), so its touched() is the clone's new
/// membership — not Ink on the containing group, which never changed.
#[test]
fn duplicate_nested_member_reports_membership_not_group_ink() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let group = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(AddShape {
        page,
        parent: None,
        shape: Shape {
            id: group,
            ..Default::default()
        },
    })
    .unwrap();
    let member = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(AddShape {
        page,
        parent: Some(group),
        shape: Shape {
            id: member,
            ..Default::default()
        },
    })
    .unwrap();

    let cmd = dc_core::DuplicateShape::new(page, member, (0.25, -0.25));
    // Pre-apply (no clone yet): conservative page touch.
    let pre = cmd.touched(&ed.doc);
    assert!(
        pre.shapes.is_empty() && pre.pages == vec![page],
        "pre-apply duplicate touched stays conservative: {pre:?}"
    );
    let (_, touched) = ed
        .apply(dc_core::DuplicateShape::new(page, member, (0.25, -0.25)))
        .unwrap();
    // The clone exists TOP-LEVEL and its touch is membership.
    let clone_id = dc_core::commands::next_shape_id(&ed.doc, page) - 1;
    let page_shapes = &ed.doc.pages[0].shapes;
    assert!(
        page_shapes.iter().any(|s| s.id == clone_id),
        "the clone landed top-level"
    );
    assert!(
        touched
            .shapes
            .iter()
            .any(|t| t.shape == clone_id && t.touch == dc_core::Touch::Membership),
        "post-apply touched is the clone's membership: {touched:?}"
    );
    assert!(
        !touched
            .shapes
            .iter()
            .any(|t| t.shape == group && t.touch == dc_core::Touch::Ink),
        "the containing group's ink never changed: {touched:?}"
    );
}

/// #236: a nested member's z-order touch names the member in `sub` —
/// the pixels that can change are exactly where its ink overlaps the
/// siblings it swaps with, so the layer store can patch the member's
/// own region. (ReorderShape::apply still only reorders top-level
/// shapes; the mapping is what the store pairs when that changes.)
#[test]
fn reorder_touched_names_the_nested_member() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let group = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(AddShape {
        page,
        parent: None,
        shape: Shape {
            id: group,
            ..Default::default()
        },
    })
    .unwrap();
    let member = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(AddShape {
        page,
        parent: Some(group),
        shape: Shape {
            id: member,
            ..Default::default()
        },
    })
    .unwrap();
    let touched = dc_core::ReorderShape::new(page, member, true).touched(&ed.doc);
    assert!(
        touched
            .shapes
            .iter()
            .any(|t| t.shape == group && t.sub == Some(member) && t.touch == dc_core::Touch::Ink),
        "nested reorder touched names the member: {touched:?}"
    );
}

/// #236: the glue-record commands ride their connector — Ink on the
/// connector's top-level ancestor with `sub` naming it when nested —
/// instead of the trait default's doc-wide dirtying. Master-owned
/// records keep the conservative default.
#[test]
fn connector_touch_scopes_glue_records_to_the_connector() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let group = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(AddShape {
        page,
        parent: None,
        shape: Shape {
            id: group,
            ..Default::default()
        },
    })
    .unwrap();
    let conn = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(AddShape {
        page,
        parent: Some(group),
        shape: Shape {
            id: conn,
            ..Default::default()
        },
    })
    .unwrap();
    let record = Connect::new(conn, "EndX", 3, group, "Connections.X1", 100);
    // The record must exist for RemoveConnect's pre-apply read.
    let mut list = ed.doc.pages[0].connects();
    list.list.push(record.clone());
    ed.doc.pages[0].set_connects(&list);
    // Pre-apply RemoveConnect reads the record at its index.
    let pre = RemoveConnect::new(ConnectsOwner::Page(page), 0).touched(&ed.doc);
    assert!(
        pre.shapes
            .iter()
            .any(|t| t.shape == group && t.sub == Some(conn) && t.touch == dc_core::Touch::Ink),
        "page-owned record touched rides the nested connector: {pre:?}"
    );
    let add = AddConnect {
        owner: ConnectsOwner::Page(page),
        connect: record,
    };
    assert_eq!(add.touched(&ed.doc), pre, "AddConnect scopes the same way");
    let master_owned = AddConnect {
        owner: ConnectsOwner::Master(7),
        connect: Connect::new(conn, "EndX", 3, group, "Connections.X1", 100),
    };
    let t = master_owned.touched(&ed.doc);
    assert!(
        t.shapes.is_empty() && !t.pages.is_empty(),
        "master-owned records keep the doc-wide default: {t:?}"
    );
}

#[test]
fn reorder_shape_moves_zorder_and_restores() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let mut ids = [0i64; 3];
    for id in &mut ids {
        *id = dc_core::commands::next_shape_id(&ed.doc, page);
        let s = vsdx::model::Shape {
            id: *id,
            ..Default::default()
        };
        ed.apply(dc_core::AddShape {
            page,
            parent: None,
            shape: s,
        })
        .unwrap();
    }
    let order = |ed: &Editor| -> Vec<i64> {
        ed.doc
            .pages
            .iter()
            .find(|p| p.id == page)
            .unwrap()
            .shapes
            .iter()
            .map(|s| s.id)
            .collect()
    };
    assert_eq!(order(&ed), ids.to_vec());

    ed.apply(dc_core::ReorderShape::new(page, ids[0], true))
        .unwrap(); // bring to front
    assert_eq!(order(&ed), vec![ids[1], ids[2], ids[0]]);
    ed.apply(dc_core::ReorderShape::new(page, ids[0], false))
        .unwrap(); // send to back
    assert_eq!(order(&ed), vec![ids[0], ids[1], ids[2]]);

    ed.undo().unwrap();
    ed.undo().unwrap();
    assert_eq!(order(&ed), ids.to_vec(), "both reorder steps undo");
}

#[test]
fn set_row_cell_materializes_missing_character_section_with_undo() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let sid = dc_core::commands::next_shape_id(&ed.doc, page);
    // A master-backed instance whose sheet carries NO local Character
    // section (the common case for placed shapes).
    let s = vsdx::model::Shape {
        id: sid,
        master: Some(7), // blank template master with Character rows
        ..Default::default()
    };
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: s,
    })
    .unwrap();

    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape { page, shape: sid },
        "Character",
        0,
        dc_core::commands::RowSel::Ix(0),
        "Size",
        vsdx::model::Cell::value("0.1666"),
    ))
    .unwrap();

    // The local section/row now exist with the written value.
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid).unwrap();
    let secs = sh.sheet.sections_named("Character");
    let sec = secs.first().expect("Character section materialized");
    let size = sec.rows[0].cell("Size").and_then(|c| c.numeric()).unwrap();
    assert!((size - 0.1666).abs() < 1e-9);

    // Undo removes the materialized row/section again.
    ed.undo().unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid).unwrap();
    assert!(
        sh.sheet.sections_named("Character").is_empty(),
        "materialized section removed on undo"
    );
}

/// #196's evidence shape: a container-flavored master whose root
/// carries the SDCONT User rows (Prompt cells, STR units), pushed into
/// a blank document for the materialization-seed tests.
fn container_master(id: i64) -> vsdx::model::Master {
    let row = |n: &str, value: vsdx::model::Cell| vsdx::model::Row {
        n: Some(n.into()),
        cells: vec![
            ("Value".into(), value),
            ("Prompt".into(), vsdx::model::Cell::value("")),
        ],
        ..vsdx::model::Row::default()
    };
    let mut root_sheet = vsdx::model::Sheet::default();
    root_sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "User".into(),
            ix: 0,
            rows: vec![
                row(
                    "msvStructureType",
                    vsdx::model::Cell {
                        v: Some("Container".into()),
                        u: Some("STR".into()),
                        ..vsdx::model::Cell::default()
                    },
                ),
                row("msvSDContainerNoHighlight", vsdx::model::Cell::value("0")),
            ],
            ..vsdx::model::Section::default()
        }));
    vsdx::model::Master {
        id,
        name_u: Some("Container box".into()),
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: root_sheet,
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    }
}

/// #196: first-edit materialization seeds from the CHAIN (instance
/// sheet → master root), not the either/or `effective_sheet`. An
/// instance that carries LOCAL sections (the real Visio-authored
/// situation — Geometry/Character snapshots) but no User section
/// used to materialize an EMPTY section: the sibling rows, their
/// Prompt cells, and the STR unit were lost. Visio's own
/// materialized rows carry the inherited cells.
#[test]
fn set_row_cell_materializes_section_seeded_from_master_root() {
    let mut ed = Editor::new_blank();
    ed.doc.masters.push(container_master(901));
    let page = ed.doc.pages[0].id;
    // The instance has a local Geometry section — enough to make
    // effective_sheet stop at it (#196's precondition).
    let mut sheet = vsdx::model::Sheet::default();
    sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Geometry".into(),
            ix: 0,
            ..vsdx::model::Section::default()
        }));
    let sid = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: vsdx::model::Shape {
            id: sid,
            master: Some(901),
            sheet,
            ..Default::default()
        },
    })
    .unwrap();

    // First edit of the master-root row (the member-highlight toggle).
    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape { page, shape: sid },
        "User",
        0,
        dc_core::commands::RowSel::Named("msvSDContainerNoHighlight".into()),
        "Value",
        vsdx::model::Cell::value("1"),
    ))
    .unwrap();

    // The materialized section is seeded with the FULL master root
    // section: both rows, the Prompt cells, the STR unit.
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid).unwrap();
    let user = sh
        .sheet
        .section("User", 0)
        .expect("User section materialized");
    assert_eq!(user.rows.len(), 2, "sibling rows seeded, not dropped");
    let row = user
        .named_row("msvSDContainerNoHighlight")
        .expect("target row present");
    assert_eq!(
        row.cell("Value").and_then(|c| c.v.clone()).as_deref(),
        Some("1"),
        "the written cell lands"
    );
    assert!(
        row.cell("Prompt").is_some(),
        "#196: the inherited Prompt cell is seeded"
    );
    let sibling = user.named_row("msvStructureType").unwrap();
    assert_eq!(
        sibling.cell("Value").and_then(|c| c.v.clone()).as_deref(),
        Some("Container")
    );
    assert_eq!(
        sibling.cell("Value").and_then(|c| c.u.clone()).as_deref(),
        Some("STR"),
        "#196: the inherited unit attribute survives"
    );

    // Undo removes the materialized section again.
    ed.undo().unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid).unwrap();
    assert!(sh.sheet.section("User", 0).is_none());
}

/// #196 review (the #239 batch): the Hyperlink dialog's REPLACE flow
/// removes the local row and rewrites the fields — and the removal
/// path's re-materialization now seeds from the master root (#196),
/// so a field the draft CLEARED must be written as an explicit empty
/// value or the master's cell resurrects. Pins the composition: the
/// cleared cells land empty, not "S"/"D".
#[test]
fn hyperlink_replace_does_not_resurrect_master_cleared_fields() {
    let mut ed = Editor::new_blank();
    // A master whose root carries a full hyperlink row.
    let mut root_sheet = vsdx::model::Sheet::default();
    root_sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Hyperlink".into(),
            ix: 0,
            rows: vec![vsdx::model::Row {
                ix: 0,
                cells: vec![
                    ("Address".into(), vsdx::model::Cell::value("https://master")),
                    ("SubAddress".into(), vsdx::model::Cell::value("S")),
                    ("Description".into(), vsdx::model::Cell::value("D")),
                ],
                ..vsdx::model::Row::default()
            }],
            ..vsdx::model::Section::default()
        }));
    ed.doc.masters.push(vsdx::model::Master {
        id: 903,
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: root_sheet,
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    // The instance's local override row, SubAddress already cleared.
    let mut sheet = vsdx::model::Sheet::default();
    sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Hyperlink".into(),
            ix: 0,
            rows: vec![vsdx::model::Row {
                ix: 0,
                cells: vec![
                    ("Address".into(), vsdx::model::Cell::value("https://local")),
                    ("SubAddress".into(), vsdx::model::Cell::value("")),
                ],
                ..vsdx::model::Row::default()
            }],
            ..vsdx::model::Section::default()
        }));
    let page = ed.doc.pages[0].id;
    let sid = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: vsdx::model::Shape {
            id: sid,
            master: Some(903),
            sheet,
            ..Default::default()
        },
    })
    .unwrap();
    let scope = dc_core::Scope::Shape { page, shape: sid };

    // The dialog's replace flow: remove the local row, then write
    // EVERY field — cleared ones as explicit empties.
    ed.apply(dc_core::Macro::new(
        "edit hyperlink",
        vec![
            Box::new(dc_core::commands::RemoveSectionRow::new(
                scope.clone(),
                "Hyperlink",
                0,
                dc_core::commands::RowSel::Ix(0),
            )),
            Box::new(dc_core::SetRowCell::new(
                scope.clone(),
                "Hyperlink",
                0,
                dc_core::commands::RowSel::Ix(0),
                "Address",
                vsdx::model::Cell::value("https://local2"),
            )),
            Box::new(dc_core::SetRowCell::new(
                scope.clone(),
                "Hyperlink",
                0,
                dc_core::commands::RowSel::Ix(0),
                "SubAddress",
                vsdx::model::Cell::value(""),
            )),
            Box::new(dc_core::SetRowCell::new(
                scope,
                "Hyperlink",
                0,
                dc_core::commands::RowSel::Ix(0),
                "Description",
                vsdx::model::Cell::value(""),
            )),
        ],
    ))
    .unwrap();

    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid).unwrap();
    let row = sh
        .sheet
        .section("Hyperlink", 0)
        .and_then(|s| s.row_by_ix(0))
        .expect("row replaced");
    let v = |n: &str| row.cell(n).and_then(|c| c.v.clone());
    assert_eq!(v("Address").as_deref(), Some("https://local2"));
    assert_eq!(
        v("SubAddress").as_deref(),
        Some(""),
        "the cleared field stays empty — the master's 'S' must not resurrect"
    );
    assert_eq!(
        v("Description").as_deref(),
        Some(""),
        "the cleared field stays empty — the master's 'D' must not resurrect"
    );
}

/// #196, row-level seed: the instance HAS a local User section but
/// not the target row (the row still lives on the master root) — the
/// materialized row is seeded from the master root's row, not created
/// empty. The section-level shadowing (effective_sheet stops at the
/// instance sheet) used to hide the master's row entirely.
#[test]
fn set_row_cell_materializes_row_seeded_from_master_root() {
    let mut ed = Editor::new_blank();
    ed.doc.masters.push(container_master(902));
    let page = ed.doc.pages[0].id;
    // Local User section with a DIFFERENT row only.
    let mut sheet = vsdx::model::Sheet::default();
    sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "User".into(),
            ix: 0,
            rows: vec![vsdx::model::Row {
                n: Some("msvStructureType".into()),
                cells: vec![(
                    "Value".into(),
                    vsdx::model::Cell {
                        v: Some("Group".into()),
                        u: Some("STR".into()),
                        ..vsdx::model::Cell::default()
                    },
                )],
                ..vsdx::model::Row::default()
            }],
            ..vsdx::model::Section::default()
        }));
    let sid = dc_core::commands::next_shape_id(&ed.doc, page);
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: vsdx::model::Shape {
            id: sid,
            master: Some(902),
            sheet,
            ..Default::default()
        },
    })
    .unwrap();

    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape { page, shape: sid },
        "User",
        0,
        dc_core::commands::RowSel::Named("msvSDContainerNoHighlight".into()),
        "Value",
        vsdx::model::Cell::value("1"),
    ))
    .unwrap();

    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid).unwrap();
    let user = sh.sheet.section("User", 0).expect("local User section");
    assert_eq!(user.rows.len(), 2, "only the target row was added");
    let row = user
        .named_row("msvSDContainerNoHighlight")
        .expect("row materialized");
    assert_eq!(
        row.cell("Value").and_then(|c| c.v.clone()).as_deref(),
        Some("1"),
        "the written cell lands"
    );
    assert!(
        row.cell("Prompt").is_some(),
        "#196: the master root's Prompt cell seeds the materialized row"
    );

    // Undo removes just the materialized row; the pre-existing local
    // row and section stay.
    ed.undo().unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid).unwrap();
    let user = sh.sheet.section("User", 0).expect("local section kept");
    assert!(user.named_row("msvSDContainerNoHighlight").is_none());
    assert!(user.named_row("msvStructureType").is_some());
}

/// CodeRabbit round 6: an UNNAMED numeric row keeps its inherited
/// seed. A numeric address resolves in the requested section and
/// reconciles aliases by NAME — but Geometry/Character rows carry
/// none, and discarding the resolved row when it had no name
/// materialized an EMPTY row for them: an edit of one cell of a
/// master-only geometry row lost every other inherited cell (the
/// row type included).
#[test]
fn an_unnamed_numeric_row_keeps_its_inherited_seed() {
    let geo = |ix: i64, t: &str, x: &str, y: &str| vsdx::model::Row {
        t: Some(t.into()),
        ix,
        cells: vec![
            ("X".to_string(), vsdx::model::Cell::value(x)),
            ("Y".to_string(), vsdx::model::Cell::value(y)),
        ],
        ..vsdx::model::Row::default()
    };
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let sid = dc_core::commands::next_shape_id(&ed.doc, page);
    // The instance: a local Geometry section holding rows IX 0 and 1.
    let mut sheet = vsdx::model::Sheet::default();
    sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Geometry".into(),
            ix: 0,
            rows: vec![geo(0, "MoveTo", "0", "0"), geo(1, "LineTo", "1", "1")],
            ..vsdx::model::Section::default()
        }));
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: vsdx::model::Shape {
            id: sid,
            master: Some(907),
            sheet,
            ..Default::default()
        },
    })
    .unwrap();
    // The master root's Geometry carries two more rows; IX 3 is the
    // edit's target, IX 2 must not materialize.
    let mut msheet = vsdx::model::Sheet::default();
    msheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Geometry".into(),
            ix: 0,
            rows: vec![
                geo(0, "MoveTo", "0", "0"),
                geo(1, "LineTo", "1", "1"),
                geo(2, "LineTo", "2", "1"),
                geo(3, "LineTo", "2", "2"),
            ],
            ..vsdx::model::Section::default()
        }));
    ed.doc.masters.push(vsdx::model::Master {
        id: 907,
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: msheet,
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    // Edit ONE cell of the master-only row IX 3, numerically.
    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape { page, shape: sid },
        "Geometry",
        0,
        dc_core::commands::RowSel::Ix(3),
        "X",
        vsdx::model::Cell::value("9"),
    ))
    .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid).unwrap();
    let section = sh.sheet.section("Geometry", 0).expect("local section");
    let row = section
        .row_by_ix(3)
        .expect("the addressed row materialized");
    assert_eq!(
        row.t.as_deref(),
        Some("LineTo"),
        "the row TYPE seeds from the master"
    );
    assert_eq!(
        row.cell("X").and_then(|c| c.v.clone()).as_deref(),
        Some("9"),
        "the edit wrote its cell"
    );
    assert_eq!(
        row.cell("Y").and_then(|c| c.v.clone()).as_deref(),
        Some("2"),
        "the untouched cell keeps its inherited value"
    );
    assert!(
        section.row_by_ix(2).is_none(),
        "only the addressed row materialized"
    );
}

/// CodeRabbit round 6: a numeric edit's INSERTED seed lands at the
/// requested IX in both forms — the typed `ix` and the serialized
/// `IX` attribute. Aliases reconcile by NAME, so the seed can be a
/// same-named local row of the other spelling sitting at ANOTHER row
/// IX; insertion set only `row.ix` and left the seed's own `IX`
/// attribute verbatim, so the saved row reopened at the seed's IX and
/// the requested address had silently moved. The seed's name and
/// metadata are preserved.
#[test]
fn an_inserted_numeric_seed_lands_at_the_requested_ix_in_both_forms() {
    let row = |n: &str, attrs: &[(&str, &str)], value: &str, r#type: &str| vsdx::model::Row {
        n: Some(n.into()),
        attrs: attrs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        cells: vec![
            ("Value".to_string(), vsdx::model::Cell::value(value)),
            ("Type".to_string(), vsdx::model::Cell::value(r#type)),
        ],
        ..vsdx::model::Row::default()
    };
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let sid = dc_core::commands::next_shape_id(&ed.doc, page);
    // The instance: a local canonical section (unrelated row, so no
    // materialization — the edit INSERTS) beside legacy rows A and B:
    // A parsed with an explicit IX, B the usual named form with none.
    let mut sheet = vsdx::model::Sheet::default();
    sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Property".into(),
            ix: 0,
            rows: vec![row("Z", &[("N", "Z")], "z", "0")],
            ..vsdx::model::Section::default()
        }));
    let mut legacy_a = row("A", &[("IX", "1"), ("N", "A")], "local-a", "1");
    legacy_a.ix = 1;
    sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Prop".into(),
            ix: 0,
            rows: vec![legacy_a, row("B", &[("N", "B")], "local-b", "2")],
            ..vsdx::model::Section::default()
        }));
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: vsdx::model::Shape {
            id: sid,
            master: Some(909),
            sheet,
            ..Default::default()
        },
    })
    .unwrap();
    // The master's canonical rows: A at row IX 7, B at row IX 8.
    let mut master_a = row("A", &[("IX", "7"), ("N", "A")], "master-a", "4");
    master_a.ix = 7;
    let mut master_b = row("B", &[("IX", "8"), ("N", "B")], "master-b", "4");
    master_b.ix = 8;
    let mut msheet = vsdx::model::Sheet::default();
    msheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Property".into(),
            ix: 0,
            rows: vec![master_a, master_b],
            ..vsdx::model::Section::default()
        }));
    ed.doc.masters.push(vsdx::model::Master {
        id: 909,
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: msheet,
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    for (ix, value) in [(7, "edited-a"), (8, "edited-b")] {
        ed.apply(dc_core::SetRowCell::new(
            dc_core::Scope::Shape { page, shape: sid },
            "Property",
            0,
            dc_core::commands::RowSel::Ix(ix),
            "Value",
            vsdx::model::Cell::value(value),
        ))
        .unwrap();
    }
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid).unwrap();
    let section = sh.sheet.section("Property", 0).expect("local section");
    for (ix, name, value, r#type) in [(7, "A", "edited-a", "1"), (8, "B", "edited-b", "2")] {
        let inserted = section
            .row_by_ix(ix)
            .unwrap_or_else(|| panic!("row {name} at IX {ix}"));
        assert_eq!(inserted.n.as_deref(), Some(name), "the seed's name");
        assert_eq!(
            inserted.attrs.iter().find(|(k, _)| k == "IX"),
            Some(&("IX".to_string(), ix.to_string())),
            "the serialized IX agrees with the typed one ({name})"
        );
        assert!(
            inserted.attrs.iter().any(|(k, v)| k == "N" && v == name),
            "the seed's N attribute is preserved ({name})"
        );
        assert_eq!(
            inserted.cell("Value").and_then(|c| c.v.clone()).as_deref(),
            Some(value),
            "the edit wrote ({name})"
        );
        assert_eq!(
            inserted.cell("Type").and_then(|c| c.v.clone()).as_deref(),
            Some(r#type),
            "the SEED's metadata is preserved — the local override's ({name})"
        );
        assert_eq!(
            section
                .rows
                .iter()
                .filter(|r| r.n.as_deref() == Some(name))
                .count(),
            1,
            "one row per name ({name})"
        );
    }
    // End to end: the saved rows reopen at the IX the edit requested.
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("numeric-seed-ix.vsdx");
    ed.save_as(&out).unwrap();
    let re = vsdx::parse::parse(&out).unwrap();
    let reopened = vsdx::model::find_shape_by_id(&re.pages[0].shapes, sid).unwrap();
    let section = reopened
        .sheet
        .section("Property", 0)
        .expect("reopened section");
    assert_eq!(
        section
            .row_by_ix(7)
            .and_then(|r| r.cell("Value"))
            .and_then(|c| c.v.clone())
            .as_deref(),
        Some("edited-a"),
        "A reopens at IX 7"
    );
    assert_eq!(
        section
            .row_by_ix(8)
            .and_then(|r| r.cell("Value"))
            .and_then(|c| c.v.clone())
            .as_deref(),
        Some("edited-b"),
        "B reopens at IX 8"
    );
}

/// A Macro whose child fails must leave the document untouched.
#[derive(Debug)]
struct Failing;

impl dc_core::Command for Failing {
    fn label(&self) -> String {
        "always fails".into()
    }
    fn apply(&mut self, _doc: &mut Document) -> anyhow::Result<()> {
        anyhow::bail!("boom")
    }
    fn undo(&mut self, _doc: &mut Document) -> anyhow::Result<()> {
        Ok(())
    }
}

#[test]
fn macro_rolls_back_applied_children_on_failure() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let a = dc_core::commands::next_shape_id(&ed.doc, page);
    let sa = vsdx::model::Shape {
        id: a,
        ..Default::default()
    };
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: sa,
    })
    .unwrap();

    let sb = vsdx::model::Shape {
        id: a + 1,
        ..Default::default()
    };
    let cmds: Vec<Box<dyn dc_core::Command>> = vec![
        Box::new(dc_core::RemoveShape::new(page, a)),
        Box::new(dc_core::AddShape {
            page,
            parent: None,
            shape: sb,
        }),
        Box::new(Failing),
    ];
    let undo_depth_before = ed.history.undo_labels().len();
    let result = ed.apply(dc_core::Macro::new("doomed", cmds));
    assert!(result.is_err(), "macro propagates the child error");

    // The removal rolled back: the original shape is back, nothing
    // half-applied remains, and no undo entry was pushed.
    let shapes = &ed.doc.pages.iter().find(|p| p.id == page).unwrap().shapes;
    assert_eq!(shapes.len(), 1, "rolled back to the single original shape");
    assert_eq!(shapes[0].id, a);
    assert_eq!(
        ed.history.undo_labels().len(),
        undo_depth_before,
        "failed macro left no undo entry"
    );
}

// ---------------------------------------------------------------------------
// ShapeSheet Actions execution (GitHub #25)
// ---------------------------------------------------------------------------

#[test]
fn shape_action_setf_chain_applies_and_one_undo_rolls_it_back() {
    use dc_core::commands::shape_action_commands;
    use std::collections::HashMap;

    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let mut env = HashMap::new();
    env.insert("User.Style".to_string(), 0.0);
    let cmds = shape_action_commands(
        Scope::Shape { page: 0, shape: 1 },
        "SETF(GetRef(User.Style),1)&SETF(GetRef(Para.HorzAlign),1)&SETF(GetRef(VerticalAlign),1)",
        &env,
    )
    .unwrap();
    assert_eq!(cmds.len(), 3);
    ed.apply(dc_core::Macro::new("run shape action", cmds))
        .unwrap();

    // All three writes land on the INSTANCE sheet (row 1's shape).
    let sh = &ed.doc.pages[0].shapes[0];
    let user = sh
        .sheet
        .sections_named("User")
        .iter()
        .find_map(|s| s.named_row("Style"))
        .expect("User.Style materialized");
    assert_eq!(
        user.cell("Value").and_then(|c| c.v.clone()).as_deref(),
        Some("1")
    );
    let para = sh
        .sheet
        .sections_named("Paragraph")
        .iter()
        .find_map(|s| s.row_by_ix(0))
        .expect("Paragraph row materialized");
    assert_eq!(
        para.cell("HorzAlign").and_then(|c| c.v.clone()).as_deref(),
        Some("1")
    );
    assert_eq!(
        sh.sheet
            .cell("VerticalAlign")
            .and_then(|c| c.v.clone())
            .as_deref(),
        Some("1")
    );

    // One undo rolls the whole chain back (materialized rows removed).
    ed.undo().unwrap();
    let sh = &ed.doc.pages[0].shapes[0];
    assert!(sh
        .sheet
        .sections_named("User")
        .iter()
        .find_map(|s| s.named_row("Style"))
        .is_none());
}

#[test]
fn shape_action_values_expressions_strings_and_row_cell_suffixes() {
    use dc_core::commands::shape_action_commands;
    use std::collections::HashMap;

    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    // Chained values may be expressions.
    let mut env = HashMap::new();
    env.insert("User.N".to_string(), 3.0);
    let cmds = shape_action_commands(
        Scope::Shape { page: 0, shape: 1 },
        "SETF(GetRef(User.Style),User.N+1)",
        &env,
    )
    .unwrap();
    ed.apply(dc_core::Macro::new("expr", cmds)).unwrap();
    let sh = &ed.doc.pages[0].shapes[0];
    let user = sh
        .sheet
        .sections_named("User")
        .iter()
        .find_map(|s| s.named_row("Style"))
        .unwrap();
    assert_eq!(
        user.cell("Value").and_then(|c| c.v.clone()).as_deref(),
        Some("4")
    );
    ed.undo().unwrap();
    // A quoted string value is stored unquoted.
    let cmds = shape_action_commands(
        Scope::Shape { page: 0, shape: 1 },
        "SETF(GetRef(User.Style),\"Hello\")",
        &HashMap::new(),
    )
    .unwrap();
    ed.apply(dc_core::Macro::new("str", cmds)).unwrap();
    let sh = &ed.doc.pages[0].shapes[0];
    let user = sh
        .sheet
        .sections_named("User")
        .iter()
        .find_map(|s| s.named_row("Style"))
        .unwrap();
    assert_eq!(
        user.cell("Value").and_then(|c| c.v.clone()).as_deref(),
        Some("Hello"),
        "quoted string value stored unquoted"
    );
    ed.undo().unwrap();
    // A trailing cell suffix targets the row's named cell (not a row
    // literally named "Style.Prompt").
    let cmds = shape_action_commands(
        Scope::Shape { page: 0, shape: 1 },
        "SETF(GetRef(User.Style.Prompt),\"hint\")",
        &HashMap::new(),
    )
    .unwrap();
    ed.apply(dc_core::Macro::new("prompt", cmds)).unwrap();
    let sh = &ed.doc.pages[0].shapes[0];
    let user = sh
        .sheet
        .sections_named("User")
        .iter()
        .find_map(|s| s.named_row("Style"))
        .unwrap();
    assert_eq!(
        user.cell("Prompt").and_then(|c| c.v.clone()).as_deref(),
        Some("hint"),
        "Row.Cell suffix writes the row's named cell"
    );
}

#[test]
fn shape_action_unsupported_targets_defer_instead_of_writing() {
    use dc_core::commands::shape_action_commands;
    use std::collections::HashMap;

    let (_ed, _tmp) = open_fixture();
    let mut env = HashMap::new();
    env.insert("User.N".to_string(), 3.0);
    // RUNADDON is not a SETF chain: defer (Err).
    assert!(shape_action_commands(
        Scope::Shape { page: 0, shape: 1 },
        "RUNADDON(\"mystery\")",
        &env
    )
    .is_err());
    // A value that cannot be evaluated defers instead of persisting
    // formula text in the cell's V.
    assert!(shape_action_commands(
        Scope::Shape { page: 0, shape: 1 },
        "SETF(GetRef(User.Style),Width*2)",
        &HashMap::new(),
    )
    .is_err());
    // Unmapped dotted or sheet-qualified targets defer instead of
    // writing a bogus cell name.
    for bad in [
        "SETF(GetRef(Actions.Menu),\"x\")",
        "SETF(GetRef(ThePage!PageWidth),1)",
        "SETF(GetRef(User.A.B.C),1)",
    ] {
        assert!(
            shape_action_commands(Scope::Shape { page: 0, shape: 1 }, bad, &env).is_err(),
            "{bad} defers"
        );
    }
    // No Formula / empty: display-only, no commands.
    assert!(
        shape_action_commands(Scope::Shape { page: 0, shape: 1 }, "No Formula", &env)
            .unwrap()
            .is_empty()
    );
}

// ---------------------------------------------------------------------------
// Group / Ungroup (GitHub #26)
// ---------------------------------------------------------------------------

#[test]
fn group_and_ungroup_round_trip_with_undo() {
    use dc_core::commands::{GroupShapes, UngroupShape};

    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    // A second top-level shape to group with.
    let mut second = ed.doc.pages[0].shapes[0].clone();
    second.id = 5;
    second.sheet.set_cell("PinX", vsdx::model::Cell::value("6"));
    second.sheet.set_cell("PinY", vsdx::model::Cell::value("6"));
    ed.doc.pages[0].shapes.push(second);
    // The fixture page also carries shape 2 (a master instance) which
    // stays outside the group.
    let before = ed.doc.pages[0].shapes.len();
    assert_eq!(before, 3);

    // Shape 1 sits at PinX 4.25/PinY 5.5, W2 H1, LocPin (1, 0.5) →
    // rect (3.25, 5)-(5.25, 6). Shape 5 at (6,6) same size → (5, 5.5)-
    // (7, 6.5). Union: (3.25, 5)-(7, 6.5) → group Pin (3.25, 5),
    // W 3.75, H 1.5.
    ed.apply(GroupShapes::new(0, vec![5, 1])).unwrap();
    assert_eq!(
        ed.doc.pages[0].shapes.len(),
        2,
        "group + the ungrouped shape 2"
    );
    let g = &ed.doc.pages[0].shapes[0];
    assert_eq!(g.type_.as_deref(), Some("Group"));
    assert_eq!(g.sub_shapes.len(), 2);
    let n = |s: &vsdx::model::Sheet, k: &str| s.cell(k).and_then(|c| c.numeric()).unwrap_or(0.0);
    assert!((n(&g.sheet, "PinX") - 3.25).abs() < 1e-9);
    assert!((n(&g.sheet, "PinY") - 5.0).abs() < 1e-9);
    assert!((n(&g.sheet, "Width") - 3.75).abs() < 1e-9);
    assert!((n(&g.sheet, "Height") - 1.5).abs() < 1e-9);
    // Members in the group frame: shape 1 (4.25, 5.5) → (1, 0.5);
    // shape 5 (6, 6) → (2.75, 1).
    let m1 = g.sub_shapes.iter().find(|s| s.id == 1).unwrap();
    assert!((n(&m1.sheet, "PinX") - 1.0).abs() < 1e-9);
    assert!((n(&m1.sheet, "PinY") - 0.5).abs() < 1e-9);
    let m5 = g.sub_shapes.iter().find(|s| s.id == 5).unwrap();
    assert!((n(&m5.sheet, "PinX") - 2.75).abs() < 1e-9);
    assert!((n(&m5.sheet, "PinY") - 1.0).abs() < 1e-9);

    // Ungroup promotes with absolute Pins at the group's z-position.
    let gid = g.id;
    ed.apply(UngroupShape::new(0, gid)).unwrap();
    assert_eq!(ed.doc.pages[0].shapes.len(), 3);
    let s1 = ed.doc.pages[0].shapes.iter().find(|s| s.id == 1).unwrap();
    assert!((n(&s1.sheet, "PinX") - 4.25).abs() < 1e-9);
    assert!((n(&s1.sheet, "PinY") - 5.5).abs() < 1e-9);
    // Undo both directions.
    ed.undo().unwrap(); // undo ungroup → group back
    assert_eq!(ed.doc.pages[0].shapes.len(), 2);
    ed.undo().unwrap(); // undo group → original three, original order
    assert_eq!(ed.doc.pages[0].shapes.len(), 3);
    assert_eq!(ed.doc.pages[0].shapes[0].id, 1);
    let s1 = &ed.doc.pages[0].shapes[0];
    assert!((n(&s1.sheet, "PinX") - 4.25).abs() < 1e-9);

    // Save → reparse keeps the nested <Shapes> tree.
    ed.apply(GroupShapes::new(0, vec![1, 5])).unwrap();
    let out = _tmp.path().join("grouped.vsdx");
    ed.save_as(&out).unwrap();
    let re = vsdx::parse::parse(&out).unwrap();
    let g = &re.pages[0].shapes[0];
    assert_eq!(g.type_.as_deref(), Some("Group"));
    assert_eq!(g.sub_shapes.len(), 2, "nested tree survives save/reload");
}

/// A 1D member's endpoints are parent-frame points: grouping offsets
/// them into the group frame, ungroup maps them back through the
/// group's live Xform (a moved group moves them with it), and a
/// formula-driven endpoint refuses the grouping.
/// Append a 1D line (id 7) to page 0: endpoints (2, 5.25)→(6, 6.75)
/// with consistent derived Xform cells (Width/Angle/Pin/LocPin), the
/// way placement writes them. Returns its screen width.
fn push_1d_line(ed: &mut Editor) -> f64 {
    let w = (4.0f64).hypot(1.5);
    let mut line = ed.doc.pages[0].shapes[0].clone();
    line.id = 7;
    let cells: &[(&str, String)] = &[
        ("BeginX", "2".into()),
        ("BeginY", "5.25".into()),
        ("EndX", "6".into()),
        ("EndY", "6.75".into()),
        ("Width", format!("{w}")),
        ("Height", "0".into()),
        ("Angle", format!("{}", 1.5f64.atan2(4.0))),
        ("PinX", "4".into()),
        ("PinY", "6".into()),
        ("LocPinX", format!("{}", w / 2.0)),
        ("LocPinY", "0".into()),
    ];
    for (n, v) in cells {
        line.sheet.set_cell(n, vsdx::model::Cell::value(v.clone()));
    }
    ed.doc.pages[0].shapes.push(line);
    w
}

fn sheet_num(s: &vsdx::model::Shape, k: &str) -> f64 {
    s.sheet
        .cell(k)
        .and_then(|c| c.numeric())
        .unwrap_or(f64::NAN)
}

#[test]
fn group_converts_1d_endpoints_to_the_group_frame_and_back() {
    use dc_core::commands::{GroupShapes, UngroupShape};

    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let w = push_1d_line(&mut ed);

    // Union bbox with shape 1's rect (3.25, 5)-(5.25, 6): the line's
    // rect runs (4 − w/2, 6)-(4 + w/2, 6) → x0 = 4 − w/2, y0 = 5.
    let x0 = 4.0 - w / 2.0;
    ed.apply(GroupShapes::new(0, vec![1, 7])).unwrap();
    let g = ed.doc.pages[0]
        .shapes
        .iter()
        .find(|s| s.sub_shapes.len() == 2)
        .unwrap();
    let gid = g.id;
    let line = g.sub_shapes.iter().find(|s| s.id == 7).unwrap();
    for (cell, page_val) in [
        ("BeginX", 2.0),
        ("BeginY", 5.25),
        ("EndX", 6.0),
        ("EndY", 6.75),
    ] {
        let off = if cell.ends_with('X') { x0 } else { 5.0 };
        assert!(
            (sheet_num(line, cell) - (page_val - off)).abs() < 1e-9,
            "{cell} converted to the group frame: {} vs {}",
            sheet_num(line, cell),
            page_val - off
        );
    }

    // Ungroup (group unmoved): endpoints return to page values.
    ed.apply(UngroupShape::new(0, gid)).unwrap();
    let line = ed.doc.pages[0].shapes.iter().find(|s| s.id == 7).unwrap();
    for (cell, page_val) in [
        ("BeginX", 2.0),
        ("BeginY", 5.25),
        ("EndX", 6.0),
        ("EndY", 6.75),
    ] {
        assert!(
            (sheet_num(line, cell) - page_val).abs() < 1e-9,
            "{cell} restored"
        );
    }
}

#[test]
fn ungroup_restores_endpoints_moved_with_the_group() {
    use dc_core::commands::{GroupShapes, SetCell, UngroupShape};

    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    push_1d_line(&mut ed);
    ed.apply(GroupShapes::new(0, vec![1, 7])).unwrap();
    let g = ed.doc.pages[0]
        .shapes
        .iter()
        .find(|s| s.sub_shapes.len() == 2)
        .unwrap();
    let gid = g.id;
    let (gpx, gpy) = (sheet_num(g, "PinX"), sheet_num(g, "PinY"));
    // Move the group through the command layer, not by poking its sheet.
    ed.apply(SetCell::new(
        Scope::Shape {
            page: 0,
            shape: gid,
        },
        "PinX",
        vsdx::model::Cell::value(format!("{}", gpx + 2.0)),
    ))
    .unwrap();
    ed.apply(SetCell::new(
        Scope::Shape {
            page: 0,
            shape: gid,
        },
        "PinY",
        vsdx::model::Cell::value(format!("{}", gpy + 1.0)),
    ))
    .unwrap();
    ed.apply(UngroupShape::new(0, gid)).unwrap();
    let line = ed.doc.pages[0].shapes.iter().find(|s| s.id == 7).unwrap();
    for (cell, moved_val) in [
        ("BeginX", 4.0),
        ("BeginY", 6.25),
        ("EndX", 8.0),
        ("EndY", 7.75),
    ] {
        assert!(
            (sheet_num(line, cell) - moved_val).abs() < 1e-9,
            "{cell} followed the moved group: {} vs {moved_val}",
            sheet_num(line, cell)
        );
    }
}

#[test]
fn ungroup_composes_a_rotated_group_angle_into_members() {
    use dc_core::commands::{GroupShapes, SetCell, UngroupShape};

    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    push_1d_line(&mut ed);
    // A rotated group composes its Angle into the members: positions
    // orbit around the group's pin AND orientations rotate with it.
    ed.apply(GroupShapes::new(0, vec![1, 7])).unwrap();
    let g = ed.doc.pages[0]
        .shapes
        .iter_mut()
        .find(|s| s.sub_shapes.len() == 2)
        .unwrap();
    let gid = g.id;
    let (gpx, gpy, glx, gly) = (
        sheet_num(g, "PinX"),
        sheet_num(g, "PinY"),
        sheet_num(g, "LocPinX"),
        sheet_num(g, "LocPinY"),
    );
    // Member-local values BEFORE the rotation lands (they were
    // converted into the group frame by grouping).
    let m7 = g.sub_shapes.iter().find(|s| s.id == 7).unwrap();
    let (b_local, begin_y_local) = (sheet_num(m7, "BeginX"), sheet_num(m7, "BeginY"));
    ed.apply(SetCell::new(
        Scope::Shape {
            page: 0,
            shape: gid,
        },
        "Angle",
        vsdx::model::Cell::value(format!("{}", std::f64::consts::FRAC_PI_2)),
    ))
    .unwrap();
    ed.apply(UngroupShape::new(0, gid)).unwrap();
    let line = ed.doc.pages[0].shapes.iter().find(|s| s.id == 7).unwrap();
    let rect = ed.doc.pages[0].shapes.iter().find(|s| s.id == 1).unwrap();
    // R(90°): page = Pin + R·(p − LocPin), (dx,dy) → (−dy,dx).
    assert!(
        (sheet_num(line, "BeginX") - (gpx - (begin_y_local - gly))).abs() < 1e-9,
        "BeginX rotated with the group"
    );
    assert!(
        (sheet_num(line, "BeginY") - (gpy + (b_local - glx))).abs() < 1e-9,
        "BeginY rotated with the group"
    );
    let line_ang0 = 1.5f64.atan2(4.0);
    assert!(
        (sheet_num(line, "Angle") - (line_ang0 + std::f64::consts::FRAC_PI_2)).abs() < 1e-9,
        "line Angle composes group + own: {} vs {}",
        sheet_num(line, "Angle"),
        line_ang0 + std::f64::consts::FRAC_PI_2
    );
    assert!((sheet_num(rect, "Angle") - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
}

#[test]
fn grouping_refuses_a_formula_driven_endpoint_without_mutating() {
    use dc_core::commands::GroupShapes;

    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    push_1d_line(&mut ed);
    // A formula-driven endpoint cannot be offset: grouping refuses and
    // the document is untouched.
    let line = ed.doc.pages[0]
        .shapes
        .iter_mut()
        .find(|s| s.id == 7)
        .unwrap();
    let mut f_cell = vsdx::model::Cell::value("2");
    f_cell.f = Some("Width*0.5".into());
    line.sheet.set_cell("BeginX", f_cell);
    let before = ed.doc.pages[0].shapes.len();
    let err = ed.apply(GroupShapes::new(0, vec![1, 7]));
    assert!(err.is_err(), "formula endpoint refuses grouping");
    assert_eq!(
        ed.doc.pages[0].shapes.len(),
        before,
        "refused grouping mutated nothing"
    );
}

// ---------------------------------------------------------------------------
// Containers (GitHub #27)
// ---------------------------------------------------------------------------

#[test]
fn add_container_records_membership_and_survives_reload() {
    use dc_core::commands::{add_container, next_shape_id};

    let (ed, tmp) = open_fixture();
    let mut ed = ed;
    let id = next_shape_id(&ed.doc, 0);
    // Wrap shapes 1 and 2 (fixture rect at (3.25,5)-(5.25,6) and the
    // master instance around (2,2)) with a rect of our own.
    ed.apply(add_container(
        0,
        id,
        &[1, 2],
        (1.0, 1.0, 6.0, 6.0),
        "Legend",
    ))
    .unwrap();

    // Container at the BACK of the z-order, members still top-level.
    assert_eq!(ed.doc.pages[0].shapes[0].id, id);
    assert_eq!(ed.doc.pages[0].shapes.len(), 3);
    let member_row = |ed: &dc_core::Editor, sid: i64| {
        ed.doc.pages[0]
            .shapes
            .iter()
            .find(|s| s.id == sid)
            .unwrap()
            .sheet
            .sections_named("User")
            .iter()
            .find_map(|sec| sec.named_row("msvSDContainerShape"))
            .and_then(|r| r.cell("Value"))
            .and_then(|c| c.v.clone())
    };
    assert_eq!(member_row(&ed, 1).as_deref(), Some(id.to_string().as_str()));
    assert_eq!(member_row(&ed, 2).as_deref(), Some(id.to_string().as_str()));

    // One undo removes container AND membership rows.
    ed.undo().unwrap();
    assert_eq!(ed.doc.pages[0].shapes.len(), 2);
    assert!(
        member_row(&ed, 1).is_none(),
        "membership row removed with the container"
    );

    // Re-apply, save, reparse: membership rides along.
    ed.redo().unwrap();
    let out = tmp.path().join("container.vsdx");
    ed.save_as(&out).unwrap();
    let re = vsdx::parse::parse(&out).unwrap();
    let c = &re.pages[0].shapes[0];
    assert_eq!(c.id, id);
    // #138 §2: the heading band carries the member count.
    assert_eq!(c.sheet.text.as_deref(), Some("Legend (2)"));
    let m = re.pages[0]
        .shapes
        .iter()
        .find(|s| s.id == 1)
        .unwrap()
        .sheet
        .sections_named("User")
        .iter()
        .find_map(|sec| sec.named_row("msvSDContainerShape"))
        .and_then(|r| r.cell("Value"))
        .and_then(|c| c.v.clone());
    assert_eq!(m.as_deref(), Some(id.to_string().as_str()));
}

// ---------------------------------------------------------------------------
// Hyperlink rows (GitHub #28)
// ---------------------------------------------------------------------------

#[test]
fn hyperlink_row_add_edit_remove_round_trip() {
    use dc_core::commands::{RemoveSectionRow, RowSel};
    use dc_core::{Macro, SetRowCell};

    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let scope = Scope::Shape { page: 0, shape: 1 };
    let row = |ix: i64, name: &str, v: &str| {
        SetRowCell::new(
            scope.clone(),
            "Hyperlink",
            0,
            RowSel::Ix(ix),
            name,
            vsdx::model::Cell::value(v.to_string()),
        )
    };
    ed.apply(Macro::new(
        "add hyperlink",
        vec![
            Box::new(row(0, "Address", "https://example.test/")),
            Box::new(row(0, "Description", "Docs")),
        ],
    ))
    .unwrap();
    let link = |ed: &dc_core::Editor| {
        ed.doc.pages[0].shapes[0]
            .sheet
            .sections_named("Hyperlink")
            .iter()
            .flat_map(|s| s.rows.iter())
            .map(|r| {
                (
                    r.cell("Address").and_then(|c| c.v.clone()),
                    r.cell("Description").and_then(|c| c.v.clone()),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        link(&ed),
        vec![(Some("https://example.test/".into()), Some("Docs".into()))]
    );
    // One undo removes the whole row materialization.
    ed.undo().unwrap();
    assert!(link(&ed).is_empty());
    ed.redo().unwrap();

    // RemoveSectionRow + undo.
    ed.apply(RemoveSectionRow::new(
        scope.clone(),
        "Hyperlink",
        0,
        RowSel::Ix(0),
    ))
    .unwrap();
    assert!(link(&ed).is_empty());
    ed.undo().unwrap();
    assert_eq!(link(&ed).len(), 1);
}

#[test]
fn remove_shape_touch_targets_the_removed_shape_not_its_successor() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let shape = |id: i64, ty: &str| {
        let mut s = Shape {
            id,
            type_: Some(ty.into()),
            ..Shape::default()
        };
        s.sheet.set_cell("PinX", Cell::value("1"));
        s
    };
    for (id, parent) in [(1, None), (2, None), (3, Some(2)), (4, None)] {
        ed.apply(AddShape {
            page,
            parent,
            shape: shape(id, if id == 2 { "Group" } else { "Shape" }),
        })
        .unwrap();
    }
    // page.shapes = [1, Group(2)[3], 4].
    //
    // Top-level removal from the MIDDLE: the touch is the removed
    // shape's own Membership. (The old classification ran the nested
    // walk, read the post-removal slot 0 — now the group — and
    // touched the group's Ink instead.)
    let (_, t) = ed.apply(RemoveShape::new(page, 1)).unwrap();
    assert_eq!(t.shapes.len(), 1, "one touched shape: {t:?}");
    assert_eq!(t.shapes[0].shape, 1, "the removed shape, not its successor");
    assert!(matches!(t.shapes[0].touch, dc_core::Touch::Membership));

    // Nested removal: the top-level ROOT's Ink (the whole subtree
    // layer re-rasters), not the member itself.
    let (_, t) = ed.apply(RemoveShape::new(page, 3)).unwrap();
    assert_eq!(t.shapes.len(), 1, "one touched shape: {t:?}");
    assert_eq!(t.shapes[0].shape, 2, "the member's top-level root");
    assert!(matches!(t.shapes[0].touch, dc_core::Touch::Ink));

    // Pre-apply (no captured path): nothing precise is known — the
    // whole page invalidates.
    let cmd = RemoveShape::new(page, 4);
    let t = <RemoveShape as dc_core::Command>::touched(&cmd, &ed.doc);
    assert_eq!(t.pages, vec![page]);
    assert!(t.shapes.is_empty());
}

// ---------------------------------------------------------------------------
// Place-from-stencil: ImportMaster + AddMasterInstance (#84)
// ---------------------------------------------------------------------------

/// A synthetic STENCIL master like one parsed from an open `.vssx`:
/// its ids, parts, and rIds belong to the stencil's own namespace and
/// deliberately collide with the document's (master 7, master1.xml,
/// rId1) — the import must re-key all of them. `BaseID` is the
/// cross-document identity Visio dedupes on.
fn stencil_master(base_id: &str, name: &str) -> vsdx::model::Master {
    use vsdx::model::*;
    let mut sheet = Sheet::default();
    for (n, v) in [("Width", "1"), ("Height", "1")] {
        sheet.set_cell(n, Cell::value(v));
    }
    let row = |t: &str, ix: i64, x: &str, y: &str| Row {
        t: Some(t.into()),
        ix,
        n: None,
        attrs: vec![("T".into(), t.into()), ("IX".into(), ix.to_string())],
        cells: vec![("X".into(), Cell::value(x)), ("Y".into(), Cell::value(y))],
    };
    sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        ix: 0,
        attrs: vec![("N".into(), "Geometry".into()), ("IX".into(), "0".into())],
        cells: vec![],
        rows: vec![
            row("MoveTo", 1, "0", "0"),
            row("LineTo", 2, "1", "0"),
            row("LineTo", 3, "1", "1"),
            row("LineTo", 4, "0", "1"),
        ],
    }));
    let mut m = Master {
        id: 7, // collides with the document's own master 7
        name_u: Some(name.into()),
        attrs: vec![
            ("ID".into(), "7".into()),
            ("NameU".into(), name.into()),
            ("Name".into(), name.into()),
            ("BaseID".into(), base_id.into()),
            ("MatchByName".into(), "1".into()),
        ],
        // The stencil's rId1 belongs to the stencil's rels; the import
        // must drop it (the writer assigns a fresh document rId).
        children: vec![IndexChild::Rel(vec![("r:id".into(), "rId1".into())])],
        shapes: vec![Shape {
            id: 1,
            type_: Some("Shape".into()),
            line_style: Some(0),
            fill_style: Some(0),
            text_style: Some(0),
            attrs: vec![
                ("ID".into(), "1".into()),
                ("Type".into(), "Shape".into()),
                ("LineStyle".into(), "0".into()),
                ("FillStyle".into(), "0".into()),
                ("TextStyle".into(), "0".into()),
            ],
            sheet,
            ..Shape::default()
        }],
        part: "visio/masters/master1.xml".into(), // collides too
        ..Master::default()
    };
    let _ = &mut m;
    m
}

// ---------------------------------------------------------------------------
// Part-name allocation under OPC name equivalence (#361)
// ---------------------------------------------------------------------------

/// Import one stencil master into `ed`'s page 0 and return the part
/// the import gave it.
fn imported_part(ed: &mut Editor) -> String {
    let src = stencil_master("{S1}", "Star");
    ed.apply(dc_core::place_master_from_stencil(
        &ed.doc,
        0,
        &src,
        (3.0, 3.0),
    ))
    .unwrap();
    ed.doc.masters.last().unwrap().part.clone()
}

#[test]
fn an_added_page_takes_no_name_a_stored_part_holds_under_opc_equivalence() {
    // OPC part names compare ASCII-case-insensitively: a stored
    // `PAGE2.XML` holds the name `page2.xml` does. The allocator
    // matched `page` and `.xml` case-sensitively, so it proposed
    // `page2.xml` for the new page — one OPC name for two parts —
    // and the save wrote the new page's bytes over the stored part's.
    let tmp = tempfile::tempdir().unwrap();
    let path = fixture_with(tmp.path(), &[("visio/pages/PAGE2.XML", PAGE1)]);
    let mut ed = Editor::open(&path).unwrap();
    assert_eq!(
        dc_core::commands::next_page_part(&ed.doc),
        "visio/pages/page3.xml",
        "the stored part reserves its own fold"
    );
    ed.apply(AddPage::new("Page-2")).unwrap();
    assert_eq!(ed.doc.pages[1].part, "visio/pages/page3.xml");
    let out = tmp.path().join("added.vsdx");
    ed.save_as(&out).unwrap();
    let pkg = vsdx::Package::open(&out).unwrap();
    assert!(
        pkg.part_names().contains(&"visio/pages/page3.xml"),
        "the new page gets a part of its own: {:?}",
        pkg.part_names()
    );
    assert_eq!(
        pkg.part("visio/pages/PAGE2.XML"),
        Some(PAGE1.as_bytes()),
        "the stored part keeps its bytes"
    );
}

#[test]
fn a_page_spelled_under_another_case_reserves_its_own_name() {
    // The model keeps the rel's own path (round 8 on #361): a page
    // reached through `Target="PAGE7.XML"` is modeled under that
    // spelling even while the zip holds no such part — the writer
    // materializes it there — and it holds `page7.xml` all the same.
    let tmp = tempfile::tempdir().unwrap();
    let mut ed = Editor::open(&fixture(tmp.path())).unwrap();
    ed.doc.pages[0].part = "visio/pages/PAGE7.XML".into();
    assert_eq!(
        dc_core::commands::next_page_part(&ed.doc),
        "visio/pages/page8.xml",
        "the modeled page reserves its own fold"
    );
}

#[test]
fn an_exhausted_part_number_falls_back_to_the_first_free_one() {
    // `next_numbered_part` added one to the highest taken number: a
    // hand-made part named after `usize::MAX` makes that add overflow
    // — a panic in a debug build, a wrap to `page0.xml` in a release
    // one. With no room above the maximum, the allocator hands out
    // the first free number under the stem instead. The name comes
    // from `usize::MAX` so the exhaustion is real on every target
    // width — a wider-than-usize literal would not parse and the
    // fixture would ride the normal path.
    let tmp = tempfile::tempdir().unwrap();
    let exhausted = format!("visio/pages/page{}.xml", usize::MAX);
    let path = fixture_with(tmp.path(), &[(exhausted.as_str(), PAGE1)]);
    let mut ed = Editor::open(&path).unwrap();
    assert_eq!(
        dc_core::commands::next_page_part(&ed.doc),
        "visio/pages/page2.xml",
        "the exhausted maximum falls back to the first free number"
    );
    ed.apply(AddPage::new("Page-2")).unwrap();
    assert_eq!(ed.doc.pages[1].part, "visio/pages/page2.xml");
    let out = tmp.path().join("exhausted.vsdx");
    ed.save_as(&out).unwrap();
    let pkg = vsdx::Package::open(&out).unwrap();
    assert!(
        pkg.part_names().contains(&"visio/pages/page2.xml"),
        "the new page gets a part of its own: {:?}",
        pkg.part_names()
    );
    assert_eq!(
        pkg.part(&exhausted),
        Some(PAGE1.as_bytes()),
        "the stored part keeps its bytes"
    );
}

#[test]
fn an_imported_master_takes_no_name_a_stored_part_holds() {
    // The master allocator read the MODEL alone: a stored master part
    // nothing indexes was invisible to it, under any spelling, and
    // the import took the stored part's name.
    let tmp = tempfile::tempdir().unwrap();
    let path = fixture_with(tmp.path(), &[("visio/masters/Master2.xml", MASTER1)]);
    let mut ed = Editor::open(&path).unwrap();
    assert_eq!(
        imported_part(&mut ed),
        "visio/masters/master3.xml",
        "the stored part reserves its own fold"
    );
    let out = tmp.path().join("imported.vsdx");
    ed.save_as(&out).unwrap();
    let pkg = vsdx::Package::open(&out).unwrap();
    assert!(
        pkg.part_names().contains(&"visio/masters/master3.xml"),
        "the import gets a part of its own: {:?}",
        pkg.part_names()
    );
    assert_eq!(
        pkg.part("visio/masters/Master2.xml"),
        Some(MASTER1.as_bytes()),
        "the stored part keeps its bytes"
    );
}

#[test]
fn a_master_spelled_under_another_case_reserves_its_own_name() {
    let (mut ed, _tmp) = open_fixture();
    ed.doc.masters[0].part = "visio/masters/MASTER1.XML".into();
    assert_eq!(
        imported_part(&mut ed),
        "visio/masters/master2.xml",
        "the modeled master reserves its own fold"
    );
}

#[test]
fn place_from_stencil_imports_dedupes_and_undoes_as_one() {
    let (mut ed, tmp) = open_fixture();
    assert_eq!(ed.doc.masters.len(), 1, "fixture carries one master (id 7)");
    let page_shapes = |ed: &Editor| ed.doc.pages[0].shapes.len();
    assert_eq!(page_shapes(&ed), 2);

    // 1) First drop imports a re-keyed copy (+1 master) and places the
    //    instance referencing the document-local copy.
    let src = stencil_master("{S1}", "Star");
    ed.apply(dc_core::place_master_from_stencil(
        &ed.doc,
        0,
        &src,
        (3.0, 3.0),
    ))
    .unwrap();
    assert_eq!(ed.doc.masters.len(), 2, "first drop imports the master");
    assert_eq!(page_shapes(&ed), 3);
    {
        let imported = ed.doc.masters.last().unwrap();
        assert_ne!(
            imported.id, 7,
            "fresh document-local id (stencil id 7 collides)"
        );
        assert_eq!(imported.id, 8);
        assert_eq!(
            imported.part, "visio/masters/master2.xml",
            "document-unique part"
        );
        assert!(
            imported
                .children
                .iter()
                .all(|c| !matches!(c, IndexChild::Rel(_))),
            "the stencil's borrowed Rel child is dropped"
        );
        assert_eq!(
            imported.name_u.as_deref(),
            Some("Star"),
            "NameU travels verbatim"
        );
        assert_eq!(
            imported
                .attrs
                .iter()
                .find(|(k, _)| k == "BaseID")
                .map(|(_, v)| v.as_str()),
            Some("{S1}"),
            "BaseID travels verbatim (the dedupe key)"
        );
    }
    let imported_id = ed.doc.masters.last().unwrap().id;
    let placed = ed.doc.pages[0].shapes.last().unwrap();
    assert_eq!(
        placed.master,
        Some(imported_id),
        "the instance references the local copy"
    );

    // 2) A second drop of the same master dedupes: reuse, no new master.
    ed.apply(dc_core::place_master_from_stencil(
        &ed.doc,
        0,
        &src,
        (5.0, 5.0),
    ))
    .unwrap();
    assert_eq!(ed.doc.masters.len(), 2, "re-drop reuses the imported copy");
    assert_eq!(page_shapes(&ed), 4);
    let second = ed.doc.pages[0].shapes.last().unwrap();
    assert_eq!(second.master, Some(imported_id));

    // 3) One undo reverts exactly one placement step; the second
    //    placement's undo removes only its shape, the first's removes
    //    shape AND imported master together.
    ed.undo().unwrap();
    assert_eq!(page_shapes(&ed), 3, "second placement undone alone");
    assert_eq!(ed.doc.masters.len(), 2, "imported master still in use");
    ed.undo().unwrap();
    assert_eq!(page_shapes(&ed), 2, "first placement undone");
    assert_eq!(ed.doc.masters.len(), 1, "…including its imported master");

    // 4) Redo restores both steps exactly.
    ed.redo().unwrap();
    ed.redo().unwrap();
    assert_eq!(ed.doc.masters.len(), 2);
    assert_eq!(page_shapes(&ed), 4);
    assert_eq!(
        ed.doc.masters.last().unwrap().id,
        8,
        "redo re-imports with the same id"
    );

    // 5) Save → reload keeps the imported master and its part.
    let out = tmp.path().join("placed.vsdx");
    ed.save_as(&out).unwrap();
    let pkg = vsdx::Package::open(&out).unwrap();
    let names = pkg.part_names();
    assert!(
        names.contains(&"visio/masters/master2.xml"),
        "the imported master's part was materialized: {names:?}"
    );
    let rels = String::from_utf8(
        pkg.part("visio/masters/_rels/masters.xml.rels")
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(
        rels.contains("master2.xml"),
        "masters.xml.rels gained the imported master's relationship: {rels}"
    );
    let reloaded = Editor::open(&out).unwrap();
    assert_eq!(
        reloaded.doc.masters.len(),
        2,
        "reload keeps the imported master"
    );
    assert_eq!(
        reloaded.doc.masters.last().unwrap().name_u.as_deref(),
        Some("Star")
    );
    assert_eq!(
        reloaded.doc.pages[0].shapes.len(),
        4,
        "placed shapes survive"
    );
}

// ---------------------------------------------------------------------------
// #97 §6 item 5: the apply error contract — every refused command
// leaves the document untouched and pushes no history entry.
// ---------------------------------------------------------------------------

#[test]
fn refused_commands_never_mutate_or_push_history() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let page0 = ed.doc.pages[0].id;
    let shape_ids = |ed: &Editor| {
        format!(
            "{:?}",
            ed.doc.pages[0]
                .shapes
                .iter()
                .map(|s| (s.id, s.sub_shapes.len()))
                .collect::<Vec<_>>()
        )
    };
    let before = shape_ids(&ed);

    // Unknown shape scope.
    assert!(ed
        .apply(dc_core::commands::SetCell::new(
            dc_core::Scope::Shape {
                page: page0,
                shape: 99
            },
            "PinX",
            vsdx::model::Cell::value("1"),
        ))
        .is_err());
    // Page position out of range.
    assert!(ed.apply(MovePage { from: 0, to: 9 }).is_err());
    // GroupShapes needs at least two members.
    assert!(ed.apply(GroupShapes::new(page0, vec![1])).is_err());
    // Ungrouping a shape with no members (a non-group) refuses.
    assert!(ed.apply(UngroupShape::new(page0, 1)).is_err());
    // Connection index out of range.
    assert!(ed
        .apply(RemoveConnect::new(ConnectsOwner::Page(page0), 9))
        .is_err());

    assert_eq!(
        shape_ids(&ed),
        before,
        "a refused command mutated the document"
    );
    assert!(
        ed.undo().unwrap().is_none(),
        "a refused command pushed a history entry"
    );
}

#[test]
fn add_connect_on_a_partless_page_refuses() {
    // A stencil-like page with no contents part would silently lose the
    // connection on save; the command refuses instead.
    let mut ed = Editor::new(bare_doc());
    let page0 = ed.doc.pages[0].id;
    let r = ed.apply(AddConnect {
        owner: ConnectsOwner::Page(page0),
        connect: Connect {
            from_sheet: 1,
            from_cell: "Begin".into(),
            from_part: 3,
            to_sheet: 2,
            to_cell: "End".into(),
            to_part: 3,
            extra: Vec::new(),
        },
    });
    assert!(r.is_err(), "partless page must refuse connection edits");
    assert!(ed.undo().unwrap().is_none());
}

// ---------------------------------------------------------------------------
// #97 §6 item 6: GUARD/Protection refusals live in the command layer —
// the GUI gestures AND `dc edit` inherit the same semantics. A plain
// value write is refused; a write carrying a formula (ShapeSheet edit,
// `--formula`, the cache refresh's F='Inh' snapshots) is the escape
// hatch.
// ---------------------------------------------------------------------------

#[test]
fn set_cell_refuses_plain_value_writes_to_guarded_cells() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let page0 = ed.doc.pages[0].id;
    // Author a GUARDed Width the way shipped files carry it.
    {
        let sh = &mut ed.doc.pages[0].shapes[0];
        let mut g = vsdx::model::Cell::value("2");
        g.f = Some("GUARD(2 in)".into());
        sh.sheet.set_cell("Width", g);
    }

    // Plain value write: refused, cell untouched, no history entry.
    let err = ed.apply(dc_core::commands::SetCell::new(
        dc_core::Scope::Shape {
            page: page0,
            shape: 1,
        },
        "Width",
        vsdx::model::Cell::value("3"),
    ));
    assert!(err.is_err(), "plain write to a GUARDed cell must refuse");
    assert_eq!(
        ed.doc.pages[0].shapes[0]
            .sheet
            .cell("Width")
            .and_then(|c| c.numeric()),
        Some(2.0),
        "refused write changed the guarded cell"
    );
    assert!(ed.undo().unwrap().is_none());

    // A formula write is the escape hatch (ShapeSheet edit / --formula).
    let f = vsdx::model::Cell {
        f: Some("Width*2".into()),
        ..Default::default()
    };
    ed.apply(dc_core::commands::SetCell::new(
        dc_core::Scope::Shape {
            page: page0,
            shape: 1,
        },
        "Width",
        f,
    ))
    .unwrap();

    // An F='Inh' cache-refresh write lands under the guard too (the
    // flattened-group refresh re-evaluates guarded master formulas).
    let inh = vsdx::model::Cell {
        v: Some("2".into()),
        f: Some("Inh".into()),
        ..Default::default()
    };
    ed.apply(dc_core::commands::SetCell::new(
        dc_core::Scope::Shape {
            page: page0,
            shape: 1,
        },
        "Width",
        inh,
    ))
    .unwrap();
}

#[test]
fn set_cell_refuses_through_an_inh_snapshot_behind_a_master_guard() {
    // resolve_cell prefers an instance xform cell's cached V under
    // F='Inh' — the master's GUARD behind the snapshot must still
    // protect the cell (a plain `dc edit --cell` write used to clobber
    // it; found by the #125 review).
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let page0 = ed.doc.pages[0].id;
    {
        // Instance shape 2 (master-backed): a cached Width snapshot.
        let sh =
            vsdx::model::find_shape_by_id_mut(&mut ed.doc.pages.first_mut().unwrap().shapes, 2);
        let mut snap = vsdx::model::Cell::value("1");
        snap.f = Some("Inh".into());
        sh.unwrap().sheet.set_cell("Width", snap);
        // And the master guards the same cell.
        let m = ed.doc.masters.iter_mut().find(|m| m.id == 7).unwrap();
        let root = m.shapes.first_mut().unwrap();
        let mut g = vsdx::model::Cell::value("2");
        g.f = Some("GUARD(2 in)".into());
        root.sheet.set_cell("Width", g);
    }
    let err = ed.apply(dc_core::commands::SetCell::new(
        dc_core::Scope::Shape {
            page: page0,
            shape: 2,
        },
        "Width",
        vsdx::model::Cell::value("9"),
    ));
    assert!(
        err.is_err(),
        "the master GUARD behind an Inh snapshot must refuse"
    );
    assert_eq!(
        ed.doc.pages[0]
            .shapes
            .iter()
            .find(|s| s.id == 2)
            .unwrap()
            .sheet
            .cell("Width")
            .and_then(|c| c.numeric()),
        Some(1.0),
        "the snapshot value is untouched"
    );
}

#[test]
fn set_cell_refuses_locked_axes_via_protection_rows() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let page0 = ed.doc.pages[0].id;
    // Author LockHeight in the Protection section (instance side).
    {
        let sh = &mut ed.doc.pages[0].shapes[0];
        sh.sheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: "Protection".into(),
                rows: vec![vsdx::model::Row {
                    cells: vec![("LockHeight".into(), vsdx::model::Cell::value("1"))],
                    ..vsdx::model::Row::default()
                }],
                ..vsdx::model::Section::default()
            }));
    }

    let scope = dc_core::Scope::Shape {
        page: page0,
        shape: 1,
    };
    // The locked axis refuses.
    assert!(ed
        .apply(dc_core::commands::SetCell::new(
            scope.clone(),
            "Height",
            vsdx::model::Cell::value("3"),
        ))
        .is_err());
    // The unlocked axis still writes.
    ed.apply(dc_core::commands::SetCell::new(
        scope.clone(),
        "Width",
        vsdx::model::Cell::value("4"),
    ))
    .unwrap();
    // Writing the lock cell itself is allowed — that is how a shape is
    // unlocked.
    ed.apply(dc_core::commands::SetCell::new(
        scope,
        "LockHeight",
        vsdx::model::Cell::value("0"),
    ))
    .unwrap();
}

#[test]
fn master_side_guards_and_locks_protect_instances() {
    let (ed, _tmp) = open_fixture();
    let mut ed = ed;
    let page0 = ed.doc.pages[0].id;
    // Shape 2 (BoxFromMaster) inherits from master 7: a GUARD in the
    // master's Width protects the instance the same way the GUI's
    // gesture-level check treats it.
    {
        let m = ed.doc.masters.iter_mut().find(|m| m.id == 7).unwrap();
        let root = m.shapes.first_mut().unwrap();
        let mut g = vsdx::model::Cell::value("1");
        g.f = Some("GUARD(1 in)".into());
        root.sheet.set_cell("Width", g);
    }
    assert!(ed
        .apply(dc_core::commands::SetCell::new(
            dc_core::Scope::Shape {
                page: page0,
                shape: 2
            },
            "Width",
            vsdx::model::Cell::value("9"),
        ))
        .is_err());
    // LockWidth on the master locks the instance's axis as well.
    {
        let m = ed.doc.masters.iter_mut().find(|m| m.id == 7).unwrap();
        let root = m.shapes.first_mut().unwrap();
        root.sheet
            .set_cell("LockWidth", vsdx::model::Cell::value("1"));
    }
    assert!(ed
        .apply(dc_core::commands::SetCell::new(
            dc_core::Scope::Shape {
                page: page0,
                shape: 2
            },
            "Width",
            vsdx::model::Cell::value("9"),
        ))
        .is_err());
}

/// Review on the #303 batch: `SetSectionRows::undo` consumed the
/// saved pre-state BEFORE resolving the target section — a failed undo
/// (the section vanished between apply and undo) burned the snapshot,
/// and a retry after the section came back hit "not yet applied"
/// instead of restoring the original rows. The snapshot is consumed
/// only once the target exists, so a failed undo keeps it and the
/// command-level retry works (composite holders — Macro, the reconcile
/// — keep inner commands on partial failure).
#[test]
fn set_section_rows_undo_keeps_the_prestate_when_the_section_is_missing() {
    let mut ed = Editor::new(bare_doc());
    let scope = Scope::Shape { page: 0, shape: 1 };
    let row = |ix: i64, x: &str| vsdx::model::Row {
        t: Some("LineTo".into()),
        ix,
        cells: vec![("X".to_string(), Cell::value(x))],
        ..vsdx::model::Row::default()
    };
    ed.doc.pages[0]
        .shapes
        .iter_mut()
        .find(|s| s.id == 1)
        .unwrap()
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Geometry".into(),
            ix: 0,
            rows: vec![row(1, "0"), row(2, "4")],
            ..vsdx::model::Section::default()
        }));
    let mut cmd = SetSectionRows::new(
        Scope::Shape { page: 0, shape: 1 },
        "Geometry",
        0,
        vec![row(1, "0"), row(2, "2"), row(3, "4")],
    );
    cmd.apply(&mut ed.doc).unwrap();
    // The section vanishes between apply and undo; the undo must
    // refuse WITHOUT consuming the snapshot.
    {
        let s = ed.doc.pages[0]
            .shapes
            .iter_mut()
            .find(|s| s.id == 1)
            .unwrap();
        s.sheet.children.retain(
            |c| !matches!(c, vsdx::model::SheetChild::Section(sec) if sec.name == "Geometry"),
        );
    }
    assert!(
        cmd.undo(&mut ed.doc).is_err(),
        "the vanished section refuses the undo"
    );
    // The section returns — an unrelated writer's fresh, EMPTY one —
    // and the retried undo restores the ORIGINAL pre-apply rows.
    {
        let s = ed.doc.pages[0]
            .shapes
            .iter_mut()
            .find(|s| s.id == 1)
            .unwrap();
        s.sheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: "Geometry".into(),
                ix: 0,
                ..vsdx::model::Section::default()
            }));
    }
    cmd.undo(&mut ed.doc).unwrap();
    let geo = &scope_sheet(&ed.doc, &scope)
        .unwrap()
        .sections_named("Geometry")[0];
    assert_eq!(geo.rows.len(), 2, "the original two rows are back");
    assert_eq!(geo.rows[0].cell("X").unwrap().v.as_deref(), Some("0"));
    assert_eq!(geo.rows[1].cell("X").unwrap().v.as_deref(), Some("4"));
}

// ---- #131 Change Shape -----------------------------------------------------

/// Build a master with named connection rows: names at (1: "Top",
/// 2: "Bottom", 3: "Left").
fn master_with_connections(id: i64, name: &str, names: &[&str]) -> vsdx::Master {
    let mut root = vsdx::model::Shape {
        id: 5,
        type_: Some("Shape".into()),
        ..Default::default()
    };
    let mut sec = vsdx::model::Section {
        name: "Connection".into(),
        ix: 0,
        ..Default::default()
    };
    for (i, n) in names.iter().enumerate() {
        sec.rows.push(vsdx::model::Row {
            ix: (i + 1) as i64,
            n: Some(n.to_string()),
            cells: vec![
                ("X".to_string(), vsdx::Cell::value("0")),
                ("Y".to_string(), vsdx::Cell::value("0")),
            ],
            ..Default::default()
        });
    }
    root.sheet
        .children
        .push(vsdx::model::SheetChild::Section(sec));
    vsdx::model::Master {
        id,
        name_u: Some(name.into()),
        shapes: vec![root],
        ..Default::default()
    }
}

/// #131: the swap keeps text/data/frame, and the name-keyed remap
/// moves a glued Connect onto the new master's same-named point;
/// undo restores everything.
#[test]
fn change_shape_swaps_and_remaps_by_name() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    // Old master: (1: "Top", 2: "Bottom"); new: (1: "Bottom", 2: "Top")
    // — the same names in SWAPPED order.
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top", "Bottom"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Bottom", "Top"]));
    let mut sh = vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    };
    sh.sheet.set_cell("PinX", vsdx::Cell::value("2.5"));
    sh.sheet.set_cell("PinY", vsdx::Cell::value("3.5"));
    sh.sheet.set_cell("Width", vsdx::Cell::value("1.0"));
    sh.sheet.set_cell("Height", vsdx::Cell::value("0.8"));
    let mut prop = vsdx::model::Section {
        name: "Property".into(),
        ix: 0,
        ..Default::default()
    };
    prop.rows.push(vsdx::model::Row {
        ix: 1,
        n: Some("Cost".into()),
        cells: vec![("Value".to_string(), vsdx::Cell::value("42"))],
        ..Default::default()
    });
    sh.sheet
        .children
        .push(vsdx::model::SheetChild::Section(prop));
    let mut txt = vsdx::model::Section {
        name: "Text".into(),
        ix: 0,
        ..Default::default()
    };
    txt.rows.push(vsdx::model::Row {
        t: Some("Text".into()),
        ..Default::default()
    });
    sh.sheet
        .children
        .push(vsdx::model::SheetChild::Section(txt));
    ed.doc.pages[0].shapes.push(sh);
    // A connector statically glued to the OLD row 1 ("Top").
    {
        use dc_core::connects::ConnectsHost;
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            2,
            "EndX",
            12,
            1,
            "Connections.X1",
            101,
        ));
        ed.doc.pages[0].set_connects(&list);
    }

    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();

    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(sh.master, Some(11), "the master swapped");
    assert_eq!(
        sh.sheet.cell("PinX").and_then(|c| c.numeric()),
        Some(2.5),
        "the frame carries over"
    );
    assert!(
        sh.sheet.sections_named("Property").len() == 1,
        "the shape data carries over"
    );
    // The glued "Top" now points at the NEW row 2 (name-keyed, not
    // the ordinal 1).
    use dc_core::connects::ConnectsHost;
    let connects = ed.doc.pages[0].connects();
    assert_eq!(connects.list.len(), 1, "the record survived");
    assert_eq!(
        connects.list[0].to_cell, "Connections.X2",
        "name-keyed remap: Top is row 2 on the new master"
    );
    assert_eq!(connects.list[0].to_part, 102);

    cmd.undo(&mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(sh.master, Some(10), "undo restores the master");
    let connects = ed.doc.pages[0].connects();
    assert_eq!(
        connects.list[0].to_cell, "Connections.X1",
        "undo restores the glue"
    );
}

/// #131: a glued point with NO counterpart name drops its record
/// (the ordinal fallback only fires when the new master HAS that
/// many rows); the frame still swaps.
#[test]
fn change_shape_drops_unmatched_connections() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top", "Extra"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    let mut sh = vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    };
    sh.sheet.set_cell("PinX", vsdx::Cell::value("1.0"));
    ed.doc.pages[0].shapes.push(sh);
    {
        use dc_core::connects::ConnectsHost;
        let mut list = ed.doc.pages[0].connects();
        // Glued to row 2 ("Extra") — the new master has no "Extra"
        // and only one row, so even the ordinal fallback cannot land.
        list.list.push(dc_core::Connect::new(
            2,
            "EndX",
            12,
            1,
            "Connections.X2",
            102,
        ));
        ed.doc.pages[0].set_connects(&list);
    }
    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();
    use dc_core::connects::ConnectsHost;
    let connects = ed.doc.pages[0].connects();
    assert!(
        connects.list.is_empty(),
        "the unmatched glue dropped: {:?}",
        connects.list
    );
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(sh.master, Some(11), "the swap itself succeeded");
}

/// #131 review: the swap keeps the sheet's TEXT FIELDS (the label is
/// sheet state, not a section), the `Character` section (local font /
/// size / color rows — a top-level `Char.*` cell never exists), and
/// an INHERITED frame cell's resolved value (an instance without a
/// local Width keeps the size it showed, not the replacement's); the
/// stale `MasterShape` and inline children go with the old art.
#[test]
fn change_shape_keeps_text_character_and_frozen_frame() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    // The OLD master's frame resolves Width=2; the new master's is 4.
    for (mid, w) in [(10, "2.0"), (11, "4.0")] {
        if let Some(m) = ed.doc.masters.iter_mut().find(|m| m.id == mid) {
            m.shapes[0].sheet.set_cell("Width", vsdx::Cell::value(w));
        }
    }
    let mut sh = vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        master_shape: Some(5), // the old master's root — resolvable
        ..Default::default()
    };
    sh.sheet.set_cell("PinX", vsdx::Cell::value("1.0"));
    sh.sheet.set_cell("FillForegnd", vsdx::Cell::value("2")); // local formatting
    sh.sheet.set_cell("LayerMember", vsdx::Cell::value("1")); // layered target
    let mut ch = vsdx::model::Section {
        name: "Character".into(),
        ix: 0,
        ..Default::default()
    };
    ch.rows.push(vsdx::model::Row {
        ix: 1,
        cells: vec![
            ("Font".to_string(), vsdx::Cell::value("2")),
            ("Size".to_string(), vsdx::Cell::value("0.1666666666666667")),
        ],
        ..Default::default()
    });
    sh.sheet.children.push(vsdx::model::SheetChild::Section(ch));
    // An inserted text field (its Field section keeps the formula).
    let mut fld = vsdx::model::Section {
        name: "Field".into(),
        ix: 0,
        ..Default::default()
    };
    fld.rows.push(vsdx::model::Row {
        ix: 1,
        cells: vec![(
            "Value".to_string(),
            vsdx::Cell {
                f: Some("=PageNumber".into()),
                ..Default::default()
            },
        )],
        ..Default::default()
    });
    sh.sheet
        .children
        .push(vsdx::model::SheetChild::Section(fld));
    sh.sheet.text = Some("Label".into());
    sh.sheet.text_raw = Some("Label".into());
    sh.sub_shapes.push(vsdx::model::Shape {
        id: 9,
        ..Default::default()
    });
    ed.doc.pages[0].shapes.push(sh);

    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();

    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(sh.master, Some(11));
    assert_eq!(sh.master_shape, None, "the stale MasterShape clears");
    assert!(
        sh.sub_shapes.is_empty(),
        "inline children go with the old art"
    );
    assert_eq!(sh.sheet.text.as_deref(), Some("Label"), "the label carries");
    assert_eq!(
        sh.sheet.text_raw.as_deref(),
        Some("Label"),
        "raw markup carries"
    );
    assert_eq!(
        sh.sheet.sections_named("Character").len(),
        1,
        "the Character section carries"
    );
    let row = &sh.sheet.sections_named("Character")[0].rows[0];
    assert_eq!(row.cell("Font").and_then(|c| c.v.clone()), Some("2".into()));
    assert_eq!(
        sh.sheet.sections_named("Field").len(),
        1,
        "inserted text fields carry"
    );
    assert_eq!(
        sh.sheet.sections_named("Field")[0].rows[0]
            .cell("Value")
            .and_then(|c| c.f.clone()),
        Some("=PageNumber".into()),
        "the field formula carries"
    );
    assert_eq!(
        sh.sheet.cell("FillForegnd").and_then(|c| c.v.clone()),
        Some("2".into()),
        "local formatting carries"
    );
    assert_eq!(
        sh.sheet.cell("LayerMember").and_then(|c| c.v.clone()),
        Some("1".into()),
        "layer membership carries (a layered target stays layered)"
    );
    assert_eq!(
        sh.sheet.cell("Width").and_then(|c| c.numeric()),
        Some(2.0),
        "an inherited frame cell freezes at its resolved value, not the new master's 4"
    );
}

/// #131 review: glue rows are keyed by the row's IX attribute, not
/// vector position — a `to_part` of 107 names the row IX=7 even when
/// it is the first in the section, and `to_part` exactly 100 (an
/// IX-less row, ix=0) must neither underflow nor mismatch.
#[test]
fn change_shape_matches_rows_by_ix() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let rows_with = |mid: i64, name: &str, pairs: &[(i64, Option<&str>)]| {
        let mut root = vsdx::model::Shape {
            id: 5,
            ..Default::default()
        };
        let mut sec = vsdx::model::Section {
            name: "Connection".into(),
            ix: 0,
            ..Default::default()
        };
        for (ix, n) in pairs {
            sec.rows.push(vsdx::model::Row {
                ix: *ix,
                n: n.map(|s| s.to_string()),
                cells: vec![
                    ("X".to_string(), vsdx::Cell::value("0")),
                    ("Y".to_string(), vsdx::Cell::value("0")),
                ],
                ..Default::default()
            });
        }
        root.sheet
            .children
            .push(vsdx::model::SheetChild::Section(sec));
        vsdx::model::Master {
            id: mid,
            name_u: Some(name.into()),
            shapes: vec![root],
            ..Default::default()
        }
    };
    // Old: (7, "Top"), (9, "Bottom") — non-contiguous IX. New:
    // (3, "Top") plus an IX-less unnamed row (ix=0).
    ed.doc.masters.push(rows_with(
        10,
        "Old",
        &[(7, Some("Top")), (9, Some("Bottom")), (0, None)],
    ));
    ed.doc
        .masters
        .push(rows_with(11, "New", &[(3, Some("Top")), (0, None)]));
    let sh = vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    };
    ed.doc.pages[0].shapes.push(sh);
    {
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            2,
            "EndX",
            12,
            1,
            "Connections.X7",
            107,
        ));
        list.list.push(dc_core::Connect::new(
            2,
            "EndX",
            12,
            1,
            "Connections.X0",
            100,
        ));
        ed.doc.pages[0].set_connects(&list);
    }

    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();

    let connects = ed.doc.pages[0].connects();
    assert_eq!(
        connects.list.len(),
        2,
        "both records survive: {:?}",
        connects.list
    );
    let top = connects.list.iter().find(|c| c.to_part == 103).unwrap();
    assert_eq!(
        top.to_cell, "Connections.X3",
        "IX=7 matched by NAME onto IX=3"
    );
    let unnamed = connects.list.iter().find(|c| c.to_part == 100).unwrap();
    assert_eq!(
        unnamed.to_cell, "Connections.X0",
        "to_part=100 (IX-less row) matches the IX-less replacement, no underflow"
    );
}

/// #131 review: the connector's static-glue endpoint formula rewrites
/// WITH the record (the command is the whole undoable operation — no
/// separate UI repair exists); undo restores it.
#[test]
fn change_shape_rewrites_endpoint_formulas() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top", "Bottom"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Bottom", "Top"]));
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    });
    let old_formula = "PAR(PNT(Sheet.1!Connections.X1,Sheet.1!Connections.Y1))";
    let mut conn = vsdx::model::Shape {
        id: 2,
        type_: Some("Shape".into()),
        ..Default::default()
    };
    for n in ["BeginX", "BeginY"] {
        conn.sheet.set_cell(
            n,
            vsdx::Cell {
                v: Some("1.0".into()),
                f: Some(old_formula.into()),
                ..Default::default()
            },
        );
    }
    ed.doc.pages[0].shapes.push(conn);
    {
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            2,
            "BeginX",
            3,
            1,
            "Connections.X1",
            101,
        ));
        ed.doc.pages[0].set_connects(&list);
    }

    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();

    let connects = ed.doc.pages[0].connects();
    assert_eq!(connects.list[0].to_cell, "Connections.X2");
    let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    assert_eq!(
        conn.sheet.cell("BeginX").and_then(|c| c.f.clone()),
        Some("PAR(PNT(Sheet.1!Connections.X2,Sheet.1!Connections.Y2))".into()),
        "the endpoint formula follows the remapped row"
    );
    assert_eq!(
        conn.sheet.cell("BeginX").and_then(|c| c.v.clone()),
        Some("1.0".into()),
        "the numeric cache survives the rewrite (resolve_cell does not \
evaluate formulas — the reroute filter needs a number)"
    );
    assert_eq!(
        conn.sheet.cell("BeginY").and_then(|c| c.f.clone()),
        Some("PAR(PNT(Sheet.1!Connections.X2,Sheet.1!Connections.Y2))".into()),
        "the Y cell follows too"
    );

    cmd.undo(&mut ed.doc).unwrap();
    let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    assert_eq!(
        conn.sheet.cell("BeginX").and_then(|c| c.f.clone()),
        Some(old_formula.into()),
        "undo restores the formula"
    );
    assert_eq!(
        conn.sheet.cell("BeginX").and_then(|c| c.v.clone()),
        Some("1.0".into()),
        "undo restores the cached value"
    );
    assert_eq!(ed.doc.pages[0].connects().list[0].to_part, 101);
}

/// #131 review: a dropped record RELEASES its static-glue end at the
/// resolved point (the connector does not move) instead of leaving a
/// formula aimed at a row that no longer exists.
#[test]
fn change_shape_releases_dropped_glue() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    // No connection rows at all: no name, no IX, no ordinal can land.
    ed.doc.masters.push(master_with_connections(11, "New", &[]));
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    });
    let old_formula = "PAR(PNT(Sheet.1!Connections.X1,Sheet.1!Connections.Y1))";
    let mut conn = vsdx::model::Shape {
        id: 2,
        type_: Some("Shape".into()),
        ..Default::default()
    };
    conn.sheet.set_cell(
        "BeginX",
        vsdx::Cell {
            v: Some("1.5".into()),
            f: Some(old_formula.into()),
            ..Default::default()
        },
    );
    conn.sheet.set_cell(
        "BeginY",
        vsdx::Cell {
            v: Some("2.5".into()),
            f: Some(old_formula.into()),
            ..Default::default()
        },
    );
    ed.doc.pages[0].shapes.push(conn);
    {
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            2,
            "BeginX",
            3,
            1,
            "Connections.X1",
            101,
        ));
        ed.doc.pages[0].set_connects(&list);
    }

    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();

    assert!(
        ed.doc.pages[0].connects().list.is_empty(),
        "the record dropped"
    );
    let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    let x = conn.sheet.cell("BeginX").unwrap();
    assert_eq!(
        x.v.as_deref(),
        Some("1.500000"),
        "the end freezes at its resolved X"
    );
    assert_eq!(x.f, None, "the glue formula is gone");
    assert_eq!(
        conn.sheet.cell("BeginY").and_then(|c| c.v.clone()),
        Some("2.500000".into())
    );

    cmd.undo(&mut ed.doc).unwrap();
    let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    let x = conn.sheet.cell("BeginX").unwrap();
    assert_eq!(x.f.as_deref(), Some(old_formula), "undo restores the glue");
    assert_eq!(x.v.as_deref(), Some("1.5"));
}

/// #131 review: undo restores the `<Connects>` ELEMENT — wrapper
/// attributes and position included (an all-dropped remap deletes the
/// element; recreating it from defaults would not round-trip).
#[test]
fn change_shape_undo_restores_the_connects_element() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top", "Extra"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    });
    // A raw <Connects> with a wrapper attribute, behind another raw
    // element so POSITION is observable.
    ed.doc.pages[0].contents_raw.push(vsdx::model::RawEl {
        name: "Other".into(),
        attrs: Vec::new(),
        inner: String::new(),
    });
    ed.doc.pages[0].contents_raw.push(vsdx::model::RawEl {
        name: "Connects".into(),
        attrs: vec![("Extra".into(), "keep".into())],
        inner: "<Connect FromSheet=\"2\" FromCell=\"EndX\" FromPart=\"12\" ToSheet=\"1\" ToCell=\"Connections.X2\" ToPart=\"102\"/>".into(),
    });
    assert_eq!(
        ed.doc.pages[0].connects().list.len(),
        1,
        "the raw record parses"
    );

    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();
    assert!(
        !ed.doc.pages[0]
            .contents_raw
            .iter()
            .any(|r| r.name == "Connects"),
        "the all-dropped remap deletes the element"
    );

    cmd.undo(&mut ed.doc).unwrap();
    let raw = &ed.doc.pages[0].contents_raw;
    assert_eq!(
        raw[1].name, "Connects",
        "the element is back at its position"
    );
    assert!(
        raw[1]
            .attrs
            .iter()
            .any(|(k, v)| k == "Extra" && v == "keep"),
        "the wrapper attributes survive"
    );
    assert_eq!(
        ed.doc.pages[0].connects().list.len(),
        1,
        "the record parses again"
    );
}

/// #131 review: a NESTED target's damage rolls up to its top-level
/// ancestor (the canvas layer owns the subtree's ink); a top-level
/// target stays direct.
#[test]
fn change_shape_touched_rolls_up_to_the_top_level_ancestor() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    let group = vsdx::model::Shape {
        id: 7,
        type_: Some("Group".into()),
        sub_shapes: vec![vsdx::model::Shape {
            id: 1,
            type_: Some("Shape".into()),
            master: Some(10),
            ..Default::default()
        }],
        ..Default::default()
    };
    ed.doc.pages[0].shapes.push(group);

    let nested = ChangeShape::new(page, 1, 11);
    let tl = dc_core::Command::touched(&nested, &ed.doc);
    assert_eq!(tl.shapes.len(), 1);
    assert_eq!(tl.shapes[0].shape, 7, "the ancestor owns the layer");
    assert_eq!(tl.shapes[0].sub, Some(1), "the member names the damage");

    let top = ChangeShape::new(page, 7, 11);
    let tl = dc_core::Command::touched(&top, &ed.doc);
    assert_eq!(tl.shapes[0].shape, 7);
    assert_eq!(tl.shapes[0].sub, None, "a top-level target stays direct");
}

/// #131 review round 3: a connector statically glued to an INLINE
/// CHILD releases its end when the swap deletes the child's tree
/// (the record and formula must not dangle); undo restores both.
#[test]
fn change_shape_releases_glue_to_removed_children() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    let mut group = vsdx::model::Shape {
        id: 7,
        type_: Some("Group".into()),
        master: Some(10),
        sub_shapes: vec![vsdx::model::Shape {
            id: 9,
            type_: Some("Shape".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    // The child carries its own connection row ("Top", IX 1).
    let mut sec = vsdx::model::Section {
        name: "Connection".into(),
        ix: 0,
        ..Default::default()
    };
    sec.rows.push(vsdx::model::Row {
        ix: 1,
        n: Some("Top".into()),
        cells: vec![
            ("X".to_string(), vsdx::Cell::value("0")),
            ("Y".to_string(), vsdx::Cell::value("0")),
        ],
        ..Default::default()
    });
    group.sub_shapes[0]
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(sec));
    ed.doc.pages[0].shapes.push(group);
    let formula = "PAR(PNT(Sheet.9!Connections.X1,Sheet.9!Connections.Y1))";
    let mut conn = vsdx::model::Shape {
        id: 2,
        type_: Some("Shape".into()),
        ..Default::default()
    };
    for n in ["BeginX", "BeginY"] {
        conn.sheet.set_cell(
            n,
            vsdx::Cell {
                v: Some("3.0".into()),
                f: Some(formula.into()),
                ..Default::default()
            },
        );
    }
    ed.doc.pages[0].shapes.push(conn);
    {
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            2,
            "BeginX",
            3,
            9,
            "Connections.X1",
            101,
        ));
        ed.doc.pages[0].set_connects(&list);
    }

    let mut cmd = ChangeShape::new(page, 7, 11);
    cmd.apply(&mut ed.doc).unwrap();

    let group = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 7).unwrap();
    assert!(
        group.sub_shapes.is_empty(),
        "the child tree went with the old art"
    );
    assert!(
        ed.doc.pages[0].connects().list.is_empty(),
        "the record aimed at the deleted child dropped"
    );
    let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    let x = conn.sheet.cell("BeginX").unwrap();
    assert_eq!(x.f, None, "the glue formula released");
    assert_eq!(
        x.v.as_deref(),
        Some("3.000000"),
        "frozen at the resolved point"
    );

    cmd.undo(&mut ed.doc).unwrap();
    let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    assert_eq!(
        conn.sheet.cell("BeginX").and_then(|c| c.f.clone()),
        Some(formula.into()),
        "undo restores the child glue"
    );
    assert_eq!(ed.doc.pages[0].connects().list.len(), 1);
}

/// #131 review round 3: touched() also invalidates the CONNECTORS
/// whose endpoint cells the command rewrites — their canvas layers
/// would otherwise keep the old ink.
#[test]
fn change_shape_touched_includes_the_rewritten_connectors() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    });
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 2,
        type_: Some("Shape".into()),
        ..Default::default()
    });
    {
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            2,
            "EndX",
            12,
            1,
            "Connections.X1",
            101,
        ));
        ed.doc.pages[0].set_connects(&list);
    }
    let cmd = ChangeShape::new(page, 1, 11);
    let tl = dc_core::Command::touched(&cmd, &ed.doc);
    assert!(
        tl.shapes.iter().any(|t| t.shape == 2),
        "the glued connector's layer is invalidated too: {:?}",
        tl.shapes
    );
    assert!(tl.shapes.iter().any(|t| t.shape == 1));
}

/// #131 review round 3: a user-authored Y formula keeps the endpoint
/// pair untouched — the rewrite requires the generated signature on
/// BOTH cells (the unglue rule).
#[test]
fn change_shape_spares_half_authored_endpoints() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    });
    let formula = "PAR(PNT(Sheet.1!Connections.X1,Sheet.1!Connections.Y1))";
    let mut conn = vsdx::model::Shape {
        id: 2,
        type_: Some("Shape".into()),
        ..Default::default()
    };
    conn.sheet.set_cell(
        "BeginX",
        vsdx::Cell {
            v: Some("1.0".into()),
            f: Some(formula.into()),
            ..Default::default()
        },
    );
    // BeginY is USER-authored: not the generated signature.
    conn.sheet.set_cell(
        "BeginY",
        vsdx::Cell {
            v: Some("2.0".into()),
            f: Some("Height*0.5".into()),
            ..Default::default()
        },
    );
    ed.doc.pages[0].shapes.push(conn);
    {
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            2,
            "BeginX",
            3,
            1,
            "Connections.X1",
            101,
        ));
        ed.doc.pages[0].set_connects(&list);
    }

    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();

    let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    assert_eq!(
        conn.sheet.cell("BeginX").and_then(|c| c.f.clone()),
        Some(formula.into()),
        "the half-authored pair survives untouched (X keeps its formula)"
    );
    assert_eq!(
        conn.sheet.cell("BeginY").and_then(|c| c.f.clone()),
        Some("Height*0.5".into()),
        "the user-authored Y formula survives"
    );
}

/// #131 review round 4: a missing replacement master REFUSES before
/// any state change (an empty connection table is a legitimate
/// point-less master, not evidence of absence).
#[test]
fn change_shape_rejects_a_missing_master() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    });
    let mut cmd = ChangeShape::new(page, 1, 999);
    let err = cmd.apply(&mut ed.doc).unwrap_err().to_string();
    assert!(err.contains("999"), "the error names the master: {err}");
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(sh.master, Some(10), "no state changed");
}

/// #131 review round 4: EVERY matching carried section copies (a
/// sheet can hold Property at IX 0 and IX 2) and the `User` rows ride
/// along as the value source for carried text fields.
#[test]
fn change_shape_carries_every_section_and_user_rows() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    let mut sh = vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    };
    for ix in [0, 2] {
        let mut prop = vsdx::model::Section {
            name: "Property".into(),
            ix,
            ..Default::default()
        };
        prop.rows.push(vsdx::model::Row {
            ix: 1,
            n: Some(format!("Cost{ix}")),
            cells: vec![("Value".to_string(), vsdx::Cell::value("42"))],
            ..Default::default()
        });
        sh.sheet
            .children
            .push(vsdx::model::SheetChild::Section(prop));
    }
    let mut user = vsdx::model::Section {
        name: "User".into(),
        ix: 0,
        ..Default::default()
    };
    user.rows.push(vsdx::model::Row {
        ix: 1,
        n: Some("Label".into()),
        cells: vec![("Value".to_string(), vsdx::Cell::value("7"))],
        ..Default::default()
    });
    sh.sheet
        .children
        .push(vsdx::model::SheetChild::Section(user));
    ed.doc.pages[0].shapes.push(sh);

    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();

    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.sections_named("Property").len(),
        2,
        "both Property sections carry"
    );
    assert_eq!(
        sh.sheet.sections_named("User").len(),
        1,
        "User rows carry (field value source)"
    );
}

/// #131 review round 4: a record whose CONNECTOR is an inline child
/// drops with the deleted child (its outbound glue cannot outlive it);
/// a surviving connector pointing INTO the removed subtree still
/// releases through the normal path.
#[test]
fn change_shape_drops_records_of_removed_connectors() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    // A group holding an INLINE connector glued to an outside shape 3.
    let mut group = vsdx::model::Shape {
        id: 7,
        type_: Some("Group".into()),
        master: Some(10),
        sub_shapes: vec![vsdx::model::Shape {
            id: 9,
            type_: Some("Shape".into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let _ = &mut group;
    ed.doc.pages[0].shapes.push(group);
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 3,
        type_: Some("Shape".into()),
        ..Default::default()
    });
    {
        let mut list = ed.doc.pages[0].connects();
        list.list
            .push(dc_core::Connect::new(9, "EndX", 12, 3, "PinX", 0));
        ed.doc.pages[0].set_connects(&list);
    }

    let mut cmd = ChangeShape::new(page, 7, 11);
    cmd.apply(&mut ed.doc).unwrap();

    assert!(
        ed.doc.pages[0].connects().list.is_empty(),
        "the inline connector's record went with it: {:?}",
        ed.doc.pages[0].connects().list
    );
    cmd.undo(&mut ed.doc).unwrap();
    assert_eq!(ed.doc.pages[0].connects().list.len(), 1, "undo restores it");
}

/// #131 review round 4: the endpoint rewrite matches the generated
/// formula for THE RECORD'S target — a formula aimed at Sheet.8 row 1
/// survives a record for Sheet.1 row 1 untouched.
#[test]
fn change_shape_spares_formulas_aimed_at_other_targets() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    });
    // The connector looks glued to Sheet.8's row 1 (another shape),
    // but a stale record claims Sheet.1 row 1.
    let other_formula = "PAR(PNT(Sheet.8!Connections.X1,Sheet.8!Connections.Y1))";
    let mut conn = vsdx::model::Shape {
        id: 2,
        type_: Some("Shape".into()),
        ..Default::default()
    };
    for n in ["BeginX", "BeginY"] {
        conn.sheet.set_cell(
            n,
            vsdx::Cell {
                v: Some("1.0".into()),
                f: Some(other_formula.into()),
                ..Default::default()
            },
        );
    }
    ed.doc.pages[0].shapes.push(conn);
    {
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            2,
            "BeginX",
            3,
            1,
            "Connections.X1",
            101,
        ));
        ed.doc.pages[0].set_connects(&list);
    }

    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();

    let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    assert_eq!(
        conn.sheet.cell("BeginX").and_then(|c| c.f.clone()),
        Some(other_formula.into()),
        "a formula aimed at another target survives"
    );
}

/// #131 review round 4: a NESTED connector's touch rolls up to its
/// owning group's layer (the connector_touch rule), with `sub` naming
/// the connector.
#[test]
fn change_shape_touched_rolls_nested_connectors_to_their_group() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Top"]));
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    });
    // A group whose INLINE member is a connector glued to shape 1.
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 7,
        type_: Some("Group".into()),
        sub_shapes: vec![vsdx::model::Shape {
            id: 9,
            type_: Some("Shape".into()),
            ..Default::default()
        }],
        ..Default::default()
    });
    {
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            9,
            "EndX",
            12,
            1,
            "Connections.X1",
            101,
        ));
        ed.doc.pages[0].set_connects(&list);
    }

    let cmd = ChangeShape::new(page, 1, 11);
    let tl = dc_core::Command::touched(&cmd, &ed.doc);
    let group_touch = tl
        .shapes
        .iter()
        .find(|t| t.shape == 7)
        .expect("the connector's GROUP layer is invalidated");
    assert_eq!(
        group_touch.sub,
        Some(9),
        "the nested connector names the damage"
    );
    assert!(tl.shapes.iter().any(|t| t.shape == 1), "the target too");
}

/// #131 review round 4: a bare group member (no master of its own,
/// `MasterShape` into the enclosing master's tree) inherits its
/// connection rows — the swap resolves them through instance_source
/// and keeps the glue instead of dropping it.
#[test]
fn change_shape_resolves_inherited_connection_rows() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    // The old master: root id 5 plus a SUB-shape id 3 with the points.
    let mut old = master_with_connections(10, "Old", &[]);
    old.shapes.push({
        let mut sub = vsdx::model::Shape {
            id: 3,
            type_: Some("Shape".into()),
            ..Default::default()
        };
        let mut sec = vsdx::model::Section {
            name: "Connection".into(),
            ix: 0,
            ..Default::default()
        };
        sec.rows.push(vsdx::model::Row {
            ix: 1,
            n: Some("Top".into()),
            cells: vec![
                ("X".to_string(), vsdx::Cell::value("0")),
                ("Y".to_string(), vsdx::Cell::value("0")),
            ],
            ..Default::default()
        });
        sub.sheet
            .children
            .push(vsdx::model::SheetChild::Section(sec));
        sub
    });
    ed.doc.masters.push(old);
    // The new master HAS a "Top" row (at IX 2).
    ed.doc
        .masters
        .push(master_with_connections(11, "New", &["Bottom", "Top"]));
    // A group instance of master 10 whose bare member maps to sub 3.
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 7,
        type_: Some("Group".into()),
        master: Some(10),
        sub_shapes: vec![vsdx::model::Shape {
            id: 9,
            type_: Some("Shape".into()),
            master_shape: Some(3),
            ..Default::default()
        }],
        ..Default::default()
    });
    {
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            2,
            "EndX",
            12,
            9,
            "Connections.X1",
            101,
        ));
        ed.doc.pages[0].set_connects(&list);
    }

    // Swap the CHILD's master (the member keeps no master of its
    // own); its inherited point resolves through the enclosing
    // master's sub-shape and follows the name onto the new master.
    let mut cmd = ChangeShape::new(page, 9, 11);
    cmd.apply(&mut ed.doc).unwrap();

    let connects = ed.doc.pages[0].connects();
    assert_eq!(
        connects.list.len(),
        1,
        "the inherited glue survived: {:?}",
        connects.list
    );
    assert_eq!(
        connects.list[0].to_cell, "Connections.X2",
        "resolved through the enclosing master's sub-shape onto the named row"
    );
}

/// #131 review round 5: inherited SHAPE DATA materializes on the
/// instance — a row the dialog showed through the old master stays
/// after the swap even when the replacement does not define it, and a
/// local override wins.
#[test]
fn change_shape_materializes_inherited_shape_data() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let mut old = master_with_connections(10, "Old", &[]);
    // The old master's shape-data row.
    let mut prop = vsdx::model::Section {
        name: "Property".into(),
        ix: 0,
        ..Default::default()
    };
    prop.rows.push(vsdx::model::Row {
        ix: 1,
        n: Some("Cost".into()),
        cells: vec![("Value".to_string(), vsdx::Cell::value("42"))],
        ..Default::default()
    });
    old.shapes[0]
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(prop));
    ed.doc.masters.push(old);
    // The replacement defines NO shape data.
    ed.doc.masters.push(master_with_connections(11, "New", &[]));
    // The instance has a LOCAL row overriding one inherited name.
    let mut sh = vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    };
    let mut local = vsdx::model::Section {
        name: "Property".into(),
        ix: 0,
        ..Default::default()
    };
    local.rows.push(vsdx::model::Row {
        ix: 1,
        n: Some("Cost".into()),
        cells: vec![("Value".to_string(), vsdx::Cell::value("7"))],
        ..Default::default()
    });
    sh.sheet
        .children
        .push(vsdx::model::SheetChild::Section(local));
    ed.doc.pages[0].shapes.push(sh);

    let mut cmd = ChangeShape::new(page, 1, 11);
    cmd.apply(&mut ed.doc).unwrap();

    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    let rows = &sh.sheet.sections_named("Property")[0].rows;
    assert_eq!(rows.len(), 1, "the local override wins, no duplicate");
    assert_eq!(
        rows[0].cell("Value").and_then(|c| c.v.clone()),
        Some("7".into())
    );

    // And WITHOUT a local override the inherited row materializes
    // (a fresh instance of the old master, no local rows).
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 3,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    });
    let mut cmd = ChangeShape::new(page, 3, 11);
    cmd.apply(&mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 3).unwrap();
    let rows = &sh.sheet.sections_named("Property")[0].rows;
    assert_eq!(rows.len(), 1, "the inherited row materialized");
    assert_eq!(
        rows[0].cell("Value").and_then(|c| c.v.clone()),
        Some("42".into())
    );
}

/// #131 review round 5: dynamic glue (_WALKGLUE) at a REMOVED child
/// releases — the endpoint freezes at its coordinates and the
/// obsolete _XFTRIGGER clears; undo restores both.
#[test]
fn change_shape_releases_dynamic_glue_to_removed_children() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc.masters.push(master_with_connections(10, "Old", &[]));
    ed.doc.masters.push(master_with_connections(11, "New", &[]));
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 7,
        type_: Some("Group".into()),
        master: Some(10),
        sub_shapes: vec![vsdx::model::Shape {
            id: 9,
            type_: Some("Shape".into()),
            ..Default::default()
        }],
        ..Default::default()
    });
    let walk = "GUARD(_WALKGLUE(BegTrigger,EndTrigger,WalkPreference))";
    let trigger_f = "GUARD(_XFTRIGGER(Sheet.9!EventXFMod))";
    let mut conn = vsdx::model::Shape {
        id: 2,
        type_: Some("Shape".into()),
        ..Default::default()
    };
    for n in ["BeginX", "BeginY"] {
        conn.sheet.set_cell(
            n,
            vsdx::Cell {
                v: Some("1.25".into()),
                f: Some(walk.into()),
                ..Default::default()
            },
        );
    }
    conn.sheet.set_cell(
        "BegTrigger",
        vsdx::Cell {
            v: Some("2".into()),
            f: Some(trigger_f.into()),
            ..Default::default()
        },
    );
    ed.doc.pages[0].shapes.push(conn);
    {
        let mut list = ed.doc.pages[0].connects();
        // Dynamic glue at the child: ToPart=3 (PART_WALKGLUE), PinX.
        list.list
            .push(dc_core::Connect::new(2, "BeginX", 3, 9, "PinX", 3));
        ed.doc.pages[0].set_connects(&list);
    }

    let mut cmd = ChangeShape::new(page, 7, 11);
    cmd.apply(&mut ed.doc).unwrap();

    assert!(
        ed.doc.pages[0].connects().list.is_empty(),
        "the record dropped"
    );
    let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    let x = conn.sheet.cell("BeginX").unwrap();
    assert_eq!(x.f, None, "the walk formula released");
    assert_eq!(
        x.v.as_deref(),
        Some("1.250000"),
        "frozen at its coordinates"
    );
    assert_eq!(
        conn.sheet.cell("BegTrigger").and_then(|c| c.f.clone()),
        None,
        "the obsolete trigger reference cleared"
    );

    cmd.undo(&mut ed.doc).unwrap();
    let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 2).unwrap();
    assert_eq!(
        conn.sheet.cell("BeginX").and_then(|c| c.f.clone()),
        Some(walk.into()),
        "undo restores the walk formula"
    );
    assert_eq!(
        conn.sheet.cell("BegTrigger").and_then(|c| c.f.clone()),
        Some(trigger_f.into()),
        "undo restores the trigger"
    );
}

/// #131 review round 5: the POST-apply touch list still names a
/// connector whose record the swap dropped (Editor::apply reads
/// touched() after apply, when the record is already gone).
#[test]
fn change_shape_post_apply_touch_keeps_released_connectors() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    ed.doc
        .masters
        .push(master_with_connections(10, "Old", &["Top"]));
    // No matching point on the replacement → the record drops.
    ed.doc.masters.push(master_with_connections(11, "New", &[]));
    ed.doc.pages[0].shapes.push(vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        master: Some(10),
        ..Default::default()
    });
    let formula = "PAR(PNT(Sheet.1!Connections.X1,Sheet.1!Connections.Y1))";
    let mut conn = vsdx::model::Shape {
        id: 2,
        type_: Some("Shape".into()),
        ..Default::default()
    };
    for n in ["BeginX", "BeginY"] {
        conn.sheet.set_cell(
            n,
            vsdx::Cell {
                v: Some("1.0".into()),
                f: Some(formula.into()),
                ..Default::default()
            },
        );
    }
    ed.doc.pages[0].shapes.push(conn);
    {
        let mut list = ed.doc.pages[0].connects();
        list.list.push(dc_core::Connect::new(
            2,
            "BeginX",
            3,
            1,
            "Connections.X1",
            101,
        ));
        ed.doc.pages[0].set_connects(&list);
    }

    let (_, touched) = ed
        .apply(Box::new(ChangeShape::new(page, 1, 11)))
        .expect("the swap applies");
    assert!(
        touched.shapes.iter().any(|t| t.shape == 2),
        "the released connector's layer is still invalidated post-apply: {:?}",
        touched.shapes
    );
}

/// #433 CodeRabbit round 2: a shape-data write that materializes an
/// inherited row seeds it from the master's row under EITHER spelling
/// — a legacy `Prop` write beside a typed canonical `Property` master
/// keeps the inherited Type/Format instead of landing a bare row.
#[test]
fn shape_data_write_seeds_the_inherited_row_across_spellings() {
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let shape_id = dc_core::commands::next_shape_id(&ed.doc, page);
    // The instance carries ONLY a legacy section (an unrelated row) —
    // the write section for its shape data is the legacy one.
    let mut instance = vsdx::model::Shape {
        id: shape_id,
        master: Some(901),
        type_: Some("Shape".into()),
        ..vsdx::model::Shape::default()
    };
    instance
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Prop".into(),
            ix: 0,
            rows: vec![vsdx::model::Row {
                n: Some("Other".into()),
                cells: vec![("Value".to_string(), vsdx::model::Cell::value("unrelated"))],
                ..vsdx::model::Row::default()
            }],
            ..vsdx::model::Section::default()
        }));
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: instance,
    })
    .unwrap();
    // The master's row is CANONICAL-spelled and typed.
    let mut state = vsdx::model::Row {
        n: Some("State".into()),
        cells: vec![("Value".to_string(), vsdx::model::Cell::value("A"))],
        ..vsdx::model::Row::default()
    };
    state
        .cells
        .push(("Type".to_string(), vsdx::model::Cell::value("4")));
    state
        .cells
        .push(("Format".to_string(), vsdx::model::Cell::value("A;B")));
    ed.doc.masters.push(vsdx::model::Master {
        id: 901,
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: {
                let mut sheet = vsdx::model::Sheet::default();
                sheet
                    .children
                    .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                        name: "Property".into(),
                        ix: 0,
                        rows: vec![state],
                        ..vsdx::model::Section::default()
                    }));
                sheet
            },
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    // The write targets the instance's legacy section (the dialog's
    // shape_data_section_for_write rule).
    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape {
            page,
            shape: shape_id,
        },
        "Prop",
        0,
        dc_core::commands::RowSel::Named("State".into()),
        "Value",
        vsdx::model::Cell::value("B".to_string()),
    ))
    .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, shape_id).unwrap();
    let row = sh.sheet.sections_named("Prop")[0]
        .named_row("State")
        .expect("the row materialized in the write section");
    assert_eq!(row.cell("Value").unwrap().v, Some("B".to_string()));
    assert_eq!(
        row.cell("Type").and_then(|c| c.v.clone()),
        Some("4".to_string()),
        "the inherited Type seeds across the spelling split"
    );
    assert_eq!(
        row.cell("Format").and_then(|c| c.v.clone()),
        Some("A;B".to_string()),
        "the inherited Format seeds across the spelling split"
    );
}

/// Round 2 review (F1): a section cloned from the alias spelling and
/// renamed for the write must carry the rename into its SERIALIZED
/// form — `push_section` writes the parsed `N` attribute when the
/// section has one, so a `Property` write materialized from a parsed
/// legacy `Prop` section used to save right back as another `Prop`.
#[test]
fn alias_section_materialization_renames_the_serialized_n() {
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let shape_id = dc_core::commands::next_shape_id(&ed.doc, page);
    // A PARSED legacy section at the write IX — attrs carry its
    // serialized form.
    let mut instance = vsdx::model::Shape {
        id: shape_id,
        ..vsdx::model::Shape::default()
    };
    instance
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Prop".into(),
            ix: 2,
            attrs: vec![
                ("N".to_string(), "Prop".to_string()),
                ("IX".to_string(), "2".to_string()),
            ],
            rows: vec![vsdx::model::Row {
                n: Some("State".into()),
                cells: vec![("Value".to_string(), vsdx::model::Cell::value("A"))],
                ..vsdx::model::Row::default()
            }],
            ..vsdx::model::Section::default()
        }));
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: instance,
    })
    .unwrap();
    // A canonical write at that IX: the section materializes from
    // the parsed legacy twin, renamed.
    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape {
            page,
            shape: shape_id,
        },
        "Property",
        2,
        dc_core::commands::RowSel::Named("Other".into()),
        "Value",
        vsdx::model::Cell::value("B".to_string()),
    ))
    .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, shape_id).unwrap();
    let materialized = sh
        .sheet
        .children
        .iter()
        .find_map(|c| match c {
            vsdx::model::SheetChild::Section(s) if s.name == "Property" => Some(s),
            _ => None,
        })
        .expect("the canonical section materialized");
    assert_eq!(materialized.ix, 2);
    assert_eq!(
        materialized.attrs.iter().find(|(k, _)| k == "N"),
        Some(&("N".to_string(), "Property".to_string())),
        "the serialized N attribute carries the rename (round 2 review)"
    );
    // The legacy row's cells seeded across the spelling split and the
    // other attributes survived.
    assert!(materialized
        .attrs
        .contains(&("IX".to_string(), "2".to_string())));
}

/// Round 2 review (F2): materializing the FULL inherited section must
/// not shadow rows the sheet already carries under the other spelling
/// — a copied master `Property.Y=42` used to win over a local legacy
/// `Prop.Y=7` by canonical precedence, though the edit never touched
/// Y. The materialized section keeps every already-local row.
#[test]
fn materialized_section_keeps_local_rows_of_other_spellings() {
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let shape_id = dc_core::commands::next_shape_id(&ed.doc, page);
    // The instance: canonical section at IX 0 (an unrelated row) and
    // a legacy Y=7 at IX 1.
    let mut instance = vsdx::model::Shape {
        id: shape_id,
        master: Some(902),
        ..vsdx::model::Shape::default()
    };
    for (name, ix, row_name, v) in [
        ("Property", 0i64, "Other", "unrelated"),
        ("Prop", 1, "Y", "7"),
    ] {
        instance
            .sheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: name.into(),
                ix,
                rows: vec![vsdx::model::Row {
                    n: Some(row_name.into()),
                    cells: vec![("Value".to_string(), vsdx::model::Cell::value(v))],
                    ..vsdx::model::Row::default()
                }],
                ..vsdx::model::Section::default()
            }));
    }
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: instance,
    })
    .unwrap();
    // The master's canonical section at IX 1 carries X AND Y=42.
    let master_row = |n: &str, v: &str| vsdx::model::Row {
        n: Some(n.into()),
        cells: vec![("Value".to_string(), vsdx::model::Cell::value(v))],
        ..vsdx::model::Row::default()
    };
    ed.doc.masters.push(vsdx::model::Master {
        id: 902,
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: {
                let mut sheet = vsdx::model::Sheet::default();
                sheet
                    .children
                    .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                        name: "Property".into(),
                        ix: 1,
                        rows: vec![master_row("X", "hit"), master_row("Y", "42")],
                        ..vsdx::model::Section::default()
                    }));
                sheet
            },
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    // Edit the inherited X — the write target is the section the
    // match resolved in (the master's canonical Property@1).
    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape {
            page,
            shape: shape_id,
        },
        "Property",
        1,
        dc_core::commands::RowSel::Named("X".into()),
        "Value",
        vsdx::model::Cell::value("edited".to_string()),
    ))
    .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, shape_id).unwrap();
    let sec = sh
        .sheet
        .sections_named("Property")
        .into_iter()
        .find(|s| s.ix == 1)
        .expect("the section materialized");
    let y = sec
        .rows
        .iter()
        .find(|r| r.n.as_deref() == Some("Y"))
        .expect("Y materialized with the section");
    assert_eq!(
        y.cell("Value").and_then(|c| c.v.clone()),
        Some("7".to_string()),
        "the LOCAL legacy row wins the materialized section — the master's 42 never shadows it"
    );
    let x = sec
        .rows
        .iter()
        .find(|r| r.n.as_deref() == Some("X"))
        .expect("X materialized");
    assert_eq!(
        x.cell("Value").and_then(|c| c.v.clone()),
        Some("edited".to_string()),
        "the edit itself wrote"
    );
}

/// Round 2 review (F4): an inherited edit seeds from the row the user
/// SAW — the write target is the displayed row's own section, so with
/// the master carrying BOTH spellings of a row (different Type and
/// Format) the materialized row keeps the canonical twin's metadata,
/// not the legacy-first seed order's.
#[test]
fn inherited_edit_seeds_the_displayed_row_s_metadata() {
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let shape_id = dc_core::commands::next_shape_id(&ed.doc, page);
    // The instance carries only an unrelated legacy row.
    let mut instance = vsdx::model::Shape {
        id: shape_id,
        master: Some(903),
        ..vsdx::model::Shape::default()
    };
    instance
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Prop".into(),
            rows: vec![vsdx::model::Row {
                n: Some("Other".into()),
                cells: vec![("Value".to_string(), vsdx::model::Cell::value("unrelated"))],
                ..vsdx::model::Row::default()
            }],
            ..vsdx::model::Section::default()
        }));
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: instance,
    })
    .unwrap();
    // The master carries Owner under BOTH spellings, distinct
    // metadata; the canonical one is the row every read displays.
    let owner = |spell: bool| vsdx::model::Row {
        n: Some("Owner".into()),
        cells: vec![
            ("Value".to_string(), vsdx::model::Cell::value("inherited")),
            (
                "Type".to_string(),
                vsdx::model::Cell::value(if spell { "4" } else { "1" }),
            ),
            (
                "Format".to_string(),
                vsdx::model::Cell::value(if spell { "A;B" } else { "X;Y" }),
            ),
        ],
        ..vsdx::model::Row::default()
    };
    let mut msheet = vsdx::model::Sheet::default();
    msheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Property".into(),
            rows: vec![owner(true)],
            ..vsdx::model::Section::default()
        }));
    msheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Prop".into(),
            rows: vec![owner(false)],
            ..vsdx::model::Section::default()
        }));
    ed.doc.masters.push(vsdx::model::Master {
        id: 903,
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: msheet,
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    // The dialog's write target for an inherited row: the displayed
    // row's own origin — the master's CANONICAL section.
    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape {
            page,
            shape: shape_id,
        },
        "Property",
        0,
        dc_core::commands::RowSel::Named("Owner".into()),
        "Value",
        vsdx::model::Cell::value("edited".to_string()),
    ))
    .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, shape_id).unwrap();
    let row = sh.sheet.sections_named("Property")[0]
        .rows
        .iter()
        .find(|r| r.n.as_deref() == Some("Owner"))
        .expect("the row materialized");
    assert_eq!(
        row.cell("Value").and_then(|c| c.v.clone()),
        Some("edited".into())
    );
    assert_eq!(
        row.cell("Type").and_then(|c| c.v.clone()),
        Some("4".to_string()),
        "the DISPLAYED (canonical) row's Type seeds — not the legacy twin's"
    );
    assert_eq!(
        row.cell("Format").and_then(|c| c.v.clone()),
        Some("A;B".to_string()),
        "the DISPLAYED (canonical) row's Format seeds"
    );
}

/// CodeRabbit round 4: with no LOCAL row to keep, the row that was
/// EFFECTIVE before the write seeds the materialized sibling. The
/// master carries the canonical `Property@0: Y=42` (and a canonical
/// tombstone) beside the legacy `Prop@0: X, Y=7` (with a live legacy
/// twin of the tombstoned row), so Y reads 42 and `Gone` is deleted; a
/// write that materializes the legacy section — the one the displayed
/// X resolves in — used to surface the shadowed twins. The whole
/// effective row lands, metadata and tombstones included.
#[test]
fn materialized_section_keeps_the_effective_inherited_rows() {
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let shape_id = dc_core::commands::next_shape_id(&ed.doc, page);
    // A BLANK instance: nothing local for the merge to keep.
    let instance = vsdx::model::Shape {
        id: shape_id,
        master: Some(904),
        type_: Some("Shape".into()),
        ..vsdx::model::Shape::default()
    };
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: instance,
    })
    .unwrap();
    let row = |n: &str, v: &str| vsdx::model::Row {
        n: Some(n.into()),
        cells: vec![("Value".to_string(), vsdx::model::Cell::value(v))],
        ..vsdx::model::Row::default()
    };
    let mut y = row("Y", "42");
    y.cells
        .push(("Type".to_string(), vsdx::model::Cell::value("4")));
    let gone = vsdx::model::Row {
        attrs: vec![("Del".to_string(), "1".to_string())],
        ..row("Gone", "canonical")
    };
    let mut msheet = vsdx::model::Sheet::default();
    msheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Property".into(),
            ix: 0,
            rows: vec![y, gone],
            ..vsdx::model::Section::default()
        }));
    msheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Prop".into(),
            ix: 0,
            rows: vec![row("X", "hit"), row("Y", "7"), row("Gone", "legacy")],
            ..vsdx::model::Section::default()
        }));
    ed.doc.masters.push(vsdx::model::Master {
        id: 904,
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: msheet,
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    // The dialog's write target for the inherited X: the displayed
    // row's own origin — the master's legacy section.
    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape {
            page,
            shape: shape_id,
        },
        "Prop",
        0,
        dc_core::commands::RowSel::Named("X".into()),
        "Value",
        vsdx::model::Cell::value("edited".to_string()),
    ))
    .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, shape_id).unwrap();
    let sec = sh
        .sheet
        .section("Prop", 0)
        .expect("the legacy section materialized");
    let value = |n: &str| {
        sec.named_row(n)
            .and_then(|r| r.cell("Value"))
            .and_then(|c| c.v.clone())
    };
    assert_eq!(
        value("X").as_deref(),
        Some("edited"),
        "the edit itself wrote"
    );
    assert_eq!(
        value("Y").as_deref(),
        Some("42"),
        "the effective canonical Y seeds the sibling — the shadowed legacy 7 stays shadowed"
    );
    assert_eq!(
        sec.named_row("Y")
            .unwrap()
            .cell("Type")
            .unwrap()
            .v
            .as_deref(),
        Some("4"),
        "the whole effective row lands, metadata included"
    );
    assert!(
        sec.named_row("Gone").unwrap().is_deleted(),
        "the canonical tombstone hides the live legacy twin"
    );
    assert!(
        sh.sheet.sections_named("Property").is_empty(),
        "no canonical fork materializes"
    );
}

/// Local CodeRabbit round (the round-4 merge): copying the EFFECTIVE
/// row into a materialized sibling copies its CONTENT, never its
/// addressing — the destination row keeps its own row IX and
/// serialized `IX` attribute. The master's canonical `Property.X`
/// carries row IX 7 beside the legacy `Prop.X` at row IX 1; a numeric
/// `RowSel::Ix(1)` edit materializing the legacy section used to let
/// the copied canonical IX turn the row into IX 7, so the very edit
/// that materialized it stopped finding it, appended a seeded IX-1
/// twin, and wrote into the duplicate — the effective view then
/// showed the unedited value.
#[test]
fn materialized_row_keeps_its_own_ix_through_the_effective_merge() {
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let shape_id = dc_core::commands::next_shape_id(&ed.doc, page);
    // A BLANK instance: the edit materializes the whole section.
    let instance = vsdx::model::Shape {
        id: shape_id,
        master: Some(905),
        type_: Some("Shape".into()),
        ..vsdx::model::Shape::default()
    };
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: instance,
    })
    .unwrap();
    // Parsed-form rows, each serializing its own IX.
    let row = |ix: i64, v: &str| vsdx::model::Row {
        ix,
        n: Some("X".into()),
        attrs: vec![("IX".to_string(), ix.to_string())],
        cells: vec![("Value".to_string(), vsdx::model::Cell::value(v))],
        ..vsdx::model::Row::default()
    };
    let mut msheet = vsdx::model::Sheet::default();
    msheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Property".into(),
            ix: 0,
            rows: vec![row(7, "42")],
            ..vsdx::model::Section::default()
        }));
    msheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Prop".into(),
            ix: 0,
            rows: vec![row(1, "hit")],
            ..vsdx::model::Section::default()
        }));
    ed.doc.masters.push(vsdx::model::Master {
        id: 905,
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: msheet,
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    // A NUMERIC edit of the legacy row: it materializes the legacy
    // section, whose X must keep row IX 1 for the edit to find it.
    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape {
            page,
            shape: shape_id,
        },
        "Prop",
        0,
        dc_core::commands::RowSel::Ix(1),
        "Value",
        vsdx::model::Cell::value("edited".to_string()),
    ))
    .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, shape_id).unwrap();
    let sec = sh
        .sheet
        .section("Prop", 0)
        .expect("the legacy section materialized");
    let x_rows: Vec<_> = sec
        .rows
        .iter()
        .filter(|r| r.n.as_deref() == Some("X"))
        .collect();
    assert_eq!(
        x_rows.len(),
        1,
        "no IX-forced duplicate row: {:?}",
        sec.rows
    );
    let x = x_rows[0];
    assert_eq!(x.ix, 1, "the destination row keeps its own IX");
    assert_eq!(
        x.attrs.iter().find(|(k, _)| k == "IX"),
        Some(&("IX".to_string(), "1".to_string())),
        "the serialized IX attribute is the destination's own"
    );
    assert_eq!(
        x.cell("Value").and_then(|c| c.v.clone()),
        Some("edited".into()),
        "the numeric edit wrote the row it materialized"
    );
}

/// CodeRabbit round 5: a NUMERIC address never crosses spellings —
/// row IX is not an identity across `Property`/`Prop`, so the row-seed
/// lookup must not let a legacy row at the same IX stand in for the
/// canonical row the edit addresses. With an empty local
/// `Property@0`, a local `Prop@0` carrying `B` at row IX 1, and the
/// master's `Property@0` carrying `A` at row IX 1, editing
/// `Property@0` by IX used to seed and write a FORK of the unrelated
/// `B` while `A` kept its old value.
#[test]
fn a_numeric_row_edit_never_seeds_from_the_alias_spelling() {
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let shape_id = dc_core::commands::next_shape_id(&ed.doc, page);
    // The instance: an EMPTY canonical section (so the edit
    // materializes its row) beside a legacy row at the same row IX.
    let mut instance = vsdx::model::Shape {
        id: shape_id,
        master: Some(906),
        type_: Some("Shape".into()),
        ..vsdx::model::Shape::default()
    };
    instance
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Property".into(),
            ix: 0,
            rows: vec![],
            ..vsdx::model::Section::default()
        }));
    instance
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Prop".into(),
            ix: 0,
            rows: vec![vsdx::model::Row {
                ix: 1,
                n: Some("B".into()),
                cells: vec![("Value".to_string(), vsdx::model::Cell::value("b"))],
                ..vsdx::model::Row::default()
            }],
            ..vsdx::model::Section::default()
        }));
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: instance,
    })
    .unwrap();
    // The master's canonical row at IX 1 is A.
    ed.doc.masters.push(vsdx::model::Master {
        id: 906,
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: {
                let mut sheet = vsdx::model::Sheet::default();
                sheet
                    .children
                    .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                        name: "Property".into(),
                        ix: 0,
                        rows: vec![vsdx::model::Row {
                            ix: 1,
                            n: Some("A".into()),
                            cells: vec![("Value".to_string(), vsdx::model::Cell::value("a"))],
                            ..vsdx::model::Row::default()
                        }],
                        ..vsdx::model::Section::default()
                    }));
                sheet
            },
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    // Edit canonical row IX 1 — the master's A — numerically.
    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape {
            page,
            shape: shape_id,
        },
        "Property",
        0,
        dc_core::commands::RowSel::Ix(1),
        "Value",
        vsdx::model::Cell::value("edited".to_string()),
    ))
    .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, shape_id).unwrap();
    let canonical = sh
        .sheet
        .section("Property", 0)
        .expect("the canonical section carries the edit");
    assert_eq!(
        canonical.rows.len(),
        1,
        "one row materialized: {:?}",
        canonical.rows
    );
    assert_eq!(
        canonical.rows[0].n.as_deref(),
        Some("A"),
        "the row the IX addresses — the master's canonical A — seeds, not the legacy B"
    );
    assert_eq!(canonical.rows[0].ix, 1);
    assert_eq!(
        canonical.rows[0].cell("Value").and_then(|c| c.v.clone()),
        Some("edited".into()),
        "the edit wrote the row it addressed"
    );
    // The unrelated legacy row stays where it lived, untouched.
    assert_eq!(
        sh.sheet
            .section("Prop", 0)
            .and_then(|s| s.named_row("B"))
            .and_then(|r| r.cell("Value"))
            .and_then(|c| c.v.clone()),
        Some("b".into()),
        "the legacy row at the same IX is a different row — no fork, no edit"
    );
}

/// CodeRabbit round 5: preserving a serialized `IX` on a SYNTHETIC
/// effective row must not strip the row's name from the save. A
/// synthetic row (empty attrs) serializes its typed fields — pushing a
/// bare `IX` attribute made the list non-empty, so `push_section`
/// wrote it verbatim and the row lost its `N` on reopen; name-based
/// lookup (Find, the dialog) then missed the edited row entirely.
#[test]
fn an_ix_preserved_onto_a_synthetic_row_keeps_its_serialized_name() {
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let shape_id = dc_core::commands::next_shape_id(&ed.doc, page);
    let instance = vsdx::model::Shape {
        id: shape_id,
        master: Some(908),
        type_: Some("Shape".into()),
        ..vsdx::model::Shape::default()
    };
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape: instance,
    })
    .unwrap();
    // The master: a PARSED legacy row (attrs serialize its IX) beside
    // the SYNTHETIC canonical row that is effective for the name.
    let parsed = vsdx::model::Row {
        ix: 1,
        n: Some("X".into()),
        attrs: vec![("IX".to_string(), "1".to_string())],
        cells: vec![("Value".to_string(), vsdx::model::Cell::value("hit"))],
        ..vsdx::model::Row::default()
    };
    let synthetic = vsdx::model::Row {
        n: Some("X".into()),
        cells: vec![("Value".to_string(), vsdx::model::Cell::value("42"))],
        ..vsdx::model::Row::default()
    };
    let mut msheet = vsdx::model::Sheet::default();
    for (name, row) in [("Property", synthetic), ("Prop", parsed)] {
        msheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: name.into(),
                ix: 0,
                rows: vec![row],
                ..vsdx::model::Section::default()
            }));
    }
    ed.doc.masters.push(vsdx::model::Master {
        id: 908,
        shapes: vec![vsdx::model::Shape {
            id: 1,
            sheet: msheet,
            ..vsdx::model::Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    // Edit the legacy row — the materialization copies the effective
    // canonical contents into it, keeping its serialized IX.
    ed.apply(dc_core::SetRowCell::new(
        dc_core::Scope::Shape {
            page,
            shape: shape_id,
        },
        "Prop",
        0,
        dc_core::commands::RowSel::Named("X".into()),
        "Value",
        vsdx::model::Cell::value("edited".to_string()),
    ))
    .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, shape_id).unwrap();
    let row = sh
        .sheet
        .section("Prop", 0)
        .and_then(|s| s.named_row("X"))
        .expect("the row is named in memory");
    assert!(row.attrs.contains(&("N".to_string(), "X".to_string())));
    assert!(row.attrs.contains(&("IX".to_string(), "1".to_string())));
    // End to end: the saved package keeps the name — a reopen still
    // finds the edited row by name.
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("ix-name.vsdx");
    ed.save_as(&out).unwrap();
    let re = vsdx::parse::parse(&out).unwrap();
    let reopened = vsdx::model::find_shape_by_id(&re.pages[0].shapes, shape_id).unwrap();
    assert_eq!(
        reopened
            .sheet
            .section("Prop", 0)
            .and_then(|s| s.named_row("X"))
            .and_then(|r| r.cell("Value"))
            .and_then(|c| c.v.clone()),
        Some("edited".into()),
        "the edited row survives the save/reopen cycle with its name"
    );
}
