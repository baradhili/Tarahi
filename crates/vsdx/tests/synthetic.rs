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
    // 5. same_model distinguishes modeled package kind (PR #558 review).
    assert!(
        !parsed2.same_model(&parsed3),
        "template and drawing copies differ in modeled package kind"
    );
}

/// Repackage a saved `.vsdx` replacing `[Content_Types].xml` (and
/// optionally adding extra entries) so manifest edge-case tests ride
/// real OPC packages.
fn rewrite_manifest(
    src: &std::path::Path,
    dst: &std::path::Path,
    ct_bytes: &[u8],
    extra: &[(&str, &[u8])],
) {
    let f = std::fs::File::open(src).unwrap();
    let mut r = zip::ZipArchive::new(f).unwrap();
    let out = std::fs::File::create(dst).unwrap();
    let mut w = zip::ZipWriter::new(out);
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..r.len() {
        let mut entry = r.by_index(i).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut data).unwrap();
        w.start_file(&name, opts).unwrap();
        if name == "[Content_Types].xml" {
            std::io::Write::write_all(&mut w, ct_bytes).unwrap();
        } else {
            std::io::Write::write_all(&mut w, &data).unwrap();
        }
    }
    for (name, data) in extra {
        w.start_file(*name, opts).unwrap();
        std::io::Write::write_all(&mut w, data).unwrap();
    }
    w.finish().unwrap();
}

/// Default-typed main part (PR #558 review): when `/visio/document.xml`
/// gets its type from `<Default Extension="xml" .../>` with no Override,
/// a same-kind save leaves `[Content_Types].xml` byte-identical, while
/// converting to `.vstx` adds an Override without altering the Default
/// for other `.xml` parts.
#[test]
fn default_typed_main_part_roundtrips_unchanged_and_converts_via_override() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base.vsdx");
    let fresh = vsdx::model::Document {
        doc_part: "visio/document.xml".into(),
        pages_part: "visio/pages/pages.xml".into(),
        pages: vec![vsdx::model::Page {
            id: 0,
            name: "Page-1".into(),
            part: "visio/pages/page1.xml".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    vsdx::write::save(&fresh, &base).unwrap();

    // Manifest that types visio/document.xml strictly via Default Extension="xml".
    let default_ct = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
            r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
            r#"<Default Extension="xml" ContentType="{}"/>"#,
            r#"<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>"#,
            r#"<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>"#,
            r#"<Override PartName="/visio/windows.xml" ContentType="application/vnd.ms-visio.windows+xml"/>"#,
            r#"</Types>"#
        ),
        vsdx::opc::CT_DRAWING_MAIN,
    );
    let src = tmp.path().join("default_typed.vsdx");
    rewrite_manifest(&base, &src, default_ct.as_bytes(), &[]);

    let mut doc = vsdx::parse::parse(&src).unwrap();
    assert_eq!(
        doc.main_content_type.as_deref(),
        Some(vsdx::opc::CT_DRAWING_MAIN)
    );

    // Same-kind round-trip must NOT add a spurious Override.
    let same = tmp.path().join("same.vsdx");
    vsdx::write::save(&doc, &same).unwrap();
    let same_pkg = vsdx::Package::open(&same).unwrap();
    assert_eq!(
        same_pkg.part("[Content_Types].xml").unwrap(),
        default_ct.as_bytes(),
        "same-kind save left the Default-typed manifest byte-identical"
    );

    // Converting to template adds an Override for document.xml and keeps the xml Default intact.
    doc.main_content_type = Some(vsdx::opc::CT_TEMPLATE_MAIN.into());
    let tpl = tmp.path().join("converted.vstx");
    vsdx::write::save(&doc, &tpl).unwrap();
    let tpl_pkg = vsdx::Package::open(&tpl).unwrap();
    assert_eq!(
        tpl_pkg.content_type_of("visio/document.xml").as_deref(),
        Some(vsdx::opc::CT_TEMPLATE_MAIN)
    );
    assert_eq!(
        tpl_pkg.content_type_of("visio/other.xml").as_deref(),
        Some(vsdx::opc::CT_DRAWING_MAIN),
        "existing xml Default remained untouched for other .xml parts"
    );
}

/// Surgical main-kind conversion (PR #558 review):
/// - preserves incomplete entries and foreign-namespace Defaults instead of
///   rebuilding and dropping them;
/// - fails cleanly BEFORE creating the file when a conversion cannot be
///   applied (e.g. non-UTF-8 manifest or unrecognized Types root needing an
///   Override), while keeping same-kind saves working.
#[test]
fn main_kind_conversion_preserves_unrelated_declarations_and_fails_when_unwritable() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base.vsdx");
    let fresh = vsdx::model::Document {
        doc_part: "visio/document.xml".into(),
        pages_part: "visio/pages/pages.xml".into(),
        pages: vec![vsdx::model::Page {
            id: 0,
            name: "Page-1".into(),
            part: "visio/pages/page1.xml".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    vsdx::write::save(&fresh, &base).unwrap();

    // 1. Valid main Override + incomplete <Override PartName="/unused.xml"/> +
    //    unprefixed foreign-namespace <Default xmlns="urn:other" Extension="png" .../>.
    let tricky_ct = format!(
        concat!(
            "\u{feff}",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types">"#,
            r#"<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
            r#"<ct:Default Extension="xml" ContentType="application/xml"/>"#,
            r#"<Default xmlns="urn:other" Extension="png" ContentType="image/png"/>"#,
            r#"<ct:Override PartName="/unused.xml"/>"#,
            r#"<ct:Override PartName='/visio/document.xml' ContentType='{}' />"#,
            r#"<ct:Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>"#,
            r#"<ct:Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>"#,
            r#"<ct:Override PartName="/visio/windows.xml" ContentType="application/vnd.ms-visio.windows+xml"/>"#,
            r#"</ct:Types>"#
        ),
        vsdx::opc::CT_DRAWING_MAIN,
    );
    let tricky = tmp.path().join("tricky.vsdx");
    rewrite_manifest(
        &base,
        &tricky,
        tricky_ct.as_bytes(),
        &[("visio/media/image1.png", b"\x89PNG\r\n\x1a\n")],
    );
    let mut doc = vsdx::parse::parse(&tricky).unwrap();
    doc.main_content_type = Some(vsdx::opc::CT_TEMPLATE_MAIN.into());
    let tricky_tpl = tmp.path().join("tricky.vstx");
    vsdx::write::save(&doc, &tricky_tpl).unwrap();
    let pkg = vsdx::Package::open(&tricky_tpl).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/document.xml").as_deref(),
        Some(vsdx::opc::CT_TEMPLATE_MAIN),
        "surgical rewrite updated the prefixed single-quoted main Override"
    );
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "foreign-namespace Default survived conversion"
    );
    let ct_out = std::str::from_utf8(pkg.part("[Content_Types].xml").unwrap()).unwrap();
    assert!(
        ct_out.contains(r#"<ct:Override PartName="/unused.xml"/>"#),
        "unrelated incomplete Override survived untouched"
    );

    // 2. Non-UTF-8 manifest: same-kind save succeeds untouched; cross-kind
    //    conversion fails BEFORE creating the output file.
    let mut latin1_ct = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><!-- "#,
    )
    .as_bytes()
    .to_vec();
    latin1_ct.push(0xFF);
    latin1_ct.extend_from_slice(
        format!(
            concat!(
                r#" -->"#,
                r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
                r#"<Default Extension="xml" ContentType="application/xml"/>"#,
                r#"<Override PartName="/visio/document.xml" ContentType="{}"/>"#,
                r#"<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>"#,
                r#"<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>"#,
                r#"<Override PartName="/visio/windows.xml" ContentType="application/vnd.ms-visio.windows+xml"/>"#,
                r#"</Types>"#
            ),
            vsdx::opc::CT_DRAWING_MAIN,
        )
        .as_bytes(),
    );
    let non_utf8 = tmp.path().join("non_utf8.vsdx");
    rewrite_manifest(&base, &non_utf8, &latin1_ct, &[]);
    let mut doc2 = vsdx::parse::parse(&non_utf8).unwrap();
    let same2 = tmp.path().join("non_utf8_same.vsdx");
    vsdx::write::save(&doc2, &same2).unwrap();
    assert_eq!(
        vsdx::Package::open(&same2)
            .unwrap()
            .part("[Content_Types].xml")
            .unwrap(),
        latin1_ct.as_slice(),
        "same-kind save succeeded and left non-UTF-8 manifest intact"
    );
    doc2.main_content_type = Some(vsdx::opc::CT_TEMPLATE_MAIN.into());
    let fail_out = tmp.path().join("non_utf8_fail.vstx");
    assert!(
        vsdx::write::save(&doc2, &fail_out).is_err(),
        "cross-kind conversion must fail when manifest cannot be safely updated"
    );
    assert!(
        !fail_out.exists(),
        "failed conversion must not publish/create the target file"
    );

    // 3. Unrecognized Types root (no OPC xmlns) with Default-typed main part:
    //    same-kind succeeds, conversion requiring a new Override fails cleanly.
    let no_ns_ct = format!(
        concat!(
            r#"<Types>"#,
            r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
            r#"<Default Extension="xml" ContentType="{}"/>"#,
            r#"<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>"#,
            r#"<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>"#,
            r#"<Override PartName="/visio/windows.xml" ContentType="application/vnd.ms-visio.windows+xml"/>"#,
            r#"</Types>"#
        ),
        vsdx::opc::CT_DRAWING_MAIN,
    );
    let no_ns = tmp.path().join("no_ns.vsdx");
    rewrite_manifest(&base, &no_ns, no_ns_ct.as_bytes(), &[]);
    let mut doc3 = vsdx::parse::parse(&no_ns).unwrap();
    let same3 = tmp.path().join("no_ns_same.vsdx");
    vsdx::write::save(&doc3, &same3).unwrap();
    doc3.main_content_type = Some(vsdx::opc::CT_TEMPLATE_MAIN.into());
    let fail_out3 = tmp.path().join("no_ns_fail.vstx");
    assert!(
        vsdx::write::save(&doc3, &fail_out3).is_err(),
        "conversion must fail when a new Override cannot be spliced into an unrecognized root"
    );
    assert!(!fail_out3.exists());
}

/// PR #558 review: a drawing WITHOUT a Windows Override whose retained PNG
/// is typed by an unprefixed `<Default xmlns="urn:other" .../>` must not
/// lose that PNG binding during `ensure_visio_parts` when Save As `.vstx`
/// converts the package kind.
#[test]
fn foreign_namespace_default_survives_conversion_without_windows_override() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base.vsdx");
    let fresh = vsdx::model::Document {
        doc_part: "visio/document.xml".into(),
        pages_part: "visio/pages/pages.xml".into(),
        pages: vec![vsdx::model::Page {
            id: 0,
            name: "Page-1".into(),
            part: "visio/pages/page1.xml".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    vsdx::write::save(&fresh, &base).unwrap();

    // No Windows Override: ensure_visio_parts wants to add windows.xml,
    // and must decline rebuilding rather than dropping the foreign PNG Default.
    let ct_no_win = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
            r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
            r#"<Default Extension="xml" ContentType="application/xml"/>"#,
            r#"<Default xmlns="urn:other" Extension="png" ContentType="image/png"/>"#,
            r#"<Override PartName="/visio/document.xml" ContentType="{}"/>"#,
            r#"<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>"#,
            r#"<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>"#,
            r#"</Types>"#
        ),
        vsdx::opc::CT_DRAWING_MAIN,
    );
    let src = tmp.path().join("no_win_foreign_png.vsdx");
    rewrite_manifest(
        &base,
        &src,
        ct_no_win.as_bytes(),
        &[("visio/media/image1.png", b"\x89PNG\r\n\x1a\n")],
    );

    let mut doc = vsdx::parse::parse(&src).unwrap();
    doc.main_content_type = Some(vsdx::opc::CT_TEMPLATE_MAIN.into());
    let out = tmp.path().join("converted.vstx");
    vsdx::write::save(&doc, &out).unwrap();
    let pkg = vsdx::Package::open(&out).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/document.xml").as_deref(),
        Some(vsdx::opc::CT_TEMPLATE_MAIN),
        "main part was converted to template.main+xml"
    );
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "foreign-namespace PNG Default survived across ensure_visio_parts + conversion"
    );
}

/// PR #558 review: when `visio/document.xml` has conflicting folded
/// Overrides (`/Visio/document.xml` vs `/visio/Document.xml`), Save As
/// `.vstx` must not take the no-edit path even if HashMap iteration
/// happened to hit the template entry first — every folded match is
/// unified so every later open reads `template.main+xml`.
#[test]
fn conflicting_folded_main_overrides_are_unified_on_conversion() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("base.vsdx");
    let fresh = vsdx::model::Document {
        doc_part: "visio/document.xml".into(),
        pages_part: "visio/pages/pages.xml".into(),
        pages: vec![vsdx::model::Page {
            id: 0,
            name: "Page-1".into(),
            part: "visio/pages/page1.xml".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    vsdx::write::save(&fresh, &base).unwrap();

    let conflicting_ct = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
            r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
            r#"<Default Extension="xml" ContentType="application/xml"/>"#,
            r#"<Override PartName="/Visio/document.xml" ContentType="{}"/>"#,
            r#"<Override PartName="/visio/Document.xml" ContentType="{}"/>"#,
            r#"<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>"#,
            r#"<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>"#,
            r#"<Override PartName="/visio/windows.xml" ContentType="application/vnd.ms-visio.windows+xml"/>"#,
            r#"</Types>"#
        ),
        vsdx::opc::CT_TEMPLATE_MAIN,
        vsdx::opc::CT_DRAWING_MAIN,
    );
    let src = tmp.path().join("conflicting_folded.vsdx");
    rewrite_manifest(&base, &src, conflicting_ct.as_bytes(), &[]);

    let mut doc = vsdx::parse::parse(&src).unwrap();
    doc.main_content_type = Some(vsdx::opc::CT_TEMPLATE_MAIN.into());
    let out = tmp.path().join("unified.vstx");
    vsdx::write::save(&doc, &out).unwrap();
    let pkg = vsdx::Package::open(&out).unwrap();
    let ct_xml = std::str::from_utf8(pkg.part("[Content_Types].xml").unwrap()).unwrap();
    assert!(
        !ct_xml.contains(vsdx::opc::CT_DRAWING_MAIN),
        "conflicting drawing.main+xml Override was rewritten, not left behind: {ct_xml}"
    );
    assert_eq!(
        pkg.content_type_of("visio/document.xml").as_deref(),
        Some(vsdx::opc::CT_TEMPLATE_MAIN),
        "reopened package unambiguously declares template.main+xml"
    );
}

/// The #616 writer backstop: a hand-built model carrying a character
/// XML 1.0 cannot encode must not save silently — `build_parts`
/// refuses BEFORE any file is written, naming the character, instead
/// of producing a package every conforming processor rejects. The
/// command-layer doors (dc-core's `xml_text_doors` suite) refuse the
/// same class at the edit; this is the defense in depth behind them.
#[test]
fn save_refuses_a_model_carrying_an_xml_illegal_character() {
    let tmp = tempfile::tempdir().unwrap();
    let src = write_package(tmp.path());
    let mut doc = vsdx::parse::parse(&src).unwrap();

    // The C0 control class: U+0001 in a shape's raw text — the field
    // the writer emits verbatim inside `<Text>` (what SetText leaves
    // in `text_raw`).
    let sh = doc.pages.first_mut().unwrap().shapes.first_mut().unwrap();
    sh.sheet.text_raw = Some("bad \u{1} char".into());
    let out = tmp.path().join("ctrl.vsdx");
    let err = vsdx::write::save(&doc, &out).unwrap_err();
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );
    assert!(!out.exists(), "nothing was written");

    // The noncharacter class: U+FFFE in a cell VALUE attribute.
    let mut doc = vsdx::parse::parse(&src).unwrap();
    let sh = doc.pages.first_mut().unwrap().shapes.first_mut().unwrap();
    sh.sheet
        .set_cell("Comment", vsdx::Cell::value("x\u{FFFE}y"));
    let out = tmp.path().join("nonchar.vsdx");
    let err = vsdx::write::save(&doc, &out).unwrap_err();
    assert!(
        err.to_string().contains("U+FFFE"),
        "the refusal names the character: {err}"
    );
    assert!(!out.exists(), "nothing was written");

    // The refusal is the save path's, not the package's: the same
    // document without the illegal character saves cleanly.
    let mut doc = vsdx::parse::parse(&src).unwrap();
    let sh = doc.pages.first_mut().unwrap().shapes.first_mut().unwrap();
    sh.sheet.text_raw = Some("fine \t\n\r text".into());
    let out = tmp.path().join("clean.vsdx");
    vsdx::write::save(&doc, &out).expect("legal control characters save");
}

/// CodeRabbit on #616: a UTF-16 part is LEGAL XML 1.0 (the BOM is
/// required and present), and an unmodeled part like
/// `customXml/item1.xml` round-trips byte-for-byte — its ordinary
/// 0x00 markup bytes are not forbidden controls, and the backstop
/// must judge decoded characters, not raw bytes.
#[test]
fn a_utf16_part_roundtrips_and_the_backstop_judges_characters(
) -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir().unwrap();
    let src = write_package(tmp.path());
    let with16 = tmp.path().join("utf16.vsdx");
    {
        let mut src_zip = zip::ZipArchive::new(std::fs::File::open(&src).unwrap()).unwrap();
        let file = std::fs::File::create(&with16).unwrap();
        let mut w = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for i in 0..src_zip.len() {
            let mut f = src_zip.by_index(i)?;
            let name = f.name()?.into_owned();
            w.start_file(name.as_str(), opts)?;
            std::io::copy(&mut f, &mut w).unwrap();
        }
        let mut xml = Vec::new();
        xml.extend_from_slice(&[0xFF, 0xFE]); // UTF-16LE BOM
        for u in "<root xmlns=\"urn:t\">hello</root>".encode_utf16() {
            xml.extend_from_slice(&u.to_le_bytes());
        }
        w.start_file("customXml/item1.xml", opts).unwrap();
        w.write_all(&xml).unwrap();
        w.finish().unwrap();
    }
    let doc = vsdx::parse::parse(&with16).unwrap();
    let out = tmp.path().join("utf16-out.vsdx");
    vsdx::write::save(&doc, &out).expect("a UTF-16 part is legal XML and round-trips");
    let pkg = vsdx::Package::open(&out).unwrap();
    let part = pkg
        .part("customXml/item1.xml")
        .expect("the part is retained");
    assert_eq!(&part[..2], &[0xFF, 0xFE], "the BOM survives verbatim");
    Ok(())
}

/// CodeRabbit on #616: the extension check is case-insensitive — a
/// part spelling `.XML` in caps (the writer preserves a source part's
/// own spelling) must not slip the scan past a case-sensitive match.
#[test]
fn the_backstop_matches_xml_extensions_case_insensitively() {
    use vsdx::model::*;
    let sheet = Sheet {
        text_raw: Some("bad \u{1} text".into()),
        ..Sheet::default()
    };
    let doc = vsdx::Document {
        doc_part: "visio/document.xml".into(),
        pages_part: "visio/pages/pages.xml".into(),
        pages: vec![Page {
            id: 0,
            name: "Page-1".into(),
            part: "visio/pages/Page1.XML".into(),
            shapes: vec![Shape {
                id: 1,
                type_: Some("Shape".into()),
                sheet,
                ..Shape::default()
            }],
            ..Page::default()
        }],
        ..vsdx::Document::default()
    };
    let tmp = tempfile::tempdir().unwrap();
    let err = vsdx::write::save(&doc, &tmp.path().join("caps.vsdx")).unwrap_err();
    assert!(
        err.to_string().contains("U+0001"),
        "the uppercase part is scanned too: {err}"
    );
}

/// CodeRabbit (PR #646 round 2): the scan follows the MODELED role,
/// not just the extension — build_parts serializes a page at whatever
/// name its model carries (a hand-built `page1.dat` is still XML on
/// the wire), so an illegal character under a non-XML name must
/// refuse too, and legal content under such a name must save.
#[test]
fn the_backstop_scans_modeled_parts_whatever_the_extension() {
    use vsdx::model::*;
    let page = |text_raw: Option<&str>| {
        let sheet = Sheet {
            text_raw: text_raw.map(|t| t.to_string()),
            ..Sheet::default()
        };
        vsdx::Document {
            doc_part: "visio/document.xml".into(),
            pages_part: "visio/pages/pages.xml".into(),
            pages: vec![Page {
                id: 0,
                name: "Page-1".into(),
                part: "visio/pages/Page1.dat".into(),
                shapes: vec![Shape {
                    id: 1,
                    type_: Some("Shape".into()),
                    sheet,
                    ..Shape::default()
                }],
                ..Page::default()
            }],
            ..vsdx::Document::default()
        }
    };
    let tmp = tempfile::tempdir().unwrap();
    let err =
        vsdx::write::save(&page(Some("bad \u{1} text")), &tmp.path().join("dat.vsdx")).unwrap_err();
    assert!(
        err.to_string().contains("U+0001"),
        "the modeled part is scanned whatever its extension: {err}"
    );
    let out = tmp.path().join("dat-clean.vsdx");
    vsdx::write::save(&page(Some("fine")), &out).expect("legal content under .dat saves");
}

/// #616 review (PR #646): a verbatim `text_raw` spelling a character
/// REFERENCE the spec forbids (`bad &#1;`) must refuse too — every
/// byte of the spelling is a legal character, but a conforming
/// processor resolving the reference hits an ill-formed character.
/// Legal spellings stay saveable: a real tab reference, the escaped
/// form (`&amp;#1;` is literal text), and the spelling inside CDATA
/// or a comment (also literal, never an active reference).
#[test]
fn the_backstop_judges_character_references() {
    let tmp = tempfile::tempdir().unwrap();
    let src = write_package(tmp.path());
    let doc_with_raw = |raw: &str| -> vsdx::Document {
        let mut doc = vsdx::parse::parse(&src).unwrap();
        let sh = doc.pages.first_mut().unwrap().shapes.first_mut().unwrap();
        sh.sheet.text_raw = Some(raw.into());
        doc
    };

    for (raw, u) in [
        ("bad &#1; tail", "U+0001"),
        ("&#x1F; control", "U+001F"),
        ("nonchar &#xFFFF; ref", "U+FFFF"),
        // Surrogates and values past U+10FFFF are unspellable
        // characters too — XML forbids referencing them.
        ("surrogate &#xD800; ref", "U+D800"),
        ("out of range &#x110000; ref", "U+110000"),
    ] {
        let out = tmp.path().join("ref.vsdx");
        let err = vsdx::write::save(&doc_with_raw(raw), &out).unwrap_err();
        assert!(err.to_string().contains(u), "{raw}: {err}");
        assert!(!out.exists(), "{raw}: nothing was written");
    }

    for raw in [
        "tab &#9; inside",
        "escaped &amp;#1; stays text",
        "cdata <![CDATA[bad &#1;]]> tail",
        "note <!-- &#1; --> tail",
    ] {
        let out = tmp.path().join("ok.vsdx");
        vsdx::write::save(&doc_with_raw(raw), &out)
            .unwrap_or_else(|e| panic!("{raw} must stay saveable: {e}"));
    }
}
