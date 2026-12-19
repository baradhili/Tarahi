//! `dc data link` CLI contract (#32 W2.5): the Automatic Link
//! analog — key-based match of recordset rows against existing
//! shapes' shape data, every match applied as one undoable batch,
//! the linked copy written to `-o`. The acceptance gate is the
//! tier-1 linking half: link by key → round-trip keeps bindings.
//! The fixture is synthetic (no Microsoft content); the corpus
//! witness (`visio_basic_flowchart_test.vsdx`, Visio-authored)
//! supplies the real-file half.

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

/// `dc data link <file> -o <out> --match <row>` — args pre-built so
/// they own their strings.
fn link(file: &Path, out: &Path, row: &str) -> Output {
    run(&[
        "data".into(),
        "link".into(),
        s(file),
        "-o".into(),
        s(out),
        "--match".into(),
        row.into(),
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
/// no cached row carries) 999.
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

/// The tier-1 acceptance, linking half: import → link by key → the
/// bindings land in the package, a round-trip keeps them, and a
/// second link of the same key is idempotent.
#[test]
fn link_by_key_writes_bindings_and_round_trip_keeps_them() {
    let tmp = tempfile::tempdir().unwrap();
    let fixture = tmp.path().join("fixture.vsdx");
    write_fixture(&fixture);

    // W2.1/W2.2: embed the corpus recordset into the drawing.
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

    // W2.5: link by key. The report is the whole match story — the
    // shape that linked AND the one that did not, with why.
    let linked = tmp.path().join("linked.vsdx");
    let proc = link(&embedded, &linked, "Step_ID");
    let stdout = ok(&proc);
    let expected = format!(
        "recordset: 1\n\
         key: Step_ID\n\
         match: Step_ID\n\
         linked: 1 of 2 shapes\n\
         \x20 page:0/shape:1 <- row 1 (Step_ID=100)\n\
         unlinked: 1 of 2 shapes\n\
         \x20 page:0/shape:2 (Step_ID=999 matches no row)\n\
         wrote: {}\n",
        linked.display()
    );
    assert_eq!(stdout, expected, "the report is the match story");
    // The input is untouched.
    assert!(vsdx::Package::open(&embedded).is_ok());

    // Both halves landed: the RowMap/RowKeyValue records, and the
    // minted rows on the linked shape.
    let recordsets = part_text(&linked, "visio/data/recordsets.xml");
    assert!(
        recordsets.contains("<RowMap RowID=\"1\" PageID=\"0\" ShapeID=\"1\"/>"),
        "{recordsets}"
    );
    assert!(recordsets.contains("<RowKeyValue RowID=\"1\" Value=\"100\"/>"));
    let page = part_text(&linked, "visio/pages/page1.xml");
    assert!(page.contains("<Row N=\"_VisDM_Step_ID\">"), "{page}");
    assert!(page.contains("<Cell N=\"DataLinked\" V=\"1\"/>"));

    // The acceptance gate: round-trip keeps the bindings.
    let rt = tmp.path().join("roundtrip.vsdx");
    let proc = run(&[
        "roundtrip".into(),
        s(&linked),
        "-o".into(),
        s(&rt),
        "--verify".into(),
    ]);
    let stdout = ok(&proc);
    assert!(stdout.contains("verify PASS"), "{stdout}");
    let rt_recordsets = part_text(&rt, "visio/data/recordsets.xml");
    assert!(
        rt_recordsets.contains("<RowMap RowID=\"1\" PageID=\"0\" ShapeID=\"1\"/>"),
        "the round-trip keeps the binding: {rt_recordsets}"
    );
    assert!(rt_recordsets.contains("<RowKeyValue RowID=\"1\" Value=\"100\"/>"));
    assert!(part_text(&rt, "visio/pages/page1.xml").contains("<Row N=\"_VisDM_Step_ID\">"));

    // Re-linking the same key is idempotent: one binding, one value,
    // no duplicates — and the report says the same thing again.
    let linked2 = tmp.path().join("linked2.vsdx");
    let proc = link(&linked, &linked2, "Step_ID");
    let stdout = ok(&proc);
    assert!(stdout.contains("linked: 1 of 2 shapes"), "{stdout}");
    let recordsets2 = part_text(&linked2, "visio/data/recordsets.xml");
    assert_eq!(recordsets2.matches("<RowMap").count(), 1);
    assert_eq!(recordsets2.matches("<RowKeyValue").count(), 1);
}

/// The corpus witness (a real Visio-authored linked drawing): the
/// six RowMap-bound shapes each carry their key in a minted
/// `_VisDM_Step_ID` row, so linking by that row re-derives Visio's
/// own binding table — idempotently, on the file the schema came
/// from.
#[test]
fn the_witness_relinks_by_key_idempotently() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("witness-linked.vsdx");
    let proc = link(
        &corpus("visio_basic_flowchart_test.vsdx"),
        &out,
        "_VisDM_Step_ID",
    );
    let stdout = ok(&proc);
    assert!(stdout.contains("recordset: 1\n"), "{stdout}");
    assert!(stdout.contains("key: Step_ID\n"), "{stdout}");
    assert!(stdout.contains("match: _VisDM_Step_ID\n"), "{stdout}");
    assert!(stdout.contains("linked: 6 of 36 shapes\n"), "{stdout}");
    // Every one of Visio's own six bindings, re-derived.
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
    assert_eq!(recordsets.matches("<RowKeyValue").count(), 6);
}

/// The refusals: a package without data parts, an unknown
/// `--recordset`, a `--match` no shape carries (a valid empty match
/// that writes an unlinked copy), and the input file untouched
/// through them all.
#[test]
fn link_refusals_name_the_miss() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("out.vsdx");
    // No data parts.
    let err = fails(&link(&corpus("connectors1.vsdx"), &out, "Step_ID"));
    assert!(err.contains("carries no data-linking parts"), "{err}");
    assert!(!out.exists(), "the refusal writes nothing");

    // Data parts, unknown recordset.
    let embedded = tmp.path().join("embedded.vsdx");
    ok(&run(&[
        "data".into(),
        "import".into(),
        s(corpus("visio_basic_flowchart_test.csv")),
        "-o".into(),
        s(&embedded),
    ]));
    let err = fails(&run(&[
        "data".into(),
        "link".into(),
        s(&embedded),
        "-o".into(),
        s(&out),
        "--recordset".into(),
        "9".into(),
        "--match".into(),
        "Step_ID".into(),
    ]));
    assert!(err.contains("no data recordset with ID 9"), "{err}");

    // A --match nothing carries: a valid EMPTY match — exit 0, the
    // report says zero linked, and the copy still writes.
    let proc = link(&embedded, &out, "Nothing");
    let stdout = ok(&proc);
    assert!(stdout.contains("linked: 0 of 0 shapes\n"), "{stdout}");
    assert!(stdout.contains("wrote: "), "{stdout}");
    assert!(out.exists());
}

/// `-o` may not name the input (or a hardlink to it): the link
/// writes a copy and the input stays untouched — the same contract
/// `import`'s embed enforces.
#[test]
fn out_aliasing_the_input_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let embedded = tmp.path().join("embedded.vsdx");
    ok(&run(&[
        "data".into(),
        "import".into(),
        s(corpus("visio_basic_flowchart_test.csv")),
        "-o".into(),
        s(&embedded),
    ]));
    // The same path.
    let err = fails(&link(&embedded, &embedded, "Step_ID"));
    assert!(err.contains("names the input file itself"), "{err}");
    // A hardlink to it — a different path, the same file, both under
    // the tempdir.
    #[cfg(unix)]
    {
        let hardlink = tmp.path().join("hardlink.vsdx");
        std::fs::hard_link(&embedded, &hardlink).unwrap();
        let err = fails(&link(&embedded, &hardlink, "Step_ID"));
        assert!(err.contains("names the input file itself"), "{err}");
    }
    // And the input still opens afterwards — nothing replaced it.
    assert!(vsdx::Package::open(&embedded).is_ok());
}
