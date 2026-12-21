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

use dc_core::datalink::import;
use dc_core::datalink::link_data_row;
use dc_core::datalink::refresh;
use dc_core::datalink::RefreshMode;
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

/// The W2.5 fixture page: nine shapes covering the matcher's whole
/// decision surface, all keying `Step_ID` against the same two-row
/// recordset (`linked_doc` embeds it below) —
///
/// - 1: canonical `Property` row, Value 100 → row 1;
/// - 2: canonical `Property` row, Value 200 → row 2;
/// - 3: canonical `Property` row, Value 999 → matches no row;
/// - 4: no shape data at all → no field;
/// - 5: a group with no shape data of its own (its sub-shapes are
///   the candidates) → no field;
/// - 6: SUB-shape of 5, Value 100 → row 1 again (one row → many
///   shapes, through the group tree);
/// - 7: SUB-shape of 5, empty Value → not a key;
/// - 8: legacy `Prop` spelling, Value 200 → row 2 (#433 read);
/// - 9: canonical `Property` row with `Del='1'` beside a live legacy
///   `Prop` row — the tombstone claims the name and hides the legacy
///   row (#293), so NO match.
const PAGE1_AUTO: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Section N='Property'>
    <Row N='Step_ID'><Cell N='Value' V='100'/></Row>
  </Section>
</Shape>
<Shape ID='2' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='2'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Section N='Property'>
    <Row N='Step_ID'><Cell N='Value' V='200'/></Row>
  </Section>
</Shape>
<Shape ID='3' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='6'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Section N='Property'>
    <Row N='Step_ID'><Cell N='Value' V='999'/></Row>
  </Section>
</Shape>
<Shape ID='4' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='3'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
</Shape>
<Shape ID='5' Type='Group' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='2'/><Cell N='PinY' V='2'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='2'/>
  <Shapes>
    <Shape ID='6' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
      <Cell N='PinX' V='1'/><Cell N='PinY' V='1'/>
      <Cell N='Width' V='0.5'/><Cell N='Height' V='0.5'/>
      <Section N='Property'>
        <Row N='Step_ID'><Cell N='Value' V='100'/></Row>
      </Section>
    </Shape>
    <Shape ID='7' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
      <Cell N='PinX' V='1.5'/><Cell N='PinY' V='1'/>
      <Cell N='Width' V='0.5'/><Cell N='Height' V='0.5'/>
      <Section N='Property'>
        <Row N='Step_ID'><Cell N='Value' V=''/></Row>
      </Section>
    </Shape>
  </Shapes>
</Shape>
<Shape ID='8' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='6'/><Cell N='PinY' V='3'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Section N='Prop'>
    <Row N='Step_ID'><Cell N='Value' V='200'/></Row>
  </Section>
</Shape>
<Shape ID='9' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='1'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Section N='Property'>
    <Row N='Step_ID' Del='1'><Cell N='Value' V='100'/></Row>
  </Section>
  <Section N='Prop'>
    <Row N='Step_ID'><Cell N='Value' V='200'/></Row>
  </Section>
</Shape>
</Shapes>
</PageContents>"#;

fn write_fixture(path: &std::path::Path) {
    write_fixture_with(path, PAGE1);
}

/// `write_fixture` with the page part swapped — the auto-link tests'
/// shapes carry the `Step_ID` rows the match runs on.
fn write_fixture_with(path: &std::path::Path, page1: &str) {
    write_fixture_with_extra(path, page1, &[]);
}

/// `write_fixture_with` plus extra parts — an unmodeled data part's
/// presence is the refusal contract's, not the parser's.
fn write_fixture_with_extra(path: &std::path::Path, page1: &str, extra: &[(&str, &str)]) {
    let file = std::fs::File::create(path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    let base: [(&str, &str); 7] = [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", ROOT_RELS),
        ("visio/document.xml", DOCUMENT),
        ("visio/_rels/document.xml.rels", DOC_RELS),
        ("visio/pages/pages.xml", PAGES),
        ("visio/pages/_rels/pages.xml.rels", PAGES_RELS),
        ("visio/pages/page1.xml", page1),
    ];
    for (name, data) in base.into_iter().chain(extra.iter().copied()) {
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
    linked_doc_with(PAGE1)
}

/// `linked_doc` with the fixture's page part swapped (the W2.5
/// matcher's shapes).
fn linked_doc_with(page1: &str) -> (Editor, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture_with(&fixture, page1);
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

/// A second recordset keyed by a different field — the two-recordset
/// one-shot's sparring partner (CodeRabbit round on W2.9c).
fn asset_recordset() -> dc_data::Recordset {
    dc_data::Recordset::build(
        "assets".into(),
        vec!["AssetID".into(), "Status".into()],
        vec![vec![
            dc_data::Value::String("A7".into()),
            dc_data::Value::String("Live".into()),
        ]],
    )
    .unwrap()
}

/// One standalone W2.2 authoring's parsed `data_parts`.
fn staged_parts_of(rs: &dc_data::Recordset, key: &str, stamp: &str) -> vsdx::model::DataParts {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let mut ed = Editor::open(&fixture).unwrap();
    let authored = dc_data::author(rs, Some(key), stamp).unwrap();
    ed.doc.authored_data = Some(vsdx::AuthoredDataParts {
        recordsets_xml: authored.recordsets_xml,
        cache_xml: authored.cache_xml,
    });
    let embedded = tmp.path().join("embedded.vsdx");
    ed.save_as(&embedded).unwrap();
    Editor::open(&embedded)
        .unwrap()
        .doc
        .data_parts
        .expect("the embedded data parts parse (W2.3)")
}

/// The staged model of one standalone W2.2 authoring — the parsed
/// `data_parts` of the embedded file, plus that file's path (the
/// byte-parity reference): exactly what `dc::data::author_data_parts`
/// hands the UI (#604 W2.9a's seam shape, built here with the
/// crate's own dev-dependency).
fn staged_parts() -> (
    vsdx::model::DataParts,
    std::path::PathBuf,
    tempfile::TempDir,
) {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let mut ed = Editor::open(&fixture).unwrap();
    let authored = dc_data::author(&recordset(), Some("Step_ID"), "2026-12-20T00:00:00").unwrap();
    ed.doc.authored_data = Some(vsdx::AuthoredDataParts {
        recordsets_xml: authored.recordsets_xml,
        cache_xml: authored.cache_xml,
    });
    let embedded = tmp.path().join("embedded.vsdx");
    ed.save_as(&embedded).unwrap();
    let parts = Editor::open(&embedded)
        .unwrap()
        .doc
        .data_parts
        .expect("the embedded data parts parse (W2.3)");
    (parts, embedded, tmp)
}

/// A package carrying ONLY the unmodeled connections part still
/// counts as carrying data parts — the graft's refusal reads the
/// package, not the model (CodeRabbit round on PR #614: the parser
/// deliberately leaves `connections.xml` unmodeled until W3.3, so
/// `doc.data_parts` is `None` while the stored part stands).
#[test]
fn import_refuses_a_connections_only_package() {
    let (staged, _, _keep) = staged_parts();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture_with_extra(
        &fixture,
        PAGE1,
        &[(
            "visio/data/connections.xml",
            r#"<DataConnections xmlns="http://schemas.microsoft.com/office/visio/2012/main"></DataConnections>"#,
        )],
    );
    let mut ed = Editor::open(&fixture).unwrap();
    assert!(
        ed.doc.data_parts.is_none(),
        "the connections part stays unmodeled (W3.3 owns it)"
    );
    // Planning reads the MODEL (no data parts there — the refusal is
    // the graft's, at apply): the package-level check is what stands
    // between the stored part and the write.
    let cmd = import(&ed.doc, &staged).unwrap();
    let err = match ed.apply(cmd) {
        Ok(_) => panic!("the graft applied onto a data-carrying package"),
        Err(e) => format!("{e:#}"),
    };
    assert!(
        err.contains("already carries data-linking parts"),
        "the refusal's own words: {err}"
    );
    assert!(ed.doc.data_parts.is_none(), "nothing landed");
}

/// The staged cache's destination is the graft's to guard: a staged
/// model naming a part the target already carries is REFUSED, not
/// replaced — the undo receipt is live-state only, and a reopen of a
/// saved output could not recover the target's bytes (CodeRabbit
/// architecture round on PR #614; the ribbon path's fixed cache name
/// is already covered by the data-parts refusal).
#[test]
fn import_refuses_an_occupied_cache_destination() {
    let (mut staged, _, _keep) = staged_parts();
    let occupied = "visio/pages/page1.xml";
    staged.caches[0].part = occupied.into();
    staged.recordsets[0].cache_part = Some(occupied.into());
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let mut ed = Editor::open(&fixture).unwrap();
    let cmd = import(&ed.doc, &staged).unwrap();
    let err = match ed.apply(cmd) {
        Ok(_) => panic!("the graft replaced an occupied part"),
        Err(e) => format!("{e:#}"),
    };
    assert!(
        err.contains("already carries a part at visio/pages/page1.xml"),
        "the refusal's own words: {err}"
    );
    // The occupied part still carries its own bytes.
    let page = ed
        .doc
        .package
        .as_ref()
        .unwrap()
        .part(occupied)
        .unwrap()
        .to_vec();
    assert_eq!(page, PAGE1.as_bytes(), "the page part stands untouched");
}

/// The stored cache destination and the container's relationship
/// target must agree: a staged cache OUTSIDE the container's
/// directory round-trips through its ../-relative target, so the
/// reopened package still models the snapshot (CodeRabbit
/// architecture round on PR #614 — a bare basename resolved into the
/// container's own directory and the cache went missing on reopen).
#[test]
fn import_wires_a_non_sibling_cache_target_consistently() {
    let (mut staged, _, _keep) = staged_parts();
    let elsewhere = "visio/custom/alt-cache.xml";
    staged.caches[0].part = elsewhere.into();
    staged.recordsets[0].cache_part = Some(elsewhere.into());
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let mut ed = Editor::open(&fixture).unwrap();
    let cmd = import(&ed.doc, &staged).unwrap();
    ed.apply(cmd).unwrap();
    let out = tmp.path().join("elsewhere.vsdx");
    ed.save_as(&out).unwrap();

    let reopened = Editor::open(&out).unwrap();
    let parts = reopened.doc.data_parts.as_ref().unwrap();
    assert_eq!(
        parts.recordsets[0].cache_part.as_deref(),
        Some(elsewhere),
        "the reopened container's relationship resolved to the stored part"
    );
    assert!(
        parts.caches.iter().any(|c| c.part == elsewhere),
        "the snapshot cache is modeled where it was stored"
    );
    // And the engine can still work it: the link resolves a row.
    link_data_row(
        &reopened.doc,
        1,
        "100",
        Scope::parse("page:0/shape:1").unwrap(),
    )
    .unwrap();
}

/// A staged model built in code (`part == ""`) or under a foreign
/// name still lands with its container re-serializable: the graft
/// normalizes the installed model's `part` to the one it wrote
/// (CodeRabbit round on PR #614).
#[test]
fn import_normalizes_the_installed_containers_part() {
    let (mut staged, _, _keep) = staged_parts();
    staged.part = String::new();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let mut ed = Editor::open(&fixture).unwrap();
    let cmd = import(&ed.doc, &staged).unwrap();
    ed.apply(cmd).unwrap();
    assert_eq!(
        ed.doc.data_parts.as_ref().unwrap().part,
        "visio/data/recordsets.xml",
        "the installed model names the part the graft wrote"
    );
    // And a later edit re-serializes the container through the model,
    // not the graft-time bytes: link a row, save, and the saved
    // package's container carries the link's RowMap.
    let link = link_data_row(&ed.doc, 1, "100", Scope::parse("page:0/shape:1").unwrap()).unwrap();
    ed.apply(link).unwrap();
    let out = tmp.path().join("normalized.vsdx");
    ed.save_as(&out).unwrap();
    let container = part_text(&out, "visio/data/recordsets.xml");
    assert!(
        container.contains("RowMap"),
        "the saved container re-serialized from the model"
    );
}

/// #604 W2.9a: the import grafts the staged recordset into an OPEN
/// package — model, parts, and wiring — writes on save exactly what
/// the standalone W2.2 embed wrote, and ONE undo removes the batch:
/// the parts gone, the rels and manifest back to their before-bytes.
#[test]
fn import_grafts_into_an_open_package_and_one_undo_removes_the_batch() {
    let (staged, embedded, _keep) = staged_parts();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let mut ed = Editor::open(&fixture).unwrap();
    assert!(
        ed.doc.data_parts.is_none(),
        "the bare fixture carries no data parts"
    );
    let rels_before = ed
        .doc
        .package
        .as_ref()
        .unwrap()
        .part("visio/_rels/document.xml.rels")
        .unwrap()
        .to_vec();
    let manifest_before = ed
        .doc
        .package
        .as_ref()
        .unwrap()
        .part("[Content_Types].xml")
        .unwrap()
        .to_vec();

    let cmd = import(&ed.doc, &staged).unwrap();
    let (label, _) = ed.apply(cmd).unwrap();
    assert!(label.contains("import recordset steps"), "{label}");

    // The model landed, live in-session.
    let data = ed.doc.data_parts.as_ref().unwrap();
    assert_eq!(data.recordsets.len(), 1);
    assert_eq!(data.recordsets[0].name.as_deref(), Some("steps"));
    assert_eq!(
        data.caches
            .iter()
            .find(|c| c.part == data.recordsets[0].cache_part.as_deref().unwrap())
            .unwrap()
            .rows
            .len(),
        2,
        "the cache carries both rows"
    );

    // A save writes the parts — canonically identical to the
    // standalone W2.2 embed's own model (the graft serializes from
    // the same parsed model; raw bytes differ only where the W2.2
    // author writes a self-closed tag the canonical serializer
    // expands, the W2.3 stance).
    let saved = tmp.path().join("imported.vsdx");
    ed.save_as(&saved).unwrap();
    let embedded_parts = Editor::open(&embedded).unwrap().doc.data_parts.unwrap();
    assert_eq!(
        part_text(&saved, "visio/data/recordsets.xml"),
        vsdx::write::data_recordsets_xml(&embedded_parts),
        "the grafted container matches the standalone embed's model"
    );
    assert_eq!(
        part_text(&saved, "visio/data/recordset1.xml"),
        vsdx::write::ado_cache_xml(&embedded_parts.caches[0]),
        "the grafted cache matches the standalone embed's model"
    );
    // And the saved file re-opens with the parts modeled.
    assert!(
        Editor::open(&saved).unwrap().doc.data_parts.is_some(),
        "the imported package re-opens with modeled data parts"
    );

    // One undo removes the batch: model gone, parts gone, wiring
    // back to its before-bytes — a save writes no data parts.
    ed.undo().unwrap();
    assert!(ed.doc.data_parts.is_none());
    let pkg = ed.doc.package.as_ref().unwrap();
    assert!(pkg.part("visio/data/recordsets.xml").is_none());
    assert!(pkg.part("visio/data/recordset1.xml").is_none());
    assert!(pkg.part("visio/data/_rels/recordsets.xml.rels").is_none());
    assert_eq!(
        pkg.part("visio/_rels/document.xml.rels").unwrap(),
        rels_before.as_slice(),
        "undo restores the document rels byte-identically"
    );
    assert_eq!(
        pkg.part("[Content_Types].xml").unwrap(),
        manifest_before.as_slice(),
        "undo restores the manifest byte-identically"
    );
    let undone = tmp.path().join("undone.vsdx");
    ed.save_as(&undone).unwrap();
    assert!(
        vsdx::Package::open(&undone)
            .unwrap()
            .part("visio/data/recordsets.xml")
            .is_none(),
        "the undone save carries no data parts"
    );

    // Redo re-lands the same batch.
    ed.redo().unwrap();
    assert!(ed.doc.data_parts.is_some());
}

/// A staged model whose recordset carries no `Rel` still grafts
/// connected: the graft gives it the authored reference (rId1), and
/// a save + re-open resolves the cache through it (CodeRabbit round
/// 1 on W2.9a — the sidecar must never name a part its own container
/// does not reference).
#[test]
fn import_gives_a_reiless_recordset_the_authored_reference() {
    let (mut staged, _embedded, _keep) = staged_parts();
    staged.recordsets[0].rel = None;
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let mut ed = Editor::open(&fixture).unwrap();
    let cmd = import(&ed.doc, &staged).unwrap();
    ed.apply(cmd).unwrap();
    let saved = tmp.path().join("imported.vsdx");
    ed.save_as(&saved).unwrap();
    let parts = Editor::open(&saved).unwrap().doc.data_parts.unwrap();
    assert_eq!(parts.recordsets.len(), 1);
    assert!(
        parts.recordsets[0].rel.is_some(),
        "the created Rel round-trips"
    );
    let cache = parts.recordsets[0].cache_part.as_ref().unwrap();
    assert_eq!(
        parts
            .caches
            .iter()
            .find(|c| &c.part == cache)
            .unwrap()
            .rows
            .len(),
        2,
        "the cache resolves through the created reference"
    );
}

/// #604 W2.9a's refusal: a document that already carries data parts
/// gets no merge — that is the exchange layer's (#605) — and no
/// history entry lands.
#[test]
fn import_refuses_a_document_that_already_carries_data_parts() {
    let (ed, _tmp) = linked_doc();
    let (staged, _embedded, _keep) = staged_parts();
    let err = match import(&ed.doc, &staged) {
        Err(e) => e,
        Ok(_) => panic!("the import must refuse a document that already carries data parts"),
    };
    assert!(
        format!("{err:#}").contains("already carries"),
        "the refusal names the merge: {err:#}"
    );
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

/// #32 W2.5 acceptance: the matcher walks every shape of every page
/// (sub-shapes included, document order), reads the matched row
/// through the dialog's claim order, and every hit is the full W2.4
/// batch — ONE undo step for the whole operation.
#[test]
fn auto_link_matches_by_key_as_one_undoable_batch() {
    let (mut ed, tmp) = linked_doc_with(PAGE1_AUTO);
    let plan = dc_core::datalink::auto_link(&ed.doc, 1, "Step_ID").unwrap();
    assert_eq!(plan.key_column, "Step_ID");

    // The match itself, in document (pre-)order: shapes 1, 2, 6, 8
    // link — the sub-shape through its group, the legacy `Prop`
    // spelling read like the dialog reads it.
    let hits: Vec<(i64, i64, &str)> = plan
        .linked
        .iter()
        .map(|h| (h.page, h.shape, h.key_value.as_str()))
        .collect();
    assert_eq!(
        hits,
        vec![(0, 1, "100"), (0, 2, "200"), (0, 6, "100"), (0, 8, "200")],
        "the matched pairs, document order"
    );
    assert_eq!(plan.linked[0].row_id, 1);
    assert_eq!(plan.linked[1].row_id, 2);

    // Everything examined but unmatched, with WHY: 999 matches no
    // row; 4 and the group 5 carry no row; 7's Value is empty; 9's
    // canonical tombstone hides its legacy live row.
    let misses: Vec<(i64, i64, Option<&str>)> = plan
        .unmatched
        .iter()
        .map(|(p, s, v)| (*p, *s, v.as_deref()))
        .collect();
    assert_eq!(
        misses,
        vec![
            (0, 3, Some("999")),
            (0, 4, None),
            (0, 5, None),
            (0, 7, Some("")),
            (0, 9, None),
        ],
        "the unlinked shapes and their field values"
    );

    // ONE apply is the whole link; the label says what it did.
    let (label, _) = ed.apply(plan.cmd).unwrap();
    assert!(
        label.contains("automatic link recordset 1 by Step_ID onto 4 shape(s)"),
        "{label}"
    );
    {
        let rs = &ed.doc.data_parts.as_ref().unwrap().recordsets[0];
        let maps: Vec<(i64, i64, i64)> = rs
            .row_maps
            .iter()
            .map(|m| (m.row_id, m.page_id, m.shape_id))
            .collect();
        assert_eq!(maps, vec![(1, 0, 1), (2, 0, 2), (1, 0, 6), (2, 0, 8)]);
        // One row → many shapes: row 1 placed twice, ONE value.
        let values: Vec<(i64, &str)> = rs
            .primary_key
            .as_ref()
            .unwrap()
            .row_values
            .iter()
            .map(|v| (v.row_id, v.value.as_str()))
            .collect();
        assert_eq!(values, vec![(1, "100"), (2, "200")]);
    }
    // The minted side landed on every matched shape, values keyed —
    // in whatever shape-data spelling the shape's rows live under
    // (#433: the legacy `Prop` shape's mints land in its `Prop`).
    for (shape_id, key) in [(1i64, "100"), (2, "200"), (6, "100"), (8, "200")] {
        let shape = ed
            .doc
            .pages
            .iter()
            .find(|p| p.id == 0)
            .unwrap()
            .shapes
            .iter()
            .flat_map(|s| std::iter::once(s).chain(s.sub_shapes.iter()))
            .find(|s| s.id == shape_id)
            .unwrap();
        let row = shape
            .sheet
            .shape_data_sections()
            .iter()
            .flat_map(|sec| sec.rows.iter())
            .find(|r| r.n.as_deref() == Some("_VisDM_Step_ID"))
            .expect("the minted key row");
        assert_eq!(row.cell("Value").unwrap().v.as_deref(), Some(key));
    }

    // Saved whole: the bindings and a minted row both serialize.
    let out = tmp.path().join("auto.vsdx");
    ed.save_as(&out).unwrap();
    let recordsets = part_text(&out, "visio/data/recordsets.xml");
    assert!(recordsets.contains("<RowMap RowID=\"1\" PageID=\"0\" ShapeID=\"1\"/>"));
    assert!(recordsets.contains("<RowMap RowID=\"1\" PageID=\"0\" ShapeID=\"6\"/>"));
    assert_eq!(recordsets.matches("<RowKeyValue").count(), 2);
    let page = part_text(&out, "visio/pages/page1.xml");
    assert!(page.contains("<Cell N=\"DataLinked\" V=\"1\"/>"));

    // ONE undo reverts the whole match — records and mints, both
    // halves of every link.
    let undone = ed.undo().unwrap().map(|(l, _)| l).unwrap();
    assert!(undone.contains("automatic link"), "{undone}");
    assert!(!ed.history.can_undo(), "exactly one undo step");
    let rs = &ed.doc.data_parts.as_ref().unwrap().recordsets[0];
    assert!(rs.row_maps.is_empty());
    assert!(rs.primary_key.as_ref().unwrap().row_values.is_empty());
    for shape_id in [1i64, 2, 6, 8] {
        let shape = ed
            .doc
            .pages
            .iter()
            .find(|p| p.id == 0)
            .unwrap()
            .shapes
            .iter()
            .flat_map(|s| std::iter::once(s).chain(s.sub_shapes.iter()))
            .find(|s| s.id == shape_id)
            .unwrap();
        assert!(
            !shape
                .sheet
                .shape_data_sections()
                .iter()
                .flat_map(|sec| sec.rows.iter())
                .any(|r| r.n.as_deref() == Some("_VisDM_Step_ID")),
            "shape {shape_id}'s minted row is gone"
        );
    }
}

/// The matcher's refusals pass through with the resolver's shape:
/// no data parts, an unknown recordset, a keyless recordset.
#[test]
fn auto_link_errors_name_the_miss() {
    // A package with NO data parts (the plain fixture, no embed).
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let ed = Editor::open(&fixture).unwrap();
    let err = dc_core::datalink::auto_link(&ed.doc, 1, "Step_ID")
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("no data-linking parts"), "{err}");

    let (ed, _tmp) = linked_doc_with(PAGE1_AUTO);
    let err = dc_core::datalink::auto_link(&ed.doc, 9, "Step_ID")
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("no data recordset with ID 9"), "{err}");

    // The empty match is a valid plan — nothing to apply, nothing
    // missed silently: everything examined lands in `unmatched`.
    let plan = dc_core::datalink::auto_link(&ed.doc, 1, "Nope").unwrap();
    assert!(plan.linked.is_empty());
    assert_eq!(plan.unmatched.len(), 9);
}

/// A fresh source for the fixture's two-column recordset: (Step_ID,
/// Name) pairs, `None` spelling the ADO null — the same mapping the
/// CLI driver renders dc-data rows into.
fn fresh(rows: &[(&str, Option<&str>)]) -> dc_core::datalink::FreshSource {
    dc_core::datalink::FreshSource {
        columns: vec!["Step_ID".into(), "Name".into()],
        rows: rows
            .iter()
            .map(|(k, n)| vec![Some((*k).into()), n.map(str::to_string)])
            .collect(),
    }
}

/// The W2.6 acceptance: edit the source → refresh updates the values
/// (cache AND every bound shape) → ONE undo reverts the batch
/// byte-identically; added/removed rows keep the bindings stable.
///
/// The scenario binds BOTH cached rows (shape 1 ← 200, shape 2 ←
/// 100), then refreshes with a source that changes 100, REMOVES 200
/// (a bound row — the stability contract's sharpest case), and adds
/// 300: the removed row's binding survives, its shape keeps the
/// last-written values, and the appended row lands on nothing.
#[test]
fn refresh_updates_values_and_undo_reverts_the_batch() {
    let (mut ed, tmp) = linked_doc();
    let scope1 = Scope::parse("page:0/shape:1").unwrap();
    let scope2 = Scope::parse("page:0/shape:2").unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "200", scope1).unwrap())
        .unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "100", scope2).unwrap())
        .unwrap();
    // The linked baseline — what an undone refresh must reproduce
    // byte for byte.
    let linked = tmp.path().join("linked-baseline.vsdx");
    ed.save_as(&linked).unwrap();
    // Both binding tables, captured whole — the refresh must leave
    // them member-for-member identical (the stability contract), not
    // merely same-counted.
    let bindings_before = {
        let rs = &ed.doc.data_parts.as_ref().unwrap().recordsets[0];
        (
            rs.row_maps.clone(),
            rs.primary_key.as_ref().unwrap().row_values.clone(),
        )
    };

    let plan = refresh(
        &ed.doc,
        1,
        &fresh(&[("100", Some("Draft2")), ("300", Some("Added"))]),
        "2026-12-20T00:00:00",
        None,
    )
    .unwrap();
    // The diff's story: row 1 changed on one shape, row 2 removed,
    // row 3 appended, nothing unchanged.
    assert_eq!(plan.updated.len(), 1);
    assert_eq!(plan.updated[0].row_id, 1);
    assert_eq!(plan.updated[0].key, "100");
    assert_eq!(plan.updated[0].shapes, 1);
    assert_eq!(plan.removed.len(), 1);
    assert_eq!(
        (plan.removed[0].row_id, plan.removed[0].key.as_str()),
        (2, "200")
    );
    assert_eq!(plan.added.len(), 1);
    assert_eq!(plan.added[0].row_id, 3);
    assert_eq!(plan.unchanged, 0);
    let (label, _) = ed.apply(plan.cmd).unwrap();
    assert!(label.contains("refresh recordset 1"), "{label}");

    // The cache: kept row rewritten in place, removed row gone,
    // appended row last with the author's shape.
    {
        let cache = &ed.doc.data_parts.as_ref().unwrap().caches[0];
        assert_eq!(cache.rows.len(), 2);
        assert_eq!(
            cache.rows[0].attrs,
            vec![
                ("c0".into(), "1".into()),
                ("Step_ID".into(), "100".into()),
                ("Name".into(), "Draft2".into()),
            ]
        );
        assert_eq!(
            cache.rows[1].attrs,
            vec![
                ("c0".into(), "3".into()),
                ("Step_ID".into(), "300".into()),
                ("Name".into(), "Added".into()),
            ]
        );
    }
    // The stamp: typed field AND the stored attribute list a save
    // replays, NextRowID one past the appended id.
    {
        let rs = &ed.doc.data_parts.as_ref().unwrap().recordsets[0];
        assert_eq!(rs.time_refreshed.as_deref(), Some("2026-12-20T00:00:00"));
        assert_eq!(rs.next_row_id, Some(4));
        assert!(rs
            .attrs
            .contains(&("TimeRefreshed".into(), "2026-12-20T00:00:00".into())));
        assert!(rs.attrs.contains(&("NextRowID".into(), "4".into())));
    }
    // The bindings SURVIVED the row remove — the tables are
    // member-for-member what the links wrote, including the REMOVED
    // row's own records with their values intact (the stability
    // contract; the refresh never touches the binding tables).
    {
        let rs = &ed.doc.data_parts.as_ref().unwrap().recordsets[0];
        assert_eq!(rs.row_maps, bindings_before.0);
        assert_eq!(
            rs.primary_key.as_ref().unwrap().row_values,
            bindings_before.1
        );
        assert!(rs.row_maps.iter().any(|m| m.row_id == 2));
        assert!(rs
            .primary_key
            .as_ref()
            .unwrap()
            .row_values
            .iter()
            .any(|v| v.row_id == 2 && v.value == "200"));
    }
    // The value writes: shape 2 (bound to the CHANGED row) took the
    // new Name; shape 1 (bound to the REMOVED row) kept its values.
    {
        let value_of = |shape_id: i64, row: &str| -> Option<String> {
            let shape = ed
                .doc
                .pages
                .iter()
                .find(|p| p.id == 0)
                .unwrap()
                .shapes
                .iter()
                .find(|s| s.id == shape_id)
                .unwrap();
            shape
                .sheet
                .section("Property", 0)
                .unwrap()
                .rows
                .iter()
                .find(|r| r.n.as_deref() == Some(row))
                .unwrap()
                .cell("Value")
                .unwrap()
                .v
                .clone()
        };
        assert_eq!(
            value_of(2, "_VisDM_Name").as_deref(),
            Some("Draft2"),
            "the bound shape took the changed value"
        );
        assert_eq!(
            value_of(1, "_VisDM_Name").as_deref(),
            Some(""),
            "the removed row's shape keeps the last-written value"
        );
        assert_eq!(
            value_of(1, "_VisDM_Step_ID").as_deref(),
            Some("200"),
            "the removed row's shape keeps its key"
        );
    }
    // Both halves reach the SAVED package.
    let refreshed = tmp.path().join("refreshed.vsdx");
    ed.save_as(&refreshed).unwrap();
    let page = part_text(&refreshed, "visio/pages/page1.xml");
    assert!(page.contains("V=\"Draft2\""), "{page}");
    let cache = part_text(&refreshed, "visio/data/recordset1.xml");
    assert!(cache.contains("Step_ID=\"300\""), "{cache}");
    assert!(!cache.contains("Step_ID=\"200\""), "{cache}");
    let recordsets = part_text(&refreshed, "visio/data/recordsets.xml");
    assert!(
        recordsets.contains("TimeRefreshed=\"2026-12-20T00:00:00\""),
        "{recordsets}"
    );
    assert_eq!(recordsets.matches("<RowMap").count(), 2);
    // The removed row's retained binding, serialized with its value —
    // RowID=2 on shape 1, key 200.
    assert!(
        recordsets.contains("<RowMap RowID=\"2\" PageID=\"0\" ShapeID=\"1\"/>"),
        "{recordsets}"
    );
    assert!(
        recordsets.contains("<RowKeyValue RowID=\"2\" Value=\"200\"/>"),
        "{recordsets}"
    );

    // ONE undo reverts the whole batch — cache, stamp, and value
    // writes — byte-identically to the linked baseline.
    let undone = ed.undo().unwrap().map(|(l, _)| l).unwrap();
    assert!(undone.contains("refresh recordset 1"), "{undone}");
    let undone_path = tmp.path().join("undone.vsdx");
    ed.save_as(&undone_path).unwrap();
    assert_eq!(
        std::fs::read(&linked).unwrap(),
        std::fs::read(&undone_path).unwrap(),
        "one undo restored the pre-refresh package byte for byte"
    );
    // The two LINK steps remain in the history below it.
    assert!(ed.history.can_undo());
}

/// A string column's cache `dt:maxLength` widens when a refreshed
/// value runs past the declared bound — the author's
/// schema-never-promises-less rule, kept true through refreshes —
/// and undo restores the declared bound.
#[test]
fn refresh_widens_the_cache_schema_bound_for_longer_values() {
    let (mut ed, tmp) = linked_doc();
    let long = "x".repeat(300);
    let plan = refresh(
        &ed.doc,
        1,
        &fresh(&[("100", Some("Draft")), ("200", Some(&long))]),
        "2026-12-20T00:00:00",
        None,
    )
    .unwrap();
    assert_eq!(plan.updated.len(), 1);
    ed.apply(plan.cmd).unwrap();
    let refreshed = tmp.path().join("refreshed.vsdx");
    ed.save_as(&refreshed).unwrap();
    let cache = part_text(&refreshed, "visio/data/recordset1.xml");
    assert!(
        cache.contains("dt:type=\"string\" dt:maxLength=\"300\""),
        "the string bound widened past 255: {cache}"
    );
    ed.undo().unwrap();
    let undone = tmp.path().join("undone.vsdx");
    ed.save_as(&undone).unwrap();
    let cache = part_text(&undone, "visio/data/recordset1.xml");
    assert!(
        cache.contains("dt:type=\"string\" dt:maxLength=\"255\""),
        "undo restored the declared bound: {cache}"
    );
}

/// The shape's current `Value` for one minted Property row — the
/// read the conflict machinery runs (claim order, canonical text).
fn linked_value(ed: &dc_core::Editor, shape_id: i64, row: &str) -> Option<String> {
    ed.doc
        .pages
        .iter()
        .find(|p| p.id == 0)
        .unwrap()
        .shapes
        .iter()
        .find(|s| s.id == shape_id)
        .unwrap()
        .sheet
        .section("Property", 0)
        .unwrap()
        .rows
        .iter()
        .find(|r| r.n.as_deref() == Some(row))
        .unwrap()
        .cell("Value")
        .unwrap()
        .v
        .clone()
}

/// The user's local edit through the Shape Data dialog's write path
/// — one history entry of its own, exactly the edit a refresh must
/// not silently clobber.
fn local_edit(ed: &mut dc_core::Editor, shape_id: i64, row: &str, value: &str) {
    ed.apply(dc_core::commands::SetRowCell::new(
        Scope::parse(&format!("page:0/shape:{shape_id}")).unwrap(),
        "Property",
        0,
        dc_core::commands::RowSel::Named(row.into()),
        "Value",
        vsdx::model::Cell {
            v: Some(value.into()),
            u: Some("STR".into()),
            ..Default::default()
        },
    ))
    .unwrap();
}

/// The W2.7 acceptance, reconcile half: a locally-edited binding +
/// reconcile refresh (the DEFAULT — the recordset stored no
/// `RefreshOverwriteAll`) FLAGS the row — the shape keeps its local
/// value, the cache takes the fresh one, a `RefreshConflict` record
/// names the binding — and one undo reverts the refresh (records
/// included) byte-identically while the local edit, its own history
/// entry, survives beneath. A no-change refresh keeps the flag: the
/// recompute re-derives the standing divergence.
#[test]
fn reconcile_refresh_flags_locally_edited_rows() {
    let (mut ed, tmp) = linked_doc();
    let scope2 = Scope::parse("page:0/shape:2").unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "100", scope2).unwrap())
        .unwrap();
    local_edit(&mut ed, 2, "_VisDM_Name", "Edited");
    // The locally-edited baseline — what an undone refresh must
    // reproduce byte for byte.
    let edited = tmp.path().join("edited-baseline.vsdx");
    ed.save_as(&edited).unwrap();

    // Reconcile is the stored default (no RefreshOverwriteAll).
    let plan = refresh(
        &ed.doc,
        1,
        &fresh(&[("100", Some("Draft2")), ("200", None)]),
        "2026-12-20T01:00:00",
        None,
    )
    .unwrap();
    assert_eq!(plan.mode, RefreshMode::Reconcile);
    // The row's cache rewrite is still an update — but it reached
    // ZERO shapes (its only binding conflicted).
    assert_eq!(plan.updated.len(), 1);
    assert_eq!(plan.updated[0].row_id, 1);
    assert_eq!(plan.updated[0].shapes, 0);
    // The conflict story: the binding, the column, local vs source.
    assert_eq!(plan.conflicts.len(), 1);
    let conflict = &plan.conflicts[0];
    assert_eq!((conflict.row_id, conflict.page, conflict.shape), (1, 0, 2));
    assert_eq!(conflict.key, "100");
    assert_eq!(conflict.columns.len(), 1);
    assert_eq!(conflict.columns[0].column, "Name");
    assert_eq!(conflict.columns[0].local.as_deref(), Some("Edited"));
    assert_eq!(conflict.columns[0].source.as_deref(), Some("Draft2"));
    let (label, _) = ed.apply(plan.cmd).unwrap();
    assert!(label.contains("1 conflict"), "{label}");

    // The snapshot took the fresh value; the shape kept the local
    // one; the record names the binding.
    {
        let cache = &ed.doc.data_parts.as_ref().unwrap().caches[0];
        let name = cache.rows[0]
            .attrs
            .iter()
            .find(|(k, _)| k == "Name")
            .map(|(_, v)| v.clone());
        assert_eq!(
            name.as_deref(),
            Some("Draft2"),
            "the cache mirrors the source"
        );
    }
    assert_eq!(
        linked_value(&ed, 2, "_VisDM_Name").as_deref(),
        Some("Edited"),
        "the binding kept its local edit"
    );
    let refreshed = tmp.path().join("refreshed.vsdx");
    ed.save_as(&refreshed).unwrap();
    let recordsets = part_text(&refreshed, "visio/data/recordsets.xml");
    assert_eq!(
        recordsets.matches("<RefreshConflict").count(),
        1,
        "{recordsets}"
    );
    assert!(
        recordsets.contains("<RefreshConflict RowID=\"1\" PageID=\"0\" ShapeID=\"2\"/>"),
        "{recordsets}"
    );
    let page = part_text(&refreshed, "visio/pages/page1.xml");
    assert!(page.contains("V=\"Edited\""), "{page}");
    assert!(!page.contains("V=\"Draft2\""), "{page}");

    // ONE undo reverts the refresh — cache, stamp, records —
    // byte-identically to the locally-edited baseline; the edit
    // itself is a separate history entry and survives beneath.
    let undone = ed.undo().unwrap().map(|(l, _)| l).unwrap();
    assert!(undone.contains("refresh recordset 1"), "{undone}");
    let undone_path = tmp.path().join("undone.vsdx");
    ed.save_as(&undone_path).unwrap();
    assert_eq!(
        std::fs::read(&edited).unwrap(),
        std::fs::read(&undone_path).unwrap(),
        "one undo restored the pre-refresh package byte for byte"
    );
    assert!(ed.history.can_undo(), "the local edit remains in history");

    // Re-apply, then a NO-CHANGE refresh keeps the flag: the shape
    // still reads Edited against the refreshed cache's Draft2 — the
    // recompute re-derives the divergence instead of accumulating
    // or losing it.
    ed.redo().unwrap();
    let again = refresh(
        &ed.doc,
        1,
        &fresh(&[("100", Some("Draft2")), ("200", None)]),
        "2026-12-20T02:00:00",
        None,
    )
    .unwrap();
    assert_eq!(again.updated.len(), 0, "nothing left to change");
    assert_eq!(again.conflicts.len(), 1, "the divergence stands");
    assert_eq!(again.conflicts[0].row_id, 1);
    ed.apply(again.cmd).unwrap();
    let reflagged = tmp.path().join("reflagged.vsdx");
    ed.save_as(&reflagged).unwrap();
    let recordsets = part_text(&reflagged, "visio/data/recordsets.xml");
    assert_eq!(
        recordsets.matches("<RefreshConflict").count(),
        1,
        "{recordsets}"
    );
}

/// The W2.7 acceptance, overwrite-all half: the same local edit, the
/// same changed source — `--overwrite-all` REPLACES the edit (the
/// shape takes the fresh value, no record) and the mode PERSISTS on
/// the recordset (a later flag-less refresh reads it back). A local
/// edit on a column the source did NOT change still flags — nothing
/// clobbered it, but the binding diverges from the recordset.
#[test]
fn overwrite_all_replaces_local_edits_and_persists_the_mode() {
    let (mut ed, tmp) = linked_doc();
    let scope1 = Scope::parse("page:0/shape:1").unwrap();
    let scope2 = Scope::parse("page:0/shape:2").unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "200", scope1).unwrap())
        .unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "100", scope2).unwrap())
        .unwrap();
    // Shape 2's Name conflicts with the changed source; shape 1's
    // Name (row 200, UNCHANGED by the source) carries a standing
    // local edit.
    local_edit(&mut ed, 2, "_VisDM_Name", "Edited");
    local_edit(&mut ed, 1, "_VisDM_Name", "Local");

    let plan = refresh(
        &ed.doc,
        1,
        &fresh(&[("100", Some("Draft2")), ("200", None)]),
        "2026-12-20T01:00:00",
        Some(RefreshMode::OverwriteAll),
    )
    .unwrap();
    assert_eq!(plan.mode, RefreshMode::OverwriteAll);
    assert_eq!(plan.updated.len(), 1);
    assert_eq!(plan.updated[0].shapes, 1, "the write reached its shape");
    // Only the unchanged-column divergence flags — the changed-cell
    // edit was replaced, not kept.
    assert_eq!(plan.conflicts.len(), 1);
    assert_eq!(plan.conflicts[0].row_id, 2);
    assert_eq!(plan.conflicts[0].shape, 1);
    assert_eq!(plan.conflicts[0].columns.len(), 1);
    assert_eq!(plan.conflicts[0].columns[0].column, "Name");
    assert_eq!(plan.conflicts[0].columns[0].local.as_deref(), Some("Local"));
    assert_eq!(plan.conflicts[0].columns[0].source, None, "the ADO null");
    ed.apply(plan.cmd).unwrap();

    assert_eq!(
        linked_value(&ed, 2, "_VisDM_Name").as_deref(),
        Some("Draft2"),
        "overwrite-all replaced the local edit"
    );
    assert_eq!(
        linked_value(&ed, 1, "_VisDM_Name").as_deref(),
        Some("Local"),
        "the unchanged column kept its local edit — and is flagged"
    );
    let out = tmp.path().join("overwrite.vsdx");
    ed.save_as(&out).unwrap();
    let recordsets = part_text(&out, "visio/data/recordsets.xml");
    assert!(
        recordsets.contains("RefreshOverwriteAll=\"1\""),
        "the mode persisted: {recordsets}"
    );
    assert_eq!(
        recordsets.matches("<RefreshConflict").count(),
        1,
        "{recordsets}"
    );
    assert!(
        recordsets.contains("<RefreshConflict RowID=\"2\" PageID=\"0\" ShapeID=\"1\"/>"),
        "{recordsets}"
    );

    // The persisted mode governs a flag-less refresh: row 100's Name
    // changes again, shape 2's value (now Draft2, matching the
    // cache) takes it without a conflict.
    let again = refresh(
        &ed.doc,
        1,
        &fresh(&[("100", Some("Draft3")), ("200", None)]),
        "2026-12-20T02:00:00",
        None,
    )
    .unwrap();
    assert_eq!(again.mode, RefreshMode::OverwriteAll, "read back stored");
    assert_eq!(again.conflicts.len(), 1, "the standing divergence persists");
    ed.apply(again.cmd).unwrap();
    assert_eq!(
        linked_value(&ed, 2, "_VisDM_Name").as_deref(),
        Some("Draft3")
    );

    // And `--reconcile` persists the other spelling: the stamped 0
    // reads back as reconcile.
    let back = refresh(
        &ed.doc,
        1,
        &fresh(&[("100", Some("Draft3")), ("200", None)]),
        "2026-12-20T03:00:00",
        Some(RefreshMode::Reconcile),
    )
    .unwrap();
    ed.apply(back.cmd).unwrap();
    let reconciled = tmp.path().join("reconciled.vsdx");
    ed.save_as(&reconciled).unwrap();
    let recordsets = part_text(&reconciled, "visio/data/recordsets.xml");
    assert!(
        recordsets.contains("RefreshOverwriteAll=\"0\""),
        "{recordsets}"
    );
}

/// A local edit that already EQUALS the fresh value conflicts with
/// nothing — the write is idempotent for it, and a flag naming no
/// divergence would be noise. The refresh writes through (a no-op
/// set) and no record lands.
#[test]
fn a_local_edit_matching_the_source_is_not_a_conflict() {
    let (mut ed, tmp) = linked_doc();
    let scope2 = Scope::parse("page:0/shape:2").unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "100", scope2).unwrap())
        .unwrap();
    // The user typed what the source is about to say.
    local_edit(&mut ed, 2, "_VisDM_Name", "Draft2");
    let plan = refresh(
        &ed.doc,
        1,
        &fresh(&[("100", Some("Draft2")), ("200", None)]),
        "2026-12-20T01:00:00",
        None,
    )
    .unwrap();
    assert_eq!(plan.mode, RefreshMode::Reconcile);
    assert_eq!(plan.updated.len(), 1);
    assert_eq!(plan.updated[0].shapes, 1, "the idempotent write rode");
    assert!(plan.conflicts.is_empty(), "nothing diverges");
    ed.apply(plan.cmd).unwrap();
    let out = tmp.path().join("matched.vsdx");
    ed.save_as(&out).unwrap();
    let recordsets = part_text(&out, "visio/data/recordsets.xml");
    assert_eq!(
        recordsets.matches("<RefreshConflict").count(),
        0,
        "{recordsets}"
    );
}

/// A held reconcile plan refuses instead of clobbering what it
/// decided to protect: the shape-value reads the skip decisions
/// turned on are baselined, and a further local edit between
/// planning and apply fails the gate — the document keeps both
/// edits and the plan is re-planned.
#[test]
fn a_stale_reconcile_plan_refuses_on_a_further_local_edit() {
    let (mut ed, _tmp) = linked_doc();
    let scope2 = Scope::parse("page:0/shape:2").unwrap();
    ed.apply(link_data_row(&ed.doc, 1, "100", scope2).unwrap())
        .unwrap();
    local_edit(&mut ed, 2, "_VisDM_Name", "Edited");
    let plan = refresh(
        &ed.doc,
        1,
        &fresh(&[("100", Some("Draft2")), ("200", None)]),
        "2026-12-20T01:00:00",
        None,
    )
    .unwrap();
    assert_eq!(plan.conflicts.len(), 1);
    // A second edit lands between planning and apply.
    local_edit(&mut ed, 2, "_VisDM_Name", "Edited More");
    let depth_before = ed.history.undo_labels().len();
    let err = ed
        .apply(plan.cmd)
        .expect_err("the stale plan must refuse")
        .to_string();
    assert!(err.contains("stale refresh plan"), "{err}");
    assert!(err.contains("_VisDM_Name"), "{err}");
    // The refusal left the document exactly as it was.
    assert_eq!(
        linked_value(&ed, 2, "_VisDM_Name").as_deref(),
        Some("Edited More")
    );
    assert_eq!(
        ed.history.undo_labels().len(),
        depth_before,
        "the failed batch left no history entry"
    );
    // A re-plan against the current document conflicts on the new
    // value instead.
    let replan = refresh(
        &ed.doc,
        1,
        &fresh(&[("100", Some("Draft2")), ("200", None)]),
        "2026-12-20T01:00:00",
        None,
    )
    .unwrap();
    assert_eq!(
        replan.conflicts[0].columns[0].local.as_deref(),
        Some("Edited More")
    );
}

/// Shape 1 carries BOTH match fields — `Step_ID` for recordset 1 and
/// `AssetID` for recordset 2 — so the two-recordset one-shot binds it
/// twice, once per recordset.
const PAGE1_TWO_KEYS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Section N='Property'>
    <Row N='Step_ID'><Cell N='Value' V='100'/></Row>
    <Row N='AssetID'><Cell N='Value' V='A7'/></Row>
  </Section>
</Shape>
<Shape ID='2' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='2'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Section N='Property'>
    <Row N='Step_ID'><Cell N='Value' V='200'/></Row>
  </Section>
</Shape>
</Shapes>
</PageContents>"#;

/// One shape matched by two recordsets through two different fields
/// (CodeRabbit round on W2.9c): the independently planned `auto_link`
/// commands stack in one Macro — the UI one-shot's shape — and every
/// binding survives, because `LinkRowRecords` scopes its writes (and
/// its many-rows-&#8594;-one-shape replacement rule) to its OWN
/// recordset's tables: recordset 2's link never touches recordset 1's
/// RowMaps. One undo removes both, redo restores both.
#[test]
fn two_recordsets_binding_one_shape_coexist_in_one_batch() {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture_with(&fixture, PAGE1_TWO_KEYS);
    let mut ed = Editor::open(&fixture).unwrap();

    // Two recordsets in one model: the staged pair, the second's IDs
    // and cache part made distinct.
    let mut parts = staged_parts_of(&recordset(), "Step_ID", "2026-12-21T00:00:00");
    let second = staged_parts_of(&asset_recordset(), "AssetID", "2026-12-21T00:00:00");
    let mut rs2 = second.recordsets.into_iter().next().unwrap();
    rs2.id = 2;
    let mut cache2 = second.caches.into_iter().next().unwrap();
    cache2.part = "visio/data/recordset2.xml".into();
    rs2.cache_part = Some(cache2.part.clone());
    parts.recordsets.push(rs2);
    parts.caches.push(cache2);
    ed.doc.data_parts = Some(parts);

    // The one-shot's shape: each recordset planned against the
    // unchanged document, both commands in one Macro.
    let plan1 = dc_core::datalink::auto_link(&ed.doc, 1, "Step_ID").unwrap();
    let plan2 = dc_core::datalink::auto_link(&ed.doc, 2, "AssetID").unwrap();
    assert_eq!(plan1.linked.len(), 2, "both keyed shapes match recordset 1");
    assert_eq!(
        plan2.linked.len(),
        1,
        "the AssetID shape matches recordset 2"
    );
    let batch = dc_core::Macro::new(
        "automatically link by key (both)",
        vec![
            Box::new(plan1.cmd) as Box<dyn dc_core::Command>,
            Box::new(plan2.cmd),
        ],
    );
    ed.apply(batch).unwrap();

    // Both bindings survive — each in its own recordset's tables.
    {
        let data = ed.doc.data_parts.as_ref().unwrap();
        let maps: Vec<Vec<(i64, i64)>> = data
            .recordsets
            .iter()
            .map(|rs| rs.row_maps.iter().map(|m| (m.shape_id, m.row_id)).collect())
            .collect();
        assert_eq!(
            maps,
            vec![vec![(1, 1), (2, 2)], vec![(1, 1)]],
            "recordset 1 binds both shapes, recordset 2 the AssetID one — no clobber"
        );
    }
    // And both recordsets' minted rows coexist on the shared shape.
    {
        let shape = ed
            .doc
            .pages
            .iter()
            .find(|p| p.id == 0)
            .unwrap()
            .shapes
            .iter()
            .find(|s| s.id == 1)
            .unwrap();
        let sec = shape.sheet.section("Property", 0).unwrap();
        let name = sec
            .rows
            .iter()
            .find(|r| r.n.as_deref() == Some("_VisDM_Name"))
            .expect("recordset 1's minted row on the shared shape");
        assert_eq!(name.cell("Value").unwrap().v.as_deref(), Some("Draft"));
        let status = sec
            .rows
            .iter()
            .find(|r| r.n.as_deref() == Some("_VisDM_Status"))
            .expect("recordset 2's minted row on the shared shape");
        assert_eq!(status.cell("Value").unwrap().v.as_deref(), Some("Live"));
    }

    // ONE undo removes both recordsets' bindings and minted rows.
    ed.undo().unwrap();
    {
        let data = ed.doc.data_parts.as_ref().unwrap();
        for rs in &data.recordsets {
            assert!(rs.row_maps.is_empty(), "recordset {} kept a binding", rs.id);
        }
        let shape = ed
            .doc
            .pages
            .iter()
            .find(|p| p.id == 0)
            .unwrap()
            .shapes
            .iter()
            .find(|s| s.id == 1)
            .unwrap();
        let sec = shape.sheet.section("Property", 0);
        let minted = sec
            .map(|sec| {
                sec.rows
                    .iter()
                    .filter(|r| r.n.as_deref().is_some_and(|n| n.starts_with("_VisDM_")))
                    .count()
            })
            .unwrap_or(0);
        assert_eq!(
            minted, 0,
            "the shared shape's minted rows went with the undo"
        );
    }

    // Redo restores both.
    ed.redo().unwrap();
    let data = ed.doc.data_parts.as_ref().unwrap();
    let maps: Vec<usize> = data.recordsets.iter().map(|rs| rs.row_maps.len()).collect();
    assert_eq!(maps, vec![2, 1], "redo restored both recordsets' bindings");
}
