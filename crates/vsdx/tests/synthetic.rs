//! Integration test: build a synthetic VSDX package in a temp file (no
//! Microsoft content), parse it, and check the model + inheritance.

use std::io::Write;

fn write_package(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("synthetic.vsdx");
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/>
<Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/>
</Types>"#;

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;

    let document = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Colors><ColorEntry IX='24' RGB='#7F7F7F'/></Colors>
<StyleSheets>
<StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/>
  <Cell N='LineColor' V='0'/>
  <Cell N='FillForegnd' V='1'/>
  <Cell N='FillPattern' V='1'/>
</StyleSheet>
</StyleSheets>
</VisioDocument>"#;

    let document_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;

    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;

    let pages_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;

    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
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
  <Cell N='PinX' V='2.0'/><Cell N='PinY' V='2.0'/>
  <Cell N='LineWeight' V='0.03125' F='Inh'/>
  <Shapes>
    <Shape ID='4' Type='Shape' MasterShape='5'>
      <Cell N='PinX' V='0.5'/>
    </Shape>
  </Shapes>
</Shape>
</Shapes>
</PageContents>"#;

    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Master box' r:id='rId1'/>
</Masters>"#;

    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
</Relationships>"#;

    let master1 = r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='5' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='Width' V='1.5'/><Cell N='Height' V='0.75'/>
  <Cell N='LineWeight' V='0.015625'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='1.5'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='1.5'/><Cell N='Y' V='0.75'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='0.75'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
</Shape>
</Shapes>
</MasterContents>"#;

    for (name, data) in [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("visio/document.xml", document),
        ("visio/_rels/document.xml.rels", document_rels),
        ("visio/pages/pages.xml", pages),
        ("visio/pages/_rels/pages.xml.rels", pages_rels),
        ("visio/pages/page1.xml", page1),
        ("visio/masters/masters.xml", masters),
        ("visio/masters/_rels/masters.xml.rels", masters_rels),
        ("visio/masters/master1.xml", master1),
    ] {
        w.start_file(name, opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
    path
}

#[test]
fn parses_synthetic_package() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write_package(tmp.path());

    let pkg = vsdx::Package::open(&path).unwrap();
    let names: Vec<&str> = pkg.part_names();
    assert!(names.contains(&"visio/document.xml"));
    assert_eq!(
        pkg.content_type_of("visio/document.xml").unwrap(),
        "application/vnd.ms-visio.drawing.main+xml"
    );

    let doc = vsdx::parse::parse(&path).unwrap();
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].name, "Page-1");
    assert_eq!(
        doc.pages[0]
            .sheet()
            .and_then(|s| s.cell("PageWidth"))
            .and_then(|c| c.numeric()),
        Some(8.5)
    );
    assert_eq!(doc.color(24).unwrap(), "#7F7F7F");

    // Direct shape.
    let s1 = &doc.pages[0].shapes[0];
    assert_eq!(s1.id, 1);
    assert_eq!(s1.sheet.text.as_deref(), Some("hello world"));
    assert_eq!(
        doc.resolve_cell(s1, &[], "PinX").unwrap().numeric(),
        Some(4.25)
    );

    // Master shape inherits Width/Height and geometry from master 7.
    let s2 = &doc.pages[0].shapes[1];
    assert_eq!(s2.master, Some(7));
    assert_eq!(
        doc.resolve_cell(s2, &[], "Width").unwrap().numeric(),
        Some(1.5)
    );
    // LineWeight overridden on the instance (F=Inh means inherit — the
    // instance value is a pass-through, so resolution goes to the master).
    assert_eq!(
        doc.resolve_cell(s2, &[], "LineWeight").unwrap().numeric(),
        Some(0.015625)
    );
    let sheet = doc.effective_sheet(s2, &[]);
    assert_eq!(sheet.sections_named("Geometry").len(), 1);

    // Sub-shape with only MasterShape='5' inherits from the enclosing
    // group's master sub-shape (the standard group-instance layout).
    let s4 = &s2.sub_shapes[0];
    assert_eq!(s4.master, None);
    assert_eq!(s4.master_shape, Some(5));
    assert_eq!(
        doc.resolve_cell(s4, &[s2], "PinX").unwrap().numeric(),
        Some(0.5)
    );
    assert_eq!(
        doc.resolve_cell(s4, &[s2], "Width").unwrap().numeric(),
        Some(1.5)
    );
    assert_eq!(
        doc.effective_sheet(s4, &[s2])
            .sections_named("Geometry")
            .len(),
        1
    );

    // Formula evaluation of LocPinX (Width*0.5) via env fallback is
    // exercised in the dc renderer; here check raw formula text survives.
    assert_eq!(
        doc.pages[0].shapes[0]
            .sheet
            .cell("LocPinX")
            .unwrap()
            .f
            .as_deref(),
        Some("Width*0.5")
    );
}

/// A model-built document (fresh `write::save` path) whose pages and
/// masters carry no `<Rel>` children — parse binds contents parts
/// strictly through each entry's rId, so the writer must synthesize
/// `<Rel r:id>` children (and matching rels entries) for such entries
/// or the shapes silently vanish on reload (#85).
#[test]
fn fresh_save_binds_contents_without_rel_children() {
    use vsdx::model::*;

    let xmlns = || {
        vec![
            (
                "xmlns".to_string(),
                "http://schemas.microsoft.com/office/visio/2012/main".to_string(),
            ),
            (
                "xmlns:r".to_string(),
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships".to_string(),
            ),
        ]
    };
    let mut doc = vsdx::Document {
        root_attrs: xmlns(),
        pages_attrs: xmlns(),
        masters_attrs: xmlns(),
        doc_part: "visio/document.xml".into(),
        pages_part: "visio/pages/pages.xml".into(),
        items: vec![DocItem::StyleSheets],
        ..vsdx::Document::default()
    };

    // One master, one page, both built in code: no IndexChild::Rel.
    let mut sheet = Sheet::default();
    for (n, v) in [
        ("PinX", "1"),
        ("PinY", "1"),
        ("Width", "1"),
        ("Height", "1"),
    ] {
        sheet.set_cell(n, Cell::value(v));
    }
    sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        ix: 0,
        attrs: vec![("N".into(), "Geometry".into()), ("IX".into(), "0".into())],
        cells: vec![],
        rows: vec![Row {
            t: Some("MoveTo".into()),
            ix: 1,
            n: None,
            attrs: vec![("T".into(), "MoveTo".into()), ("IX".into(), "1".into())],
            cells: vec![
                ("X".into(), Cell::value("0")),
                ("Y".into(), Cell::value("0")),
            ],
        }],
    }));
    doc.masters.push(Master {
        id: 1,
        name_u: Some("Square".into()),
        attrs: vec![("ID".into(), "1".into()), ("NameU".into(), "Square".into())],
        shapes: vec![Shape {
            id: 1,
            type_: Some("Shape".into()),
            sheet,
            ..Shape::default()
        }],
        part: "visio/masters/master1.xml".into(),
        contents_attrs: xmlns(),
        ..Master::default()
    });
    doc.pages.push(Page {
        id: 0,
        name: "Page-1".into(),
        attrs: vec![("ID".into(), "0".into()), ("NameU".into(), "Page-1".into())],
        children: vec![],
        part: "visio/pages/page1.xml".into(),
        contents_attrs: xmlns(),
        shapes: vec![Shape {
            id: 2,
            type_: Some("Shape".into()),
            master: Some(1),
            ..Shape::default()
        }],
        ..Page::default()
    });

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("fresh.vsdx");
    vsdx::write::save(&doc, &path).unwrap();

    // The written index carries a synthesized Rel per entry, and the
    // rels parts bind them to the contents parts.
    let pkg = vsdx::Package::open(&path).unwrap();
    let masters_index =
        String::from_utf8(pkg.part("visio/masters/masters.xml").unwrap().to_vec()).unwrap();
    assert!(
        masters_index.contains("<Rel r:id=\"rId1\"/>"),
        "master entry synthesized its Rel binding: {masters_index}"
    );
    let pages_index =
        String::from_utf8(pkg.part("visio/pages/pages.xml").unwrap().to_vec()).unwrap();
    assert!(
        pages_index.contains("<Rel r:id=\"rId1\"/>"),
        "page entry synthesized its Rel binding: {pages_index}"
    );

    // Reload: both keep their shapes.
    let back = vsdx::parse::parse(&path).unwrap();
    assert_eq!(back.masters.len(), 1);
    assert_eq!(
        back.masters[0].shapes.len(),
        1,
        "master contents survive the round-trip"
    );
    assert_eq!(back.masters[0].part, "visio/masters/master1.xml");
    assert_eq!(back.pages.len(), 1);
    assert_eq!(
        back.pages[0].shapes.len(),
        1,
        "page contents survive the round-trip"
    );
    assert_eq!(back.pages[0].shapes[0].master, Some(1));
}

/// CodeRabbit (PR #106): a retained package that ships WITHOUT a
/// masters part — no masters relationship, no masters.xml — must not
/// lose a master added afterwards (an ImportMaster from a stencil
/// drop): the save synthesizes the masters index, its parts, the
/// document relationship, and the content-type override.
#[test]
fn retained_package_without_masters_keeps_added_master() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("no-masters.vsdx");
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    // Same minimal package as `write_package`, minus every masters
    // part/relationship/override and minus the master-instance shape.
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
</Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let document = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets>
<StyleSheet ID='0' NameU='No Style'><Cell N='LineWeight' V='0.01041666666666667'/><Cell N='LineColor' V='0'/></StyleSheet>
</StyleSheets>
</VisioDocument>"#;
    let document_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</Relationships>"#;
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'><Cell N='PageWidth' V='8.5'/><Cell N='PageHeight' V='11.0'/></PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;
    let pages_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'><Shapes/></PageContents>"#;
    for (name, data) in [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("visio/document.xml", document),
        ("visio/_rels/document.xml.rels", document_rels),
        ("visio/pages/pages.xml", pages),
        ("visio/pages/_rels/pages.xml.rels", pages_rels),
        ("visio/pages/page1.xml", page1),
    ] {
        w.start_file(name, opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap();

    // Parse: no masters anywhere.
    let mut doc = vsdx::parse::parse(&path).unwrap();
    assert!(doc.masters.is_empty());
    assert!(
        doc.masters_part.is_none(),
        "the package ships no masters part"
    );

    // Import a master the way ImportMaster does (fresh id, its own
    // part, no Rel child — the writer must bind it).
    doc.masters.push(vsdx::model::Master {
        id: 1,
        name_u: Some("Imported".into()),
        attrs: vec![
            ("ID".into(), "1".into()),
            ("NameU".into(), "Imported".into()),
            ("BaseID".into(), "{NO-MASTERS-1}".into()),
        ],
        shapes: vec![vsdx::model::Shape {
            id: 1,
            type_: Some("Shape".into()),
            sheet: {
                let mut s = vsdx::model::Sheet::default();
                s.set_cell("Width", vsdx::model::Cell::value("1"));
                s.set_cell("Height", vsdx::model::Cell::value("1"));
                s
            },
            ..vsdx::model::Shape::default()
        }],
        part: "visio/masters/master1.xml".into(),
        ..vsdx::model::Master::default()
    });

    let out = tmp.path().join("saved.vsdx");
    vsdx::write::save(&doc, &out).unwrap();
    let pkg = vsdx::Package::open(&out).unwrap();
    let names = pkg.part_names();
    assert!(
        names.contains(&"visio/masters/masters.xml"),
        "the masters index was synthesized: {names:?}"
    );
    assert!(
        names.contains(&"visio/masters/master1.xml"),
        "the imported master's part was materialized"
    );
    let doc_rels =
        String::from_utf8(pkg.part("visio/_rels/document.xml.rels").unwrap().to_vec()).unwrap();
    assert!(
        doc_rels.contains("masters/masters.xml"),
        "the document relationship was added: {doc_rels}"
    );
    let ct = String::from_utf8(pkg.part("[Content_Types].xml").unwrap().to_vec()).unwrap();
    assert!(
        ct.contains("/visio/masters/masters.xml"),
        "the content-type override was added"
    );

    // Reload: the imported master survived, contents bound.
    let back = vsdx::parse::parse(&out).unwrap();
    assert_eq!(back.masters.len(), 1);
    assert_eq!(back.masters[0].name_u.as_deref(), Some("Imported"));
    assert_eq!(back.masters[0].shapes.len(), 1, "contents bound, not lost");
    assert_eq!(back.masters[0].part, "visio/masters/master1.xml");
}

/// A container-flavored package: master 7's root carries the SDCONT
/// recognition rows (`User.msvStructureType=Container` and friends),
/// and the page instantiates it as a shape with LOCAL sections — the
/// real Visio-authored situation (#191's evidence: instances virtually
/// always carry Geometry/Character snapshots).
fn write_container_package(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("container.vsdx");
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/>
<Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/>
</Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let document = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets><StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/><Cell N='LineColor' V='0'/>
  <Cell N='FillForegnd' V='1'/><Cell N='FillPattern' V='1'/>
</StyleSheet></StyleSheets>
</VisioDocument>"#;
    let document_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/><Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;
    let pages_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='10' Type='Shape' Master='7' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='3'/><Cell N='Height' V='2'/>
  <Cell N='LocPinX' V='1.5'/><Cell N='LocPinY' V='1'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='3'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='3'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
</Shape>
<Shape ID='11' Type='Shape'>
  <Cell N='PinX' V='1'/><Cell N='PinY' V='1'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='0.5'/><Cell N='LocPinY' V='0.5'/>
  <Section N='User'>
    <Row N='msvStructureType'><Cell N='Value' V='Group' U='STR'/><Cell N='Prompt' V=''/></Row>
  </Section>
</Shape>
</Shapes>
</PageContents>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Container box' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
</Relationships>"#;
    let master1 = r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='3' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='1.5'/><Cell N='PinY' V='1'/>
  <Cell N='Width' V='3'/><Cell N='Height' V='2'/>
  <Cell N='LocPinX' V='1.5'/><Cell N='LocPinY' V='1'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='3'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='3'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
  <Section N='User'>
    <Row N='msvStructureType'><Cell N='Value' V='Container' U='STR'/><Cell N='Prompt' V=''/></Row>
    <Row N='msvSDContainerNoHighlight'><Cell N='Value' V='0'/><Cell N='Prompt' V=''/></Row>
    <Row N='msvSDContainerMargin'><Cell N='Value' V='0.125' U='IN' F='0.125IN*DropOnPageScale'/><Cell N='Prompt' V=''/></Row>
  </Section>
</Shape>
</Shapes>
</MasterContents>"#;

    for (name, data) in [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("visio/document.xml", document),
        ("visio/_rels/document.xml.rels", document_rels),
        ("visio/pages/pages.xml", pages),
        ("visio/pages/_rels/pages.xml.rels", pages_rels),
        ("visio/pages/page1.xml", page1),
        ("visio/masters/masters.xml", masters),
        ("visio/masters/_rels/masters.xml.rels", masters_rels),
        ("visio/masters/master1.xml", master1),
    ] {
        w.start_file(name, opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
    path
}

/// #191: a master-based container instance that carries LOCAL sections
/// (the real-file situation) must still resolve the master root's
/// named User rows — `effective_sheet` is either/or and hides them;
/// `effective_user_row` walks the chain instance-first, master-second.
#[test]
fn container_user_rows_resolve_through_the_master_chain() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write_container_package(tmp.path());
    let doc = vsdx::parse::parse(&path).unwrap();

    let inst = &doc.pages[0].shapes[0];
    assert_eq!(inst.master, Some(7));
    // The regression's precondition: the instance has local sections,
    // so effective_sheet stops at it and the User rows are invisible.
    assert!(inst.sheet.has_sections());
    assert!(
        doc.effective_sheet(inst, &[])
            .sections_named("User")
            .is_empty(),
        "either/or effective_sheet hides the master root's User rows"
    );

    let v = |sh: &vsdx::model::Shape, name: &str| {
        doc.effective_user_row(sh, &[], name)
            .and_then(|r| r.cell("Value"))
            .and_then(|c| c.v.clone())
    };
    assert_eq!(v(inst, "msvStructureType").as_deref(), Some("Container"));
    assert_eq!(v(inst, "msvSDContainerNoHighlight").as_deref(), Some("0"));
    assert_eq!(v(inst, "msvSDContainerMargin").as_deref(), Some("0.125"));
    assert_eq!(
        v(inst, "msvSDContainerLocked"),
        None,
        "unknown row stays None"
    );

    // An instance-local User row shadows the master's same-name row
    // (shape 11 has no master, so its own row is all there is).
    let local = &doc.pages[0].shapes[1];
    assert_eq!(v(local, "msvStructureType").as_deref(), Some("Group"));
    assert_eq!(v(local, "msvSDContainerNoHighlight"), None);
}

/// #196: `effective_section` resolves a section across the master
/// chain — instance sheet first, then the master root — which the
/// either/or `effective_sheet` cannot do for an instance carrying
/// local sections. This is the lookup `SetRowCell`'s first-edit
/// materialization seeds a missing section from.
#[test]
fn effective_section_walks_the_master_chain() {
    let tmp = tempfile::tempdir().unwrap();
    let path = write_container_package(tmp.path());
    let doc = vsdx::parse::parse(&path).unwrap();

    // Through the chain: the master root's User section stays visible
    // behind the instance's local Geometry snapshot (shape 10 has
    // local sections, so effective_sheet would hide it — pinned by
    // the #191 test above).
    let inst = &doc.pages[0].shapes[0];
    let user = doc
        .effective_section(inst, &[], "User", 0)
        .expect("master root User section resolves through the chain");
    assert_eq!(user.rows.len(), 3);
    assert!(
        user.named_row("msvSDContainerNoHighlight")
            .unwrap()
            .cell("Prompt")
            .is_some(),
        "the master's Prompt cells come along"
    );

    // Instance-first shadowing and the no-local-section fallback, on
    // an in-code document (the fixture's Geometry is identical on
    // both levels, so the instance's User row set distinguishes).
    use vsdx::model::*;
    let user_section = |rows: Vec<Row>| {
        let mut s = Sheet::default();
        s.children.push(SheetChild::Section(Section {
            name: "User".into(),
            rows,
            ..Default::default()
        }));
        s
    };
    let named = |n: &str, v: &str| Row {
        n: Some(n.into()),
        cells: vec![("Value".into(), Cell::value(v))],
        ..Default::default()
    };
    let mut doc2 = Document::default();
    doc2.masters.push(Master {
        id: 7,
        shapes: vec![Shape {
            id: 1,
            sheet: user_section(vec![named("Foo", "master"), named("Bar", "master")]),
            ..Default::default()
        }],
        ..Default::default()
    });
    doc2.pages.push(Page {
        id: 0,
        shapes: vec![
            Shape {
                id: 10,
                master: Some(7),
                sheet: user_section(vec![named("Foo", "instance")]),
                ..Default::default()
            },
            Shape {
                id: 11,
                master: Some(7),
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    let sh10 = &doc2.pages[0].shapes[0];
    let shadowed = doc2.effective_section(sh10, &[], "User", 0).unwrap();
    assert_eq!(shadowed.rows.len(), 1, "the instance's own section wins");
    assert_eq!(
        shadowed
            .named_row("Foo")
            .unwrap()
            .cell("Value")
            .unwrap()
            .v
            .as_deref(),
        Some("instance")
    );
    let sh11 = &doc2.pages[0].shapes[1];
    let inherited = doc2.effective_section(sh11, &[], "User", 0).unwrap();
    assert_eq!(
        inherited.rows.len(),
        2,
        "no local section: the master root's resolves"
    );
    assert!(
        doc2.effective_section(sh11, &[], "Prop", 0).is_none(),
        "a section on neither level stays None"
    );
}

/// #279: Visio itself ships ZERO-LENGTH stencil placeholders — My
/// Shapes' `Favorites.vssx` is 0 bytes until the user favorites a
/// master — and opens them as EMPTY stencils. A 0-byte input is
/// emptiness, not archive corruption (the zip EOCD error it used to
/// raise read like damage); the empty Document round-trips through
/// the fresh-write path into a complete minimal package that
/// re-parses empty.
#[test]
fn zero_length_placeholder_parses_as_an_empty_stencil() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Favorites.vssx");
    std::fs::write(&path, b"").unwrap();

    // An empty file on disk is CREATING A NEW DOCUMENT (#279 owner
    // ruling): the placeholder opens as the canonical minimal
    // document — the fresh-write serialization of Document::default()
    // parsed back — with a real retained package.
    let doc = vsdx::parse::parse(&path).unwrap();
    assert!(doc.masters.is_empty(), "no masters in an empty stencil");
    assert!(doc.pages.is_empty(), "no pages in an empty stencil");
    assert!(
        doc.package.is_some(),
        "the placeholder carries the canonical minimal package"
    );

    // In-memory opens agree (the embedded-template path).
    let bytes = vsdx::parse::parse_bytes(b"").unwrap();
    assert!(
        bytes.masters.is_empty() && bytes.pages.is_empty(),
        "parse_bytes treats 0-length input the same"
    );

    // Round-trip: the placeholder's model equals its own round-trip
    // under the STRICT same_model (no special cases) — the canonical
    // document is a fixed point of write→parse.
    let out = tmp.path().join("out.vssx");
    vsdx::write::save(&doc, &out).unwrap();
    assert!(
        out.metadata().unwrap().len() > 0,
        "the written file is a real zip"
    );
    let reopened = vsdx::parse::parse(&out).unwrap();
    assert!(
        reopened.masters.is_empty() && reopened.pages.is_empty(),
        "the minimal package re-parses empty"
    );
    assert!(
        doc.same_model(&reopened),
        "the canonical empty document is a write→parse fixed point"
    );
}

// ---------------------------------------------------------------------------
// #434: relationships parts written with a namespace prefix
// ---------------------------------------------------------------------------

/// Rewrite every `.rels` part of a package with a namespace prefix —
/// what Python's ElementTree emits when it re-serialises a package
/// (`<ns0:Relationships xmlns:ns0="…"><ns0:Relationship …/></…>`, the
/// same package-relationships namespace, only prefixed). #434: the
/// qualified-name comparison found no relationships and every page
/// came up empty while Visio opened the file fine.
#[test]
fn parses_package_with_prefixed_relationship_parts() {
    use std::io::Read;

    let tmp = tempfile::tempdir().unwrap();
    let src = write_package(tmp.path());
    let dst = tmp.path().join("relsprefix.vsdx");

    let mut zin = zip::ZipArchive::new(std::fs::File::open(&src).unwrap()).unwrap();
    let mut zout = zip::ZipWriter::new(std::fs::File::create(&dst).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..zin.len() {
        let mut entry = zin.by_index(i).unwrap();
        let name = entry.name().map(|n| n.into_owned()).unwrap();
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        if name.ends_with(".rels") {
            text = text
                .replace(
                    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
                    "<ns0:Relationships xmlns:ns0=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
                )
                .replace("<Relationship ", "<ns0:Relationship ")
                .replace("</Relationships>", "</ns0:Relationships>");
            assert!(
                text.contains("<ns0:Relationship "),
                "{name} gained the prefix"
            );
        }
        drop(entry);
        zout.start_file(name.as_str(), opts).unwrap();
        std::io::Write::write_all(&mut zout, text.as_bytes()).unwrap();
    }
    zout.finish().unwrap();

    let doc = vsdx::parse::parse(&dst).unwrap();
    assert_eq!(doc.pages.len(), 1, "the page resolves through the rels");
    assert_eq!(doc.pages[0].name, "Page-1");
    assert_eq!(
        doc.pages[0].shapes.len(),
        2,
        "page contents attach (the unprefixed parse finds two shapes)"
    );
    assert_eq!(
        doc.pages[0].shapes[0].sheet.text.as_deref(),
        Some("hello world"),
        "the shape's text parses"
    );
    assert_eq!(
        doc.masters.len(),
        1,
        "masters resolve through their rels too"
    );
}

// ---------------------------------------------------------------------------
// #393: a text set on a parsed shape with children but no <Text>
// ---------------------------------------------------------------------------

/// #393: `SetText` on a group shape (children, no `<Text>` element of
/// its own) must reach the saved file. The parsed flow records no
/// Text step, so the write replay never emitted the text — `dc edit
/// --text` reported success and Visio read the edit back while the
/// saved part carried nothing.
#[test]
fn text_set_on_parsed_group_reaches_the_saved_file() {
    let tmp = tempfile::tempdir().unwrap();
    let src = write_package(tmp.path());
    let mut doc = vsdx::parse::parse(&src).unwrap();
    // Shape 2: a parsed group (sub-shapes via master, no <Text>) —
    // the fixture's #393 case.
    let sh = doc
        .pages
        .first_mut()
        .unwrap()
        .shapes
        .iter_mut()
        .find(|s| s.id == 2)
        .unwrap();
    assert!(
        !sh.flow
            .iter()
            .any(|f| matches!(f, vsdx::model::ShapeFlow::Text)),
        "fixture precondition: the group has no Text step"
    );
    assert!(
        sh.flow
            .iter()
            .any(|f| matches!(f, vsdx::model::ShapeFlow::Shapes)),
        "fixture precondition: the group has children in its flow"
    );
    // What SetText leaves in the model (plain + escaped raw).
    sh.sheet.text = Some("Edited 123".into());
    sh.sheet.text_raw = Some("Edited 123".into());
    let out = tmp.path().join("edited.vsdx");
    vsdx::write::save(&doc, &out).unwrap();
    let doc2 = vsdx::parse::parse(&out).unwrap();
    let sh2 = doc2
        .pages
        .first()
        .unwrap()
        .shapes
        .iter()
        .find(|s| s.id == 2)
        .unwrap();
    assert_eq!(
        sh2.sheet.text.as_deref(),
        Some("Edited 123"),
        "the set text survives the save/re-parse"
    );
    // The sub-shape and the group's other children stay put.
    assert!(!sh2.sub_shapes.is_empty(), "the group keeps its sub-shapes");
}

/// Package KIND preservation and rewrite (#111 review): a template's
/// `template.main+xml` content type survives both a fresh write and a
/// retained-package round-trip, and mutating `main_content_type` on a
/// retained package rewrites `/visio/document.xml`'s override in
/// `[Content_Types].xml`.
#[test]
fn main_content_type_persists_and_reconciles_on_save() {
    let tmp = tempfile::tempdir().unwrap();
    // 1. Fresh write with template kind.
    let mut fresh = vsdx::model::Document {
        doc_part: "visio/document.xml".into(),
        pages_part: "visio/pages/pages.xml".into(),
        main_content_type: Some(vsdx::opc::CT_TEMPLATE_MAIN.into()),
        pages: vec![vsdx::model::Page {
            id: 0,
            name: "Page-1".into(),
            part: "visio/pages/page1.xml".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let tpl = tmp.path().join("t.vstx");
    vsdx::write::save(&fresh, &tpl).unwrap();
    let mut parsed = vsdx::parse::parse(&tpl).unwrap();
    assert_eq!(
        parsed.main_content_type.as_deref(),
        Some(vsdx::opc::CT_TEMPLATE_MAIN),
        "fresh write declared template.main+xml and parse recovered it"
    );
    // 2. Retained-package round-trip preserves template.main+xml.
    let tpl2 = tmp.path().join("t2.vstx");
    vsdx::write::save(&parsed, &tpl2).unwrap();
    let parsed2 = vsdx::parse::parse(&tpl2).unwrap();
    assert_eq!(
        parsed2.main_content_type.as_deref(),
        Some(vsdx::opc::CT_TEMPLATE_MAIN),
        "retained round-trip kept template.main+xml"
    );
    // 3. Retained-package kind switch (template -> drawing) rewrites CT.
    parsed.main_content_type = Some(vsdx::opc::CT_DRAWING_MAIN.into());
    let drw = tmp.path().join("d.vsdx");
    vsdx::write::save(&parsed, &drw).unwrap();
    let parsed3 = vsdx::parse::parse(&drw).unwrap();
    assert_eq!(
        parsed3.main_content_type.as_deref(),
        Some(vsdx::opc::CT_DRAWING_MAIN),
        "reconcile_main_kind updated the retained manifest to drawing.main+xml"
    );
    // 4. Fresh default (None) with pages emits drawing.main+xml.
    fresh.main_content_type = None;
    let drw2 = tmp.path().join("d2.vsdx");
    vsdx::write::save(&fresh, &drw2).unwrap();
    let parsed4 = vsdx::parse::parse(&drw2).unwrap();
    assert_eq!(
        parsed4.main_content_type.as_deref(),
        Some(vsdx::opc::CT_DRAWING_MAIN),
        "fresh document with pages defaults to drawing.main+xml"
    );
}
