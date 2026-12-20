//! `dc data refresh` CLI contract (#32 W2.6): the keyed diff — edit
//! the source, refresh, every bound shape takes the changed values
//! while added/removed rows keep the bindings stable, and the
//! refreshed copy lands at `-o` with `TimeRefreshed` stamped. The
//! acceptance gate is the tier-1 refresh half (the undo half lives
//! at the dc-core level, where the history is); the corpus witness
//! (`visio_basic_flowchart_test.vsdx`, Visio-authored with six live
//! bindings) supplies the real-file half.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dc_bin() -> PathBuf {
    std::env::var_os("CARGO_BIN_EXE_dc").unwrap().into()
}

fn run(args: &[String]) -> Output {
    Command::new(dc_bin())
        .args(args)
        .output()
        .expect("spawn dc")
}

fn s(p: impl AsRef<Path>) -> String {
    p.as_ref().display().to_string()
}

fn ok(out: &Output) -> &str {
    assert!(
        out.status.success(),
        "dc failed: {}\n--- stderr ---\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    std::str::from_utf8(&out.stdout).unwrap()
}

fn fails(out: &Output) -> String {
    assert!(
        !out.status.success(),
        "dc unexpectedly succeeded: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn corpus(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/imported")
        .join(relative)
}

/// `dc data refresh <file> --source <src> -o <out>` — args pre-built
/// so they own their strings.
fn refresh(file: &Path, source: &Path, out: &Path) -> Output {
    run(&[
        "data".into(),
        "refresh".into(),
        s(file),
        "--source".into(),
        s(source),
        "-o".into(),
        s(out),
    ])
}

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

/// Two shapes whose `Step_ID` shape-data row keys 100 and (a value
/// no cached row carries) 999 — the linked half of the flow links
/// shape 1 to the row keying 100.
const PAGE1: &str = r#"<?xml version="1.0" encoding="utf-8"?>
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
  <Cell N='PinX' V='2'/><Cell N='PinY' V='2'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Section N='Property'>
    <Row N='Step_ID'><Cell N='Value' V='999'/></Row>
  </Section>
</Shape>
</Shapes>
</PageContents>"#;

/// The one-page fixture the import step embeds into.
fn write_fixture(path: &Path) {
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

fn part_text(path: &Path, name: &str) -> String {
    let pkg = vsdx::Package::open(path).unwrap();
    String::from_utf8(pkg.part(name).unwrap().to_vec()).unwrap()
}

/// The corpus recordset with row 100's Owner edited, the 800 row
/// dropped, and a 900 row added — one refresh exercising all three
/// diff arms.
fn edited_source(path: &Path) {
    std::fs::write(
        path,
        "Step_ID,Shape_Name,Label,Department,Owner,SLA_Hours\n\
         100,Start/End,Start Order Process,Sales,Alex Morgan-Peel,1\n\
         200,Process,Receive Customer Order,Sales,Alex Morgan,2\n\
         300,Decision,Inventory Available?,Warehouse,Samira Patel,4\n\
         400,Process,Pick and Pack Items,Warehouse,Samira Patel,8\n\
         500,Subprocess,Backorder Fulfillment,Procurement,Liam Chen,48\n\
         600,Document,Generate Shipping Label,Logistics,Jordan Taylor,1\n\
         700,Data,Update CRM Tracking,IT / Ops,System Automated,0\n\
         900,Process,Reorder Stock,Warehouse,New Owner,3\n",
    )
    .unwrap();
}

/// The tier-1 acceptance, refresh half: import → link by key → edit
/// the source → refresh — the bound shape takes the changed value,
/// the added/removed rows keep the binding stable, the package
/// carries the diffed cache, and a round-trip verifies it whole.
#[test]
fn refresh_updates_values_and_bindings_survive() {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);

    let embedded = tmp.path().join("embedded.vsdx");
    ok(&run(&[
        "data".into(),
        "import".into(),
        s(corpus("visio_basic_flowchart_test.csv")),
        "--base".into(),
        s(&fixture),
        "-o".into(),
        s(&embedded),
    ]));
    let linked = tmp.path().join("linked.vsdx");
    ok(&run(&[
        "data".into(),
        "link".into(),
        s(&embedded),
        "-o".into(),
        s(&linked),
        "--match".into(),
        "Step_ID".into(),
    ]));

    let source = tmp.path().join("edited.csv");
    edited_source(&source);
    let out = tmp.path().join("refreshed.vsdx");
    let proc = refresh(&linked, &source, &out);
    let stdout = ok(&proc);
    // The report is the diff's story.
    assert!(stdout.contains("recordset: 1\n"), "{stdout}");
    assert!(stdout.contains("key: Step_ID\n"), "{stdout}");
    assert!(stdout.contains("rows: 8 cached, 8 fresh\n"), "{stdout}");
    assert!(stdout.contains("updated: 1 of 8 rows\n"), "{stdout}");
    assert!(
        stdout.contains("row 1 (Step_ID=100): Owner: Alex Morgan -> Alex Morgan-Peel (1 shape(s))"),
        "{stdout}"
    );
    assert!(stdout.contains("added: 1 row(s)\n"), "{stdout}");
    assert!(stdout.contains("row 9 (Step_ID=900)\n"), "{stdout}");
    assert!(stdout.contains("removed: 1 row(s)\n"), "{stdout}");
    assert!(stdout.contains("row 8 (Step_ID=800)\n"), "{stdout}");
    assert!(stdout.contains("unchanged: 6 rows\n"), "{stdout}");

    // The bound shape took the changed value — the linked half's
    // minted `_VisDM_Owner` row, updated in place.
    let page = part_text(&out, "visio/pages/page1.xml");
    assert!(page.contains("<Row N=\"_VisDM_Owner\">"), "{page}");
    assert!(page.contains("V=\"Alex Morgan-Peel\""), "{page}");

    // The cache carries the diff: the added row, not the removed one.
    let cache = part_text(&out, "visio/data/recordset1.xml");
    assert!(cache.contains("Step_ID=\"900\""), "{cache}");
    assert!(!cache.contains("Step_ID=\"800\""), "{cache}");

    // The bindings survived the row add/remove — one RowMap, one
    // RowKeyValue, exactly what the link wrote.
    let recordsets = part_text(&out, "visio/data/recordsets.xml");
    assert_eq!(recordsets.matches("<RowMap").count(), 1);
    assert_eq!(recordsets.matches("<RowKeyValue").count(), 1);
    assert!(
        recordsets.contains("<RowMap RowID=\"1\" PageID=\"0\" ShapeID=\"1\"/>"),
        "{recordsets}"
    );
    assert!(recordsets.contains("TimeRefreshed=\""), "{recordsets}");

    // The input is untouched — its cache still carries the 800 row.
    assert!(vsdx::Package::open(&linked).is_ok());
    let input_cache = part_text(&linked, "visio/data/recordset1.xml");
    assert!(input_cache.contains("Step_ID=\"800\""), "{input_cache}");
    assert!(!input_cache.contains("Step_ID=\"900\""), "{input_cache}");

    // A second refresh of the already-refreshed copy from the same
    // source diffs to zero — the flow is idempotent.
    let again = tmp.path().join("refreshed2.vsdx");
    let proc = refresh(&out, &source, &again);
    let stdout = ok(&proc);
    assert!(stdout.contains("updated: 0 of 8 rows\n"), "{stdout}");
    assert!(stdout.contains("unchanged: 8 rows\n"), "{stdout}");
    let cache2 = part_text(&again, "visio/data/recordset1.xml");
    assert_eq!(cache2.matches("Step_ID=\"900\"").count(), 1);

    // The acceptance gate: round-trip keeps the refreshed package
    // whole — the modeled data parts re-serialize canonically through
    // the refresh's rewrites.
    let rt = tmp.path().join("roundtrip.vsdx");
    let proc = run(&[
        "roundtrip".into(),
        s(&out),
        "-o".into(),
        s(&rt),
        "--verify".into(),
    ]);
    let stdout = ok(&proc);
    assert!(stdout.contains("verify PASS"), "{stdout}");
}

/// The corpus witness (a real Visio-authored linked drawing): its
/// six bound shapes take a changed value through the refresh, the
/// binding table is Visio's own six records untouched.
#[test]
fn the_witness_refreshes_from_its_own_source() {
    let tmp = tempfile::tempdir().unwrap();
    // The witness's own recordset with row 400's Department edited.
    let source = tmp.path().join("edited.csv");
    std::fs::write(
        &source,
        "Step_ID,Shape_Name,Label,Department,Owner,SLA_Hours\n\
         100,Start/End,Start Order Process,Sales,Alex Morgan,1\n\
         200,Process,Receive Customer Order,Sales,Alex Morgan,2\n\
         300,Decision,Inventory Available?,Warehouse,Samira Patel,4\n\
         400,Process,Pick and Pack Items,Fulfilment,Samira Patel,8\n\
         500,Subprocess,Backorder Fulfillment,Procurement,Liam Chen,48\n\
         600,Document,Generate Shipping Label,Logistics,Jordan Taylor,1\n\
         700,Data,Update CRM Tracking,IT / Ops,System Automated,0\n\
         800,Start/End,Order Complete,Logistics,Jordan Taylor,1\n",
    )
    .unwrap();
    let out = tmp.path().join("witness-refreshed.vsdx");
    let proc = refresh(&corpus("visio_basic_flowchart_test.vsdx"), &source, &out);
    let stdout = ok(&proc);
    assert!(stdout.contains("updated: 1 of 8 rows\n"), "{stdout}");
    assert!(
        stdout.contains("row 4 (Step_ID=400): Department: Warehouse -> Fulfilment (1 shape(s))"),
        "{stdout}"
    );
    assert!(stdout.contains("unchanged: 7 rows\n"), "{stdout}");
    // The bound shape took the value; Visio's own six bindings are
    // the same six records.
    let page = part_text(&out, "visio/pages/page1.xml");
    assert!(page.contains("V=\"Fulfilment\""), "{page}");
    let recordsets = part_text(&out, "visio/data/recordsets.xml");
    for (row, shape) in [(1, 31), (2, 19), (3, 7), (4, 25), (6, 13), (7, 1)] {
        assert!(
            recordsets.contains(&format!(
                "<RowMap RowID=\"{row}\" PageID=\"0\" ShapeID=\"{shape}\"/>"
            )),
            "{recordsets}"
        );
    }
    assert_eq!(recordsets.matches("<RowMap").count(), 6);
}

/// The refusals: no data parts, schema drift naming both sides,
/// duplicated keys in the source, `--table` on a file source, `-o`
/// aliasing the input, and the source naming the package itself.
#[test]
fn refresh_refusals_name_the_miss() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("out.vsdx");
    // No data parts.
    let source = tmp.path().join("rows.csv");
    std::fs::write(&source, "Step_ID,Name\n100,a\n").unwrap();
    let err = fails(&refresh(&corpus("connectors1.vsdx"), &source, &out));
    assert!(err.contains("carries no data-linking parts"), "{err}");
    assert!(!out.exists(), "the refusal writes nothing");

    // A linked package for the rest.
    let embedded = tmp.path().join("embedded.vsdx");
    ok(&run(&[
        "data".into(),
        "import".into(),
        s(corpus("visio_basic_flowchart_test.csv")),
        "-o".into(),
        s(&embedded),
    ]));

    // Schema drift: a column renamed names both sides.
    let drifted = tmp.path().join("drifted.csv");
    std::fs::write(&drifted, "Step_ID,WrongName\n100,a\n").unwrap();
    let err = fails(&refresh(&embedded, &drifted, &out));
    assert!(err.contains("missing: ["), "{err}");
    assert!(err.contains("Shape_Name"), "{err}");
    assert!(err.contains("extra: [WrongName]"), "{err}");

    // Duplicated keys in the fresh source (full schema — the drift
    // refusal would otherwise fire first).
    let dup = tmp.path().join("dup.csv");
    std::fs::write(
        &dup,
        "Step_ID,Shape_Name,Label,Department,Owner,SLA_Hours\n\
         100,Start/End,Start Order Process,Sales,Alex Morgan,1\n\
         100,Process,Receive Customer Order,Sales,Alex Morgan,2\n",
    )
    .unwrap();
    let err = fails(&refresh(&embedded, &dup, &out));
    assert!(
        err.contains("fresh source keys Step_ID=\"100\" twice"),
        "{err}"
    );
    assert!(err.contains("not unique"), "{err}");

    // --table does not apply to a CSV source.
    let err = fails(&run(&[
        "data".into(),
        "refresh".into(),
        s(&embedded),
        "--source".into(),
        s(corpus("visio_basic_flowchart_test.csv")),
        "--table".into(),
        "rows".into(),
        "-o".into(),
        s(&out),
    ]));
    assert!(err.contains("does not apply to the CSV source"), "{err}");

    // -o may not name the input.
    let err = fails(&refresh(&embedded, &source, &embedded));
    assert!(err.contains("names the input file itself"), "{err}");

    // The source may not name the package either.
    let err = fails(&run(&[
        "data".into(),
        "refresh".into(),
        s(&embedded),
        "--source".into(),
        s(&embedded),
        "-o".into(),
        s(&out),
    ]));
    assert!(err.contains("names the input file itself"), "{err}");
    assert!(err.contains("the fresh source"), "{err}");

    // And -o may not name the SOURCE: the command reads it, then a
    // VSDX save would land on top of the file the next refresh
    // needs (CodeRabbit round on the W2.6 PR).
    let rows = tmp.path().join("rows2.csv");
    std::fs::write(&rows, "Step_ID,Name\n100,a\n").unwrap();
    let err = fails(&run(&[
        "data".into(),
        "refresh".into(),
        s(&embedded),
        "--source".into(),
        s(&rows),
        "-o".into(),
        s(&rows),
    ]));
    assert!(err.contains("names the source file itself"), "{err}");
    // The source survived — the refusal wrote nothing over it.
    assert_eq!(
        std::fs::read_to_string(&rows).unwrap().as_str(),
        "Step_ID,Name\n100,a\n"
    );
}

/// #32 W2.7, the real-file half: the witness's same-name reuse (its
/// `Owner` values live on bare `Row N='Owner'` rows, not
/// `_VisDM_Owner` — the W0 witnessed-but-ambiguous note) is part of
/// the document's own link, so a refresh that changes Owner updates
/// the reused row IN PLACE — no `_VisDM_Owner` minted beside it, no
/// divergence flagged (the value the resolver reads is the value the
/// cache holds) — and the clean witness flags nothing at all.
#[test]
fn the_witness_reused_owner_row_updates_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    // Row 100's Owner edited — the column the witness links through
    // its bare-name rows.
    let source = tmp.path().join("owner.csv");
    std::fs::write(
        &source,
        "Step_ID,Shape_Name,Label,Department,Owner,SLA_Hours\n\
         100,Start/End,Start Order Process,Sales,New Owner,1\n\
         200,Process,Receive Customer Order,Sales,Alex Morgan,2\n\
         300,Decision,Inventory Available?,Warehouse,Samira Patel,4\n\
         400,Process,Pick and Pack Items,Warehouse,Samira Patel,8\n\
         500,Subprocess,Backorder Fulfillment,Procurement,Liam Chen,48\n\
         600,Document,Generate Shipping Label,Logistics,Jordan Taylor,1\n\
         700,Data,Update CRM Tracking,IT / Ops,System Automated,0\n\
         800,Start/End,Order Complete,Logistics,Jordan Taylor,1\n",
    )
    .unwrap();
    let out = tmp.path().join("witness-owner.vsdx");
    let witness = corpus("visio_basic_flowchart_test.vsdx");
    let proc = refresh(&witness, &source, &out);
    let stdout = ok(&proc);
    assert!(stdout.contains("mode: reconcile\n"), "{stdout}");
    assert!(
        stdout.contains("row 1 (Step_ID=100): Owner: Alex Morgan -> New Owner (1 shape(s))"),
        "{stdout}"
    );
    assert!(stdout.contains("conflicts: 0\n"), "{stdout}");
    // Shape 31 (row 100's binding) took the value on its own reused
    // row; the other five bindings kept theirs; nothing minted.
    let page = part_text(&out, "visio/pages/page1.xml");
    assert_eq!(page.matches("<Row N=\"Owner\">").count(), 6, "{page}");
    assert_eq!(page.matches("N=\"_VisDM_Owner\"").count(), 0, "{page}");
    let shape31 = page
        .split("<Shape ID=\"31\"")
        .nth(1)
        .expect("shape 31")
        .split("</Shape>")
        .next()
        .unwrap();
    let owner = shape31
        .split("<Row N=\"Owner\">")
        .nth(1)
        .expect("the reused row")
        .split("</Row>")
        .next()
        .unwrap();
    assert!(owner.contains("V=\"New Owner\""), "{owner}");
    // And no RefreshConflict records anywhere in the clean witness.
    let recordsets = part_text(&out, "visio/data/recordsets.xml");
    assert_eq!(
        recordsets.matches("<RefreshConflict").count(),
        0,
        "{recordsets}"
    );
}

/// #32 W2.7, the CLI contract: the default reconcile mode KEEPS a
/// locally-edited binding and flags it (`RefreshConflict` in the
/// package, the conflict story in the report); `--overwrite-all`
/// REPLACES the same edit and persists the mode on the recordset.
/// The local edit lands through the Shape Data dialog's own write
/// path (dc-core's SetRowCell) — the CLI has no edit verb for named
/// Property rows, and inventing one is not this wave's business.
#[test]
fn reconcile_flags_and_overwrite_all_replaces_local_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);
    let embedded = tmp.path().join("embedded.vsdx");
    ok(&run(&[
        "data".into(),
        "import".into(),
        s(corpus("visio_basic_flowchart_test.csv")),
        "--base".into(),
        s(&fixture),
        "-o".into(),
        s(&embedded),
    ]));
    let linked = tmp.path().join("linked.vsdx");
    ok(&run(&[
        "data".into(),
        "link".into(),
        s(&embedded),
        "-o".into(),
        s(&linked),
        "--match".into(),
        "Step_ID".into(),
    ]));
    // The user's local edit on the bound shape's linked Owner value.
    let edited = tmp.path().join("edited.vsdx");
    {
        use dc_core::commands::{RowSel, SetRowCell};
        use dc_core::scope::Scope;
        let mut ed = dc_core::Editor::open(&linked).unwrap();
        ed.apply(SetRowCell::new(
            Scope::parse("page:0/shape:1").unwrap(),
            "Property",
            0,
            RowSel::Named("_VisDM_Owner".into()),
            "Value",
            vsdx::model::Cell {
                v: Some("Local Edit".into()),
                u: Some("STR".into()),
                ..Default::default()
            },
        ))
        .unwrap();
        ed.save_as(&edited).unwrap();
    }

    // Row 100's Owner changed in the source — the same cell the
    // local edit touched.
    let source = tmp.path().join("edited-source.csv");
    std::fs::write(
        &source,
        "Step_ID,Shape_Name,Label,Department,Owner,SLA_Hours\n\
         100,Start/End,Start Order Process,Sales,Source Value,1\n\
         200,Process,Receive Customer Order,Sales,Alex Morgan,2\n\
         300,Decision,Inventory Available?,Warehouse,Samira Patel,4\n\
         400,Process,Pick and Pack Items,Warehouse,Samira Patel,8\n\
         500,Subprocess,Backorder Fulfillment,Procurement,Liam Chen,48\n\
         600,Document,Generate Shipping Label,Logistics,Jordan Taylor,1\n\
         700,Data,Update CRM Tracking,IT / Ops,System Automated,0\n\
         800,Start/End,Order Complete,Logistics,Jordan Taylor,1\n",
    )
    .unwrap();

    // Default (no flag, nothing stored): reconcile — the edit is
    // kept and flagged, never silently clobbered.
    let reconciled = tmp.path().join("reconciled.vsdx");
    let proc = refresh(&edited, &source, &reconciled);
    let stdout = ok(&proc);
    assert!(stdout.contains("mode: reconcile\n"), "{stdout}");
    assert!(
        stdout.contains("updated: 1 of 8 rows\n"),
        "the cache rewrite is still an update: {stdout}"
    );
    assert!(stdout.contains("conflicts: 1\n"), "{stdout}");
    assert!(
        stdout.contains(
            "row 1 (Step_ID=100) page:0/shape:1 — Owner: local Local Edit vs source Source Value"
        ),
        "{stdout}"
    );
    let page = part_text(&reconciled, "visio/pages/page1.xml");
    assert!(
        page.contains("V=\"Local Edit\""),
        "the local edit kept: {page}"
    );
    assert!(!page.contains("V=\"Source Value\""), "{page}");
    let recordsets = part_text(&reconciled, "visio/data/recordsets.xml");
    assert_eq!(
        recordsets.matches("<RefreshConflict").count(),
        1,
        "{recordsets}"
    );
    assert!(
        recordsets.contains("<RefreshConflict RowID=\"1\" PageID=\"0\" ShapeID=\"1\"/>"),
        "{recordsets}"
    );
    // The cache still mirrors the source (snapshot contract).
    let cache = part_text(&reconciled, "visio/data/recordset1.xml");
    assert!(cache.contains("Source Value"), "{cache}");

    // The same locally-edited package, refreshed --overwrite-all: the
    // edit is replaced and the mode persists on the recordset.
    let overwritten = tmp.path().join("overwritten.vsdx");
    let proc = run(&[
        "data".into(),
        "refresh".into(),
        s(&edited),
        "--source".into(),
        s(&source),
        "-o".into(),
        s(&overwritten),
        "--overwrite-all".into(),
    ]);
    let stdout = ok(&proc);
    assert!(stdout.contains("mode: overwrite-all\n"), "{stdout}");
    assert!(stdout.contains("conflicts: 0\n"), "{stdout}");
    let page = part_text(&overwritten, "visio/pages/page1.xml");
    assert!(
        page.contains("V=\"Source Value\""),
        "the edit replaced: {page}"
    );
    assert!(!page.contains("V=\"Local Edit\""), "{page}");
    let recordsets = part_text(&overwritten, "visio/data/recordsets.xml");
    assert!(
        recordsets.contains("RefreshOverwriteAll=\"1\""),
        "the mode persisted: {recordsets}"
    );
    assert_eq!(
        recordsets.matches("<RefreshConflict").count(),
        0,
        "{recordsets}"
    );

    // Both flags at once is a usage error, not a silent pick.
    let both = tmp.path().join("both.vsdx");
    let err = fails(&run(&[
        "data".into(),
        "refresh".into(),
        s(&edited),
        "--source".into(),
        s(&source),
        "-o".into(),
        s(&both),
        "--overwrite-all".into(),
        "--reconcile".into(),
    ]));
    assert!(err.contains("cannot be used with"), "{err}");
}
