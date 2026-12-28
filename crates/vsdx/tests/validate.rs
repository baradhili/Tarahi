//! Integration tests for #361: the Open-and-Repair validator and the
//! safe-repair pass. Every corrupted variant is built in code from
//! the same committed synthetic package (deterministic, no Microsoft
//! content); a broken builder fails the test, never skips it.

use std::io::Write;
use std::path::{Path, PathBuf};

use vsdx::validate::{read_package_bytes, repair_package, validate_bytes, validate_path, Severity};

/// The knobs of the synthetic package: every corruption the suite
/// diagnoses is one of these fields at a non-default value.
struct Pkg {
    /// Drop the page1 content-type override.
    no_page1_content_type: bool,
    /// The page1 part's bytes (malformed XML in the corrupt variants).
    page1: &'static str,
    /// The pages index (BackPage / duplicate-ID variants).
    pages: &'static str,
    /// The pages rels (dangling/root-relative variants).
    pages_rels: String,
}

impl Default for Pkg {
    fn default() -> Self {
        Pkg {
            no_page1_content_type: false,
            page1: PAGE1,
            pages: PAGES,
            pages_rels: pages_rels(false),
        }
    }
}

fn content_types(no_page1: bool) -> String {
    let page1_override = if no_page1 {
        ""
    } else {
        r#"<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>"#
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
{page1_override}
</Types>"#
    )
}

const DOCUMENT: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets><StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/>
</StyleSheet></StyleSheets>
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
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;

fn pages_rels(dangling: bool) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>{extra}
</Relationships>"#,
        extra = if dangling {
            r#"<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page9.xml"/>"#
        } else {
            ""
        }
    )
}

const PAGE1: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
</Shape>
</Shapes>
</PageContents>"#;

/// Build the package's bytes with the given knobs.
fn pkg_bytes(pkg: &Pkg) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    let parts: Vec<(String, String)> = vec![
        (
            "[Content_Types].xml".into(),
            content_types(pkg.no_page1_content_type),
        ),
        (
            "_rels/.rels".into(),
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#
                .into(),
        ),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), pkg.pages.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pkg.pages_rels.clone(),
        ),
        ("visio/pages/page1.xml".into(), pkg.page1.into()),
    ];
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn write_pkg(dir: &Path, name: &str, pkg: &Pkg) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, pkg_bytes(pkg)).unwrap();
    path
}

fn rules(diags: &[vsdx::validate::Diagnostic]) -> Vec<&'static str> {
    diags.iter().map(|d| d.rule_id).collect()
}

#[test]
fn healthy_package_validates_clean() {
    let diags = validate_bytes(&pkg_bytes(&Pkg::default()));
    assert!(diags.is_empty(), "got: {diags:?}");
}

#[test]
fn missing_file_reports_io_read() {
    // An unwritten path inside a FRESH temp dir (round 6): a fixed
    // /nonexistent path depends on the host's filesystem.
    let dir = tempfile::tempdir().unwrap();
    let diags = validate_path(&dir.path().join("drawing.vsdx"));
    assert_eq!(rules(&diags), ["io-read"]);
    assert_eq!(diags[0].severity, Severity::Error);
}

#[test]
fn truncated_zip_is_diagnosed_and_never_repaired() {
    let bytes = pkg_bytes(&Pkg::default());
    let broken = bytes[..bytes.len() - 30].to_vec();
    assert_eq!(rules(&validate_bytes(&broken)), ["zip-open"]);
    // Nothing safe applies to a broken archive — the bytes come back
    // untouched and no repair is claimed.
    let (fixed, applied) = repair_package(&broken);
    assert!(applied.is_empty());
    assert_eq!(fixed, broken);
}

#[test]
fn missing_content_type_override_is_an_error_and_repairs() {
    let pkg = Pkg {
        no_page1_content_type: true,
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let diags = validate_bytes(&bytes);
    assert_eq!(rules(&diags), ["opc-content-type-missing"]);
    assert_eq!(diags[0].part, "visio/pages/page1.xml");
    assert_eq!(diags[0].severity, Severity::Error);

    let (fixed, applied) = repair_package(&bytes);
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].rule_id, "opc-content-type-missing");
    assert!(applied[0].message.contains("override"), "{:?}", applied[0]);
    assert!(
        validate_bytes(&fixed).is_empty(),
        "repaired package validates clean"
    );
    // The repaired package still parses to the same page.
    let doc = vsdx::parse::parse_bytes(&fixed).unwrap();
    assert_eq!(doc.pages.len(), 1);
}

#[test]
fn dangling_relationship_is_an_error_and_prunes() {
    let pkg = Pkg {
        pages_rels: pages_rels(true),
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let diags = validate_bytes(&bytes);
    assert_eq!(rules(&diags), ["opc-dangling-rel"]);
    assert!(diags[0].message.contains("page9.xml"), "{:?}", diags[0]);

    let (fixed, applied) = repair_package(&bytes);
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].rule_id, "opc-dangling-rel");
    assert!(applied[0].message.contains("rId2"), "{:?}", applied[0]);
    assert!(validate_bytes(&fixed).is_empty());
    // The surviving page rel still opens the page.
    let doc = vsdx::parse::parse_bytes(&fixed).unwrap();
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].shapes.len(), 1);
}

const MALFORMED_PAGE1: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<Shapes>
<Shape ID='1'></Shapes>"#;

#[test]
fn malformed_page_part_is_dropped_by_repair_and_opens_empty() {
    let pkg = Pkg {
        page1: MALFORMED_PAGE1,
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    // The malformed part fails the parse (the whole open, on main)
    // and the validator names it.
    assert!(vsdx::parse::parse_bytes(&bytes).is_err());
    let diags = validate_bytes(&bytes);
    assert!(rules(&diags).contains(&"xml-malformed"), "got: {diags:?}");
    assert!(
        diags.iter().any(|d| d.part == "visio/pages/page1.xml"),
        "got: {diags:?}"
    );

    let (fixed, applied) = repair_package(&bytes);
    // THREE repairs: the part dropped, its stale override removed,
    // then the page rel that pointed at it pruned (the drop dangles
    // it).
    assert_eq!(applied.len(), 3, "got: {applied:?}");
    assert_eq!(applied[0].rule_id, "xml-malformed");
    assert!(applied[0].message.contains("dropped"), "{:?}", applied[0]);
    assert_eq!(applied[1].rule_id, "opc-content-type-stale");
    assert_eq!(applied[2].rule_id, "opc-dangling-rel");
    // The repaired package carries no ERRORS and OPENS — the page
    // survives with an empty shape tree (the stencil-page
    // semantics). The one WARNING is the index's now-unresolved rId
    // (the #434 class), and it stays: the page has no part, and a
    // save invents none.
    let remaining = validate_bytes(&fixed);
    assert!(
        remaining.iter().all(|d| d.severity != Severity::Error),
        "got: {remaining:?}"
    );
    assert_eq!(rules(&remaining), ["opc-index-rel-unresolved"]);
    let doc = vsdx::parse::parse_bytes(&fixed).unwrap();
    assert_eq!(doc.pages.len(), 1);
    assert!(doc.pages[0].shapes.is_empty());
}

#[test]
fn malformed_pages_index_is_never_dropped() {
    // The pages INDEX is structural: its corruption stays a reported
    // error — dropping it would leave no document to reopen.
    let pkg = Pkg {
        pages: "<Pages xmlns='…'><Page", // truncated mid-tag
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    assert!(rules(&validate_bytes(&bytes)).contains(&"xml-malformed"));
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied.is_empty(),
        "structural parts are protected: {applied:?}"
    );
    assert_eq!(fixed, bytes, "nothing changed");
}

#[test]
fn model_reference_rules_report_on_a_parsed_document() {
    // Duplicate sibling shape IDs + a master reference nothing
    // defines + a BackPage no page carries — all warnings over a
    // package that still parses and opens.
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1' BackPage='7'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' Master='99' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
</Shape>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='2.25'/><Cell N='PinY' V='2.5'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='0.5'/><Cell N='LocPinY' V='0.5'/>
</Shape>
</Shapes>
</PageContents>"#;
    let pkg = Pkg {
        pages,
        page1,
        ..Pkg::default()
    };
    let diags = validate_bytes(&pkg_bytes(&pkg));
    let mut got = rules(&diags);
    got.sort_unstable();
    assert_eq!(
        got,
        [
            "ref-backpage-missing",
            "ref-duplicate-shape-id",
            "ref-master-missing"
        ],
        "got: {diags:?}"
    );
    assert!(diags.iter().all(|d| d.severity == Severity::Warning));
    // The duplicate reports ONCE for the pair, not once per shape.
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.rule_id == "ref-duplicate-shape-id")
            .count(),
        1
    );
}

#[test]
fn prefixed_relationship_parts_read_like_canonical_ones() {
    // The #434 spelling: a namespace-prefixed <ns0:Relationship>
    // element. The validator reads local names, so the package
    // validates clean — the diagnosis layer never false-positives on
    // a package the writer may emit.
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    let parts: Vec<(String, String)> = vec![
        (
            "_rels/.rels".into(),
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ns0:Relationships xmlns:ns0="http://schemas.openxmlformats.org/package/2006/relationships">
<ns0:Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</ns0:Relationships>"#
                .into(),
        ),
        ("[Content_Types].xml".into(), content_types(false)),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ns0:Relationships xmlns:ns0="http://schemas.openxmlformats.org/package/2006/relationships">
<ns0:Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<ns0:Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page9.xml"/>
</ns0:Relationships>"#
                .into(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ];
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    // The validator's own rels layer READS the prefixed spelling
    // (#434 diagnosed the package layer's miss, fixed there): the
    // valid target resolves AND a prefixed entry to a MISSING part
    // still dangles — a reader that ignored prefixed entries
    // entirely would fail the second half. Whether the whole package
    // parses is the package layer's question (parse-failed before
    // #434's fix lands, clean after), so only the rels claims are
    // pinned.
    let diags = validate_bytes(&bytes);
    let dangling: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "opc-dangling-rel")
        .collect();
    assert_eq!(dangling.len(), 1, "got: {diags:?}");
    assert!(
        dangling[0].message.contains("page9.xml"),
        "{:?}",
        dangling[0]
    );
}

#[test]
fn external_relationships_are_not_dangling() {
    // A hyperlink relationship with TargetMode="External" points at
    // the web, not a package part — never a dangling-rel finding and
    // never pruned by repair.
    let pages_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/drawing" TargetMode="External"/>
</Relationships>"#;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    let parts: Vec<(String, String)> = vec![
        ("[Content_Types].xml".into(), content_types(false)),
        (
            "_rels/.rels".into(),
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#
                .into(),
        ),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), pages_rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ];
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    assert!(validate_bytes(&bytes).is_empty());
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty());
    assert_eq!(fixed, bytes);
}

// -- path-level smoke -----------------------------------------------------

#[test]
fn validate_path_reads_and_reports() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_pkg(dir.path(), "broken.vsdx", &Pkg::default());
    assert!(validate_path(&path).is_empty());
    let pkg = Pkg {
        no_page1_content_type: true,
        ..Pkg::default()
    };
    let path = write_pkg(dir.path(), "broken.vsdx", &pkg);
    assert_eq!(rules(&validate_path(&path)), ["opc-content-type-missing"]);
}

#[test]
fn root_relative_relationship_targets_resolve_from_the_package_root() {
    // OPC: a Target beginning with `/` is package-root-relative — the
    // owning part's directory must not be applied (CodeRabbit: such a
    // target in the pages rels used to double-resolve and read as
    // dangling). The OPENER agrees (round 4): `parse_bytes` resolves
    // the same way, and the page opens with its shape — a validator
    // that accepted a target the opener could not read would be
    // worse than useless here.
    let pkg = Pkg {
        pages_rels: pages_rels(false).replace(
            r#"Target="page1.xml""#,
            r#"Target="/visio/pages/page1.xml""#,
        ),
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let diags = validate_bytes(&bytes);
    assert!(
        !diags.iter().any(|d| d.rule_id == "opc-dangling-rel"),
        "got: {diags:?}"
    );
    let doc = vsdx::parse::parse_bytes(&bytes)
        .unwrap_or_else(|e| panic!("the opener resolves the same target: {e:#}"));
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(
        doc.pages[0].shapes.len(),
        1,
        "the page's shape survived the round trip through the rel"
    );
}

#[test]
fn a_structural_rels_part_is_never_dropped_by_repair() {
    // A malformed `_rels/.rels` stays a reported error — dropping it
    // would strand the package-to-document relationship entirely
    // (CodeRabbit: only the index PARTS were protected).
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    let parts: Vec<(String, String)> = vec![
        ("[Content_Types].xml".into(), content_types(false)),
        // Truncated mid-attribute.
        ("_rels/.rels".into(), r#"<Relationships xmlns="#.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), pages_rels(false)),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ];
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    assert!(rules(&validate_bytes(&bytes)).contains(&"xml-malformed"));
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied.is_empty(),
        "rels parts are never dropped: {applied:?}"
    );
    assert_eq!(fixed, bytes);
}

#[test]
fn multi_root_fragments_are_malformed() {
    // quick-xml pulls `<a/><b/>` clean; XML allows exactly one
    // document element (CodeRabbit question, confirmed).
    let pkg = Pkg {
        page1: "<PageContents xmlns='urn:x'><Shapes/></PageContents><Extra/>",
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    assert!(rules(&validate_bytes(&bytes)).contains(&"xml-malformed"));
}

#[test]
fn a_parse_failure_with_clean_package_rules_is_not_clean() {
    // A structurally fine zip whose model still refuses to open (here:
    // nothing but a content-types part) must surface its own error,
    // never an empty report (CodeRabbit question, confirmed).
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    w.start_file("[Content_Types].xml", opts).unwrap();
    w.write_all(content_types(false).as_bytes()).unwrap();
    let bytes = w.finish().unwrap().into_inner();
    assert_eq!(rules(&validate_bytes(&bytes)), ["parse-failed"]);
}

/// The shared parts of the paired-manifest regression family: a
/// package whose page1 is MALFORMED (so repair drops it, leaving a
/// stale page Override) with the manifest passed in — the variants
/// differ only in whether the serializer could re-emit it.
fn paired_manifest_parts(ct: &str) -> Vec<u8> {
    let pkg = Pkg {
        page1: MALFORMED_PAGE1,
        ..Pkg::default()
    };
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    let parts: Vec<(String, String)> = vec![
        ("[Content_Types].xml".into(), ct.into()),
        (
            "_rels/.rels".into(),
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#
                .into(),
        ),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false),
        ),
        ("visio/pages/page1.xml".into(), pkg.page1.into()),
    ];
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        std::io::Write::write_all(&mut w, data.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[test]
fn sibling_overrides_survive_the_rebuild_amid_paired_tags() {
    // The stale-override strip rebuilds from parsed entries (round 2:
    // substring surgery on `<Override ...></Override>` used to eat
    // the NEXT entry too). What survives is the SIBLING OVERRIDE —
    // the paired spelling is the input to the regression; the
    // rebuilt canonical part drops it (round 4). Round 5 puts the
    // STALE page Override FIRST: with the surviving main Override
    // before it, a parser that missed everything after the first
    // paired tag would still pass — the exact bug round 5 fixed in
    // `parse_content_types`. Round 6 types the survivor
    // `application/xml`, DELIBERATELY unlike the `drawing.main+xml`
    // a reconstruction from the document relationship would guess —
    // the exact-value assert now distinguishes retention from
    // reconstruction. Round 8 splits the trailing comment out into
    // its own test: a comment makes the manifest non-rebuildable.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types">
<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<ct:Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"></ct:Override>
<ct:Override PartName="/visio/document.xml" ContentType="application/xml"></ct:Override>
</ct:Types>"#;
    let bytes = paired_manifest_parts(ct);
    let (fixed, applied) = repair_package(&bytes);
    // The drop + the dangling page rel pruned; the document part's
    // override SURVIVES the stale strip, and the rebuilt
    // content-types carries the canonical namespace.
    assert!(
        applied.iter().any(|r| r.rule_id == "xml-malformed"),
        "got: {applied:?}"
    );
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "opc-content-type-stale" && r.part == "visio/pages/page1.xml"),
        "the stale override was stripped: {applied:?}"
    );
    let ct = extract_part(&fixed, "[Content_Types].xml");
    assert!(
        ct.contains(r#"<Override PartName="/visio/document.xml" ContentType="application/xml"/>"#),
        "the sibling override survived with its exact media type (round 5): {ct}"
    );
    assert!(
        !ct.contains("page1.xml"),
        "the stale override is gone: {ct}"
    );
    assert!(
        ct.contains(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#
        ),
        "the canonical namespace: {ct}"
    );
    // No ERRORS remain; the pruned page rel leaves the index's rId
    // unresolved (a warning the next save clears).
    let remaining = validate_bytes(&fixed);
    assert!(
        remaining.iter().all(|d| d.severity != Severity::Error),
        "got: {remaining:?}"
    );
}

#[test]
fn a_manifest_the_serializer_cannot_reemit_is_left_alone() {
    // Round 8 `ct_rebuildable`: a trailing comment (or any markup
    // `rebuild_content_types` cannot re-emit) makes the manifest
    // non-rebuildable, and BOTH manifest repairs decline — the stale
    // strip (page1's override would name a dropped part) and the
    // coverage additions (pages.xml has no Override and no Default
    // for its extension). The part keeps its ORIGINAL bytes — the
    // comment survives — and the uncovered index stays an ERROR the
    // operator sees, instead of a "repair" that silently deletes
    // documentation the package author wrote.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types">
<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<ct:Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"></ct:Override>
<ct:Override PartName="/visio/document.xml" ContentType="application/xml"></ct:Override>
<!-- a trailing comment mentioning </Types> -->
</ct:Types>"#;
    let bytes = paired_manifest_parts(ct);
    let (fixed, applied) = repair_package(&bytes);
    // The malformed page still DROPS (its own rule), but no manifest
    // repair touched the part.
    assert!(
        applied.iter().any(|r| r.rule_id == "xml-malformed"),
        "got: {applied:?}"
    );
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id.starts_with("opc-content-type")),
        "no manifest repair fires on a non-rebuildable part: {applied:?}"
    );
    let rebuilt = extract_part(&fixed, "[Content_Types].xml");
    assert_eq!(
        rebuilt, ct,
        "the manifest keeps its original bytes, comment and stale override intact"
    );
    // The uncovered pages index remains an ERROR — the honest report
    // for a manifest repair declined.
    let remaining = validate_bytes(&fixed);
    assert!(
        remaining
            .iter()
            .any(|d| d.rule_id == "opc-content-type-missing" && d.part == "visio/pages/pages.xml"),
        "the coverage error stands: {remaining:?}"
    );
}

#[test]
fn an_incomplete_manifest_declaration_blocks_the_rebuild() {
    // The manifest read takes a Default by Extension and ContentType,
    // an Override by PartName and ContentType; a declaration missing
    // one is dropped by that read — and the rebuild gate accepted the
    // manifest all the same, so an unrelated coverage repair re-emitted
    // it WITHOUT the declaration. The last case is one the two readers
    // classify apart: an Override carrying an Extension is a Default to
    // the opener and nothing to the validator.
    //
    // A declaration is now complete for its kind, or the manifest is
    // left as stored: both manifest repairs decline, as for a comment.
    for declaration in [
        r#"<ct:Default Extension="png"/>"#,
        r#"<ct:Default ContentType="image/png"/>"#,
        r#"<ct:Override PartName="/visio/pages/page1.xml"/>"#,
        r#"<ct:Override ContentType="application/vnd.ms-visio.page+xml"/>"#,
        r#"<ct:Override Extension="png" ContentType="image/png"/>"#,
    ] {
        let ct = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types">
<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<ct:Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"></ct:Override>
{declaration}
</ct:Types>"#
        );
        let bytes = paired_manifest_parts(&ct);
        let (fixed, applied) = repair_package(&bytes);
        assert!(
            applied.iter().any(|r| r.rule_id == "xml-malformed"),
            "{declaration}: the malformed page still drops: {applied:?}"
        );
        assert!(
            !applied
                .iter()
                .any(|r| r.rule_id.starts_with("opc-content-type")),
            "{declaration}: no manifest repair fires on a non-rebuildable part: {applied:?}"
        );
        assert_eq!(
            extract_part(&fixed, "[Content_Types].xml"),
            ct,
            "{declaration}: the manifest keeps its original bytes"
        );
    }
}

#[test]
fn a_complete_manifest_declaration_stays_rebuildable() {
    // The control: both kinds, complete, with a declaration the gate
    // takes as declared — the manifest rebuilds as before.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types">
<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<ct:Default Extension="png" ContentType="image/png"></ct:Default>
<ct:Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"></ct:Override>
</ct:Types>"#;
    let bytes = paired_manifest_parts(ct);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id.starts_with("opc-content-type")),
        "the manifest repairs fire on a rebuildable part: {applied:?}"
    );
    let rebuilt = extract_part(&fixed, "[Content_Types].xml");
    assert!(rebuilt.contains(r#"Extension="png""#), "{rebuilt}");
    assert!(
        !rebuilt.contains("/visio/pages/page1.xml"),
        "the stale override is stripped: {rebuilt}"
    );
}

/// One part's bytes out of a package, for repair-output assertions.
fn extract_part(bytes: &[u8], name: &str) -> String {
    let mut r = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    for i in 0..r.len() {
        let mut entry = r.by_index(i).unwrap();
        if entry.name().map(|n| n == name).unwrap_or(false) {
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut buf).unwrap();
            return String::from_utf8_lossy(&buf).into_owned();
        }
    }
    panic!("part {name} not present");
}

#[test]
fn an_unreliable_structural_discovery_disables_drops() {
    // The root rels truncated BEFORE any relationship: the protected
    // set is empty and unreliable, so a malformed document part must
    // NOT be dropped (round 2: it used to pass the selector).
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    let parts: Vec<(String, String)> = vec![
        ("[Content_Types].xml".into(), content_types(false)),
        ("_rels/.rels".into(), r#"<Relationships xmlns="#.into()),
        // Malformed, and structural — but discovery cannot know that.
        ("visio/document.xml".into(), "<VisioDocument".into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), pages_rels(false)),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ];
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied.is_empty(),
        "no repair without discovery: {applied:?}"
    );
    assert_eq!(fixed, bytes);
}

#[test]
fn a_malformed_rels_part_is_pruned_never_rebuilt() {
    // The rels part itself truncated: its parsed PREFIX has a
    // dangling entry, but rebuilding from the prefix would discard
    // the unparsed tail (round 2 question, confirmed) — the part is
    // left alone and its malformed diagnostic stands.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="missing.xml"/>
<Relationship Id="rId3" Type="http://schemas.microsoft.com/visio"#;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    let parts: Vec<(String, String)> = vec![
        ("[Content_Types].xml".into(), content_types(false)),
        (
            "_rels/.rels".into(),
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#
                .into(),
        ),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ];
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    assert!(rules(&validate_bytes(&bytes)).contains(&"xml-malformed"));
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
        "the malformed rels is not pruned from: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
        rels,
        "the malformed part is byte-identical"
    );
}

#[test]
fn three_same_id_siblings_report_one_duplicate() {
    let page1 = r#"<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='1'/><Cell N='PinY' V='1'/><Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='0.5'/><Cell N='LocPinY' V='0.5'/>
</Shape>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='2'/><Cell N='PinY' V='1'/><Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='0.5'/><Cell N='LocPinY' V='0.5'/>
</Shape>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='3'/><Cell N='PinY' V='1'/><Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='0.5'/><Cell N='LocPinY' V='0.5'/>
</Shape>
</Shapes>
</PageContents>"#;
    let pkg = Pkg {
        page1,
        ..Pkg::default()
    };
    let diags = validate_bytes(&pkg_bytes(&pkg));
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.rule_id == "ref-duplicate-shape-id")
            .count(),
        1,
        "one report per duplicated ID: {diags:?}"
    );
}

/// The shared root rels of the hand-built packages below.
const ROOT_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;

fn build_pkg(parts: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

#[test]
fn an_extensionless_part_needs_an_override_even_with_an_xml_default() {
    // A part literally named `xml` has no extension — `Default
    // Extension="xml"` must not cover it (round 3). The Default is
    // PRESENT (round 4): with it absent, a `part_ext` regression
    // returning Some("xml") would still leave the part uncovered and
    // the test would pass either way. `docProps/app.xml` is the
    // control the Default genuinely covers.
    let ct = content_types(false).replace(
        r#"<Default Extension="rels""#,
        concat!(
            r#"<Default Extension="xml" ContentType="application/xml"/>"#,
            "\n",
            r#"<Default Extension="rels""#
        ),
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("docProps/app.xml".into(), b"<Properties/>".to_vec()),
        ("xml".into(), b"<a/>".to_vec()),
    ]);
    let hits: Vec<_> = validate_bytes(&bytes)
        .into_iter()
        .filter(|d| d.rule_id == "opc-content-type-missing")
        .collect();
    assert_eq!(hits.len(), 1, "only the extensionless part: {hits:?}");
    assert_eq!(hits[0].part, "xml");
}

#[test]
fn part_names_compare_case_insensitively() {
    // OPC part-name equivalence: a target spelled in different case
    // resolves (round 3) — no dangling, no repair. The OPENER agrees
    // (round 5): `Package::part` falls back to a case-insensitive
    // lookup, so the page opens with its shape — a validator that
    // accepted a spelling the opener dropped would be a trap.
    let pkg = Pkg {
        pages_rels: pages_rels(false).replace(r#"Target="page1.xml""#, r#"Target="PAGE1.xml""#),
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let diags = validate_bytes(&bytes);
    assert!(
        !diags.iter().any(|d| d.rule_id == "opc-dangling-rel"),
        "got: {diags:?}"
    );
    let doc = vsdx::parse::parse_bytes(&bytes)
        .unwrap_or_else(|e| panic!("the opener resolves the same spelling: {e:#}"));
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].shapes.len(), 1);
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty());
    assert_eq!(fixed, bytes);
}

#[test]
fn foreign_namespace_relationship_elements_are_not_relationships() {
    // `<x:Relationship>` under a DIFFERENT namespace is extension
    // markup, not an OPC relationship — even pointed at a missing
    // part it must not dangle (and repair must not prune it).
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<x:Relationships xmlns:x="http://example.com/extension">
<x:Relationship Id="rId1" Type="http://example.com/whatever" Target="missing.xml"/>
</x:Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        !diags.iter().any(|d| d.rule_id == "opc-dangling-rel"),
        "extension markup is not a relationship: {diags:?}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty());
    assert_eq!(fixed, bytes);
}

#[test]
fn a_utf16_part_is_reported_and_never_dropped() {
    // A healthy UTF-16 page must not be judged malformed through
    // lossy decoding (round 3): its own diagnosis, and repair leaves
    // it byte-identical.
    let utf16_page: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(
            "<PageContents xmlns='urn:x'/>"
                .encode_utf16()
                .flat_map(|u| u.to_le_bytes()),
        )
        .collect();
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), utf16_page.clone()),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        diags
            .iter()
            .any(|d| d.rule_id == "xml-encoding-unsupported"),
        "got: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d.rule_id == "xml-malformed" && d.part == "visio/pages/page1.xml"),
        "never judged malformed: {diags:?}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "the part is never touched: {applied:?}");
    // RAW BYTES (round 7): a lossy-decoded compare could pass on
    // changed bytes that decode to the same replacement characters.
    assert_eq!(
        extract_part_bytes(&fixed, "visio/pages/page1.xml"),
        utf16_page
    );
}

#[test]
fn trailing_garbage_after_a_balanced_rels_root_is_malformed() {
    // Text after the document element used to pass the checker,
    // letting repair rebuild the part and discard the tail (round 3).
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="missing.xml"/>
</Relationships>garbage"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            rels.as_bytes().to_vec(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the trailing garbage is a defect"
    );
    // The dangling entry in that part is NOT pruned (its part is
    // malformed — never rebuilt).
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
        "got: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
        rels
    );
}

#[test]
fn an_index_entry_referencing_an_undefined_relationship_warns() {
    // The #434 class as its own rule: the pages index names rId9,
    // which its rels never defines — the page opens EMPTY, a warning
    // the next save clears.
    let pkg = Pkg {
        pages_rels: pages_rels(false).replace("rId1", "rId9"),
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let diags = validate_bytes(&bytes);
    assert_eq!(
        rules(&diags),
        ["opc-index-rel-unresolved"],
        "got: {diags:?}"
    );
    assert_eq!(diags[0].severity, Severity::Warning);
    // Not repairable — nothing is applied.
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty());
    assert_eq!(fixed, bytes);
}

#[test]
fn a_main_part_at_a_non_conventional_path_keeps_its_role_type() {
    // The coverage repair types the part from its structural ROLE
    // (the /document relationship), not just the conventional path
    // (round 3). A package without the blanket xml Default: every
    // part relies on its override, and the main part's is missing.
    let root_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="drawing/main.xml"/>
</Relationships>"#;
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), root_rels.into()),
        ("drawing/main.xml".into(), DOCUMENT.into()),
        (
            "drawing/_rels/main.xml.rels".into(),
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</Relationships>"#
                .into(),
        ),
        ("drawing/pages/pages.xml".into(), PAGES.into()),
        (
            "drawing/pages/_rels/pages.xml.rels".into(),
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#
                .into(),
        ),
        ("drawing/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    let main = applied
        .iter()
        .find(|r| r.part == "drawing/main.xml")
        .expect("the main part is uncovered");
    assert!(
        main.message.contains("drawing.main+xml"),
        "typed from the role: {main:?}"
    );
    // The page CONTENT part at this non-conventional path is typed
    // from its INDEX RELATIONSHIP (round 4) — `drawing/pages/page1.xml`
    // matches no path convention, and generic application/xml is the
    // type Visio drops pages over (#345).
    let page = applied
        .iter()
        .find(|r| r.part == "drawing/pages/page1.xml")
        .expect("the page part is uncovered");
    assert!(
        page.message.contains("page+xml"),
        "typed from the index relationship: {page:?}"
    );
    let ct = extract_part(&fixed, "[Content_Types].xml");
    assert!(
        ct.contains(r#"ContentType="application/vnd.ms-visio.page+xml""#),
        "the rebuilt part carries the page type: {ct}"
    );
    let remaining = validate_bytes(&fixed);
    assert!(
        remaining.iter().all(|d| d.severity != Severity::Error),
        "got: {remaining:?}"
    );
}

// -- CodeRabbit round 4 ----------------------------------------------------

#[test]
fn mixed_prefix_relationship_entries_are_all_read() {
    // Namespace-equal entries under a DIFFERENT prefix than the root's
    // are relationships too (round 4): the prefix-spelling match used
    // to skip `rel:Relationship`, so a prune of the sibling would
    // rebuild the part without it — the package would lose its only
    // healthy page link.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<rel:Relationship xmlns:rel="http://schemas.openxmlformats.org/package/2006/relationships" Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="missing.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            rels.as_bytes().to_vec(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let diags = validate_bytes(&bytes);
    let dangling: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "opc-dangling-rel")
        .collect();
    assert_eq!(dangling.len(), 1, "only rId2 dangles: {diags:?}");
    assert!(dangling[0].message.contains("rId2"), "{:?}", dangling[0]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "opc-dangling-rel" && r.message.contains("rId2")),
        "got: {applied:?}"
    );
    let rebuilt = extract_part(&fixed, "visio/pages/_rels/pages.xml.rels");
    assert!(
        rebuilt.contains(r#"Id="rId1""#) && !rebuilt.contains("rId2"),
        "the prefixed healthy entry survives the prune: {rebuilt}"
    );
    let doc = vsdx::parse::parse_bytes(&fixed)
        .unwrap_or_else(|e| panic!("the repaired package opens: {e:#}"));
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].shapes.len(), 1);
}

#[test]
fn structural_discovery_records_stored_spellings() {
    // A rel target spelled `pages/PAGES.xml` resolves (OPC
    // case-insensitivity) to the stored `pages.xml`; the protected
    // set must carry the STORED name (round 4) — the rel's own
    // casing used to miss the exact compare and let repair drop a
    // malformed pages index it was supposed to protect.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/PAGES.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        // The malformed pages INDEX, stored lowercase.
        ("visio/pages/pages.xml".into(), "<Pages".into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.part == "visio/pages/pages.xml"),
        "the malformed index is protected by its stored name: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/pages.xml"),
        "<Pages",
        "the protected part is byte-identical"
    );
}

#[test]
fn a_missing_index_rels_sidecar_still_warns_on_undefined_ids() {
    // The pages index names rId1 and its ENTIRE rels part is absent:
    // the sidecar defines nothing, and the same unresolved-id warning
    // fires as for an empty sidecar (round 4).
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let diags = validate_bytes(&bytes);
    assert_eq!(
        rules(&diags),
        ["opc-index-rel-unresolved"],
        "got: {diags:?}"
    );
}

#[test]
fn an_invalid_utf8_part_is_reported_and_never_touched() {
    // Strict decoding (round 4): a stray 0xFF inside element text
    // used to lossy-decode to U+FFFD, hide the encoding defect, and
    // expose the part to drop/rebuild from invented characters. Its
    // own diagnosis, byte-identical through repair.
    let page: Vec<u8> =
        b"<?xml version=\"1.0\"?><PageContents xmlns='urn:x'>\xFF</PageContents>".to_vec();
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), page.clone()),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        diags
            .iter()
            .any(|d| d.rule_id == "xml-encoding-unsupported" && d.part == "visio/pages/page1.xml"),
        "got: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d.rule_id == "xml-malformed" && d.part == "visio/pages/page1.xml"),
        "invalid UTF-8 is not judged malformed: {diags:?}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "the part is never touched: {applied:?}");
    assert_eq!(extract_part_bytes(&fixed, "visio/pages/page1.xml"), page);
}

/// [`extract_part`] for parts that are not UTF-8.
fn extract_part_bytes(bytes: &[u8], name: &str) -> Vec<u8> {
    let mut r = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    for i in 0..r.len() {
        let mut entry = r.by_index(i).unwrap();
        if entry.name().map(|n| n == name).unwrap_or(false) {
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut buf).unwrap();
            return buf;
        }
    }
    panic!("part {name} not present");
}

#[test]
fn a_malformed_content_types_part_is_never_rebuilt() {
    // Trailing text after `</Types>` is malformed; the declarations
    // still parse as a prefix, and a rebuild would silently discard
    // the tail while reporting only the override addition (round 4).
    // The malformed part stays byte-identical; the missing page1
    // override is NOT added through it.
    let ct = content_types(true) + "trailing";
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.clone().into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the trailing text is a defect"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "opc-content-type-missing"
                || r.rule_id == "opc-content-type-stale"),
        "a malformed content-types part is not rebuilt: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "[Content_Types].xml"),
        ct,
        "the malformed part is byte-identical"
    );
}

// -- CodeRabbit round 5 ----------------------------------------------------

#[test]
fn zip_entries_normalizing_to_one_part_name_are_rejected() {
    // `/visio/pages/page1.xml` beside `visio/pages/page1.xml` map to
    // one key; the read used to silently keep one payload (round 5).
    // The collision is a `zip-open` error and repair is a no-op.
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in [
        ("[Content_Types].xml", content_types(false)),
        ("_rels/.rels", ROOT_RELS.to_string()),
        ("visio/document.xml", DOCUMENT.to_string()),
        ("visio/_rels/document.xml.rels", DOC_RELS.to_string()),
        ("visio/pages/pages.xml", PAGES.to_string()),
        ("visio/pages/_rels/pages.xml.rels", pages_rels(false)),
        ("visio/pages/page1.xml", PAGE1.to_string()),
        ("/visio/pages/page1.xml", "<dup/>".to_string()),
    ] {
        w.start_file(name, opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    assert_eq!(rules(&validate_bytes(&bytes)), ["zip-open"]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty());
    assert_eq!(fixed, bytes);
}

#[test]
fn cdata_after_a_balanced_rels_root_is_malformed() {
    // CDATA after the document element is markup, never legal
    // trailing content (round 5) — the event used to fall through
    // unjudged, so a rebuild could discard the tail.
    let rels = format!(
        "{rels}<![CDATA[tail]]>",
        rels = pages_rels(true) // rId2 dangles — a prune would rebuild
    );
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            rels.clone().into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the CDATA tail is a defect"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
        "the malformed part is not rebuilt: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
        rels
    );
}

#[test]
fn a_character_reference_after_a_balanced_rels_root_is_malformed() {
    // `&#65;` after the document element is character data outside
    // it, as much as raw text is — the GeneralRef event fell through
    // unjudged, so the tail passed and a rebuild could discard it.
    // Inside the root a reference is ordinary content.
    for tail in ["&#65;", "&amp;"] {
        let rels = format!(
            "{rels}{tail}",
            rels = pages_rels(true) // rId2 dangles — a prune would rebuild
        );
        let bytes = build_pkg(vec![
            (
                "[Content_Types].xml".into(),
                content_types(false).into_bytes(),
            ),
            ("_rels/.rels".into(), ROOT_RELS.into()),
            ("visio/document.xml".into(), DOCUMENT.into()),
            ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                rels.clone().into_bytes(),
            ),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
        ]);
        assert!(
            rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
            "the {tail} tail is a defect"
        );
        let (fixed, applied) = repair_package(&bytes);
        assert!(
            !applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
            "the malformed part is not rebuilt: {applied:?}"
        );
        assert_eq!(
            extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
            rels
        );
    }
    // Inside the root the same reference is content: no defect.
    let inside = pages_rels(false).replace("</Relationships>", "&#65;</Relationships>");
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            inside.into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        !rules(&diags).contains(&"xml-malformed"),
        "a reference inside the root is content: {diags:?}"
    );
}

/// #493: a page referencing entities nothing declares — in text and in
/// an attribute value. The opener keeps both verbatim (the part opens
/// here), Visio refuses the file, so the validator WARNS naming the
/// part and the reference — never an `xml-malformed` error, which
/// would make repair drop readable content.
const ENTITY_PAGE1: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
  <Cell N='Comment' V='see &bar; for details'/>
  <Text>Budget &foo; total</Text>
</Shape>
</Shapes>
</PageContents>"#;

#[test]
fn undeclared_entity_references_warn_and_never_drop() {
    let pkg = Pkg {
        page1: ENTITY_PAGE1,
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let diags = validate_bytes(&bytes);
    let entity: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "xml-entity-undeclared")
        .collect();
    assert_eq!(entity.len(), 2, "got: {diags:?}");
    for d in &entity {
        assert_eq!(d.part, "visio/pages/page1.xml");
        assert_eq!(d.severity, Severity::Warning);
    }
    // Document order: the Cell's attribute reference, then the Text
    // content one — each named with where it sits.
    assert!(
        entity[0].message.contains("&bar; in attribute V of <Cell>"),
        "got: {:?}",
        entity[0].message
    );
    assert!(
        entity[1].message.contains("&foo; in text content"),
        "got: {:?}",
        entity[1].message
    );
    // The part is WELL-FORMED — the symptom the rule exists for.
    assert!(!rules(&diags).contains(&"xml-malformed"), "got: {diags:?}");
    // The opener accepts the part unchanged.
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].shapes.len(), 1);
    // Repair leaves it untouched: no applied row, byte-identical part.
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "got: {applied:?}");
    assert_eq!(extract_part(&fixed, "visio/pages/page1.xml"), ENTITY_PAGE1);
}

#[test]
fn declared_references_and_cdata_never_warn() {
    // The references XML itself declares — the five predefined
    // entities and decimal/hex character references, in text and in
    // attribute values — and a reference inside CDATA (literal text,
    // never a reference) stay silent.
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
  <Cell N='Comment' V='a &quot;quoted&quot; word'/>
  <Text>AT&amp;T grew &#65;&#x41;<![CDATA[&undeclared;]]></Text>
</Shape>
</Shapes>
</PageContents>"#;
    let pkg = Pkg {
        page1,
        ..Pkg::default()
    };
    let diags = validate_bytes(&pkg_bytes(&pkg));
    assert!(diags.is_empty(), "got: {diags:?}");
}

#[test]
fn the_undeclared_reference_list_is_bounded() {
    // The warning list is diagnostic, not an inventory: a part of
    // repeated references names the first hundred and reports the
    // remainder once, so a crafted part cannot grow the report (and
    // its allocations) without bound. The attribute references AFTER
    // the text budget is spent are counted but never retained — the
    // cap applies before the key copy (CodeRabbit on #631), so a huge
    // attribute key beside thousands of references cannot amplify.
    let refs = "&foo;".repeat(105);
    let page1 = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
  <Text>{refs}</Text>
  <Cell N='Note' V='&z1;&z2;&z3;'/>
</Shape>
</Shapes>
</PageContents>"#
    );
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), page1.into_bytes()),
    ]);
    let diags = validate_bytes(&bytes);
    let entity: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "xml-entity-undeclared")
        .collect();
    assert_eq!(entity.len(), 101, "got {} rows", entity.len());
    // 105 text + 3 attribute occurrences: the first hundred named
    // (all of them text — the attribute's budget is spent), the eight
    // beyond reported once.
    assert!(
        entity[100].message.contains("...and 8 more"),
        "got: {:?}",
        entity[100].message
    );
}

#[test]
fn character_references_to_forbidden_code_points_warn() {
    // CodeRabbit on #631 (round 2): XML's Char production excludes
    // U+0000-U+0008, U+000B/U+000C, U+000E-U+001F, the surrogates and
    // U+FFFE/U+FFFF — a reference to one is not a VALID character
    // reference, so it warns like an undeclared reference while the
    // legal forms (tab, LF, space, `A`) stay silent. The form-only
    // check let `&#1;` and `&#xFFFE;` pass.
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
  <Cell N='Comment' V='&#1;&#xFFFE;'/>
  <Text>&#xFFFF;&#9;&#10;&#65; ok</Text>
</Shape>
</Shapes>
</PageContents>"#;
    let pkg = Pkg {
        page1,
        ..Pkg::default()
    };
    let diags = validate_bytes(&pkg_bytes(&pkg));
    let entity: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "xml-entity-undeclared")
        .collect();
    assert_eq!(entity.len(), 3, "got: {diags:?}");
    for reference in ["&#1;", "&#xFFFE;", "&#xFFFF;"] {
        assert!(
            entity
                .iter()
                .any(|d| d.message.contains(&format!("entity reference {reference}"))),
            "{reference} not named: {:?}",
            entity.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
    }
    assert!(
        !rules(&diags).contains(&"xml-malformed"),
        "still a warning, never a drop criterion: {diags:?}"
    );
}

/// #617: a page carrying RAW characters XML 1.0's `Char` production
/// forbids — one in shape text, one in an attribute value. quick-xml
/// is not a validating parser and emits both as ordinary content, so
/// the structure-only scan reported the file clean while every
/// conforming XML processor refuses to open it. The rule ERRORS (that
/// is the class of defect the errors section names) but never drops:
/// the opener reads the part leniently, and repair must leave the
/// recoverable content for the source.
const ILLEGAL_CHAR_PAGE1: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
  <Cell N='Comment' V='bad\u{1}char'/>
  <Text>bad\u{1}char too</Text>
</Shape>
</Shapes>
</PageContents>";

#[test]
fn illegal_characters_error_and_never_drop() {
    let pkg = Pkg {
        page1: ILLEGAL_CHAR_PAGE1,
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let diags = validate_bytes(&bytes);
    let illegal: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "xml-illegal-char")
        .collect();
    assert_eq!(illegal.len(), 2, "got: {diags:?}");
    for d in &illegal {
        assert_eq!(d.part, "visio/pages/page1.xml");
        assert_eq!(d.severity, Severity::Error);
    }
    // Document order: the Cell's attribute value, then the Text
    // content — each named with the character and where it sits.
    assert!(
        illegal[0]
            .message
            .contains("U+0001 in attribute V of <Cell>"),
        "got: {:?}",
        illegal[0].message
    );
    assert!(
        illegal[1].message.contains("U+0001 in text content"),
        "got: {:?}",
        illegal[1].message
    );
    // The part is structurally WELL-FORMED — the exact symptom: the
    // old scan reported clean. Not xml-malformed, so repair has no
    // drop criterion here.
    assert!(!rules(&diags).contains(&"xml-malformed"), "got: {diags:?}");
    // The opener accepts the part unchanged, control characters and
    // all.
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].shapes.len(), 1);
    // Repair leaves it untouched: no applied row, byte-identical part.
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "got: {applied:?}");
    assert_eq!(
        extract_part(&fixed, "visio/pages/page1.xml"),
        ILLEGAL_CHAR_PAGE1
    );
}

#[test]
fn illegal_characters_in_cdata_and_at_the_bmp_edges_error_too() {
    // CDATA is character data as much as a text run is, and U+FFFE
    // (the issue's other evidence character) sits just past the Char
    // production's U+FFFD ceiling like U+0001 sits below U+0020.
    const PAGE1: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
  <Text>bad\u{FFFE}end<![CDATA[raw\u{1}char]]>tail</Text>
</Shape>
</Shapes>
</PageContents>";
    let pkg = Pkg {
        page1: PAGE1,
        ..Pkg::default()
    };
    let diags = validate_bytes(&pkg_bytes(&pkg));
    let illegal: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "xml-illegal-char")
        .collect();
    assert_eq!(illegal.len(), 2, "got: {diags:?}");
    assert!(
        illegal[0].message.contains("U+FFFE in text content"),
        "got: {:?}",
        illegal[0].message
    );
    assert!(
        illegal[1].message.contains("U+0001 in CDATA content"),
        "got: {:?}",
        illegal[1].message
    );
    assert!(!rules(&diags).contains(&"xml-malformed"), "got: {diags:?}");
    let (fixed, applied) = repair_package(&pkg_bytes(&pkg));
    assert!(applied.is_empty(), "got: {applied:?}");
    assert_eq!(extract_part(&fixed, "visio/pages/page1.xml"), PAGE1);
}

#[test]
fn the_illegal_character_list_is_bounded() {
    // The same bound as the undeclared references (#493): a part of
    // repeated control characters names the first hundred and reports
    // the remainder once, so a crafted part cannot grow the report
    // (and its allocations) without bound.
    let bad = "\u{1}".repeat(105);
    let attr_bad = "\u{1}".repeat(3);
    let page1 = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
  <Text>{bad}</Text>
  <Cell N='Note' V='{attr_bad}'/>
</Shape>
</Shapes>
</PageContents>"#
    );
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), page1.into_bytes()),
    ]);
    let diags = validate_bytes(&bytes);
    let illegal: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "xml-illegal-char")
        .collect();
    assert_eq!(illegal.len(), 101, "got {} rows", illegal.len());
    // 105 text + 3 attribute occurrences: the first hundred named
    // (all of them text — the attribute's budget is spent), the eight
    // beyond reported once.
    assert!(
        illegal[100].message.contains("...and 8 more"),
        "got: {:?}",
        illegal[100].message
    );
}

/// The byte offset a diagnostic message reports, parsed out of its
/// `at offset N` tail — the offsets test asserts against positions
/// computed from the part string itself.
fn offset_of(message: &str) -> usize {
    let (_, tail) = message
        .rsplit_once("at offset ")
        .unwrap_or_else(|| panic!("no offset in {message}"));
    tail.parse()
        .unwrap_or_else(|_| panic!("bad offset in {message}"))
}

#[test]
fn illegal_character_offsets_are_exact_and_part_relative() {
    // The reported offsets are byte positions in the part AS STORED
    // (CodeRabbit on #661): each forbidden character names its own
    // position, not its event's end; a CDATA character accounts for
    // the `<![CDATA[` prefix its event starts at; and a BOM-prefixed
    // part includes the stripped BOM's three bytes.
    const PAGE1: &str = concat!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
        "<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>\n",
        "<Shapes>\n",
        "<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>\n",
        "  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>\n",
        "  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>\n",
        "  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>\n",
        "  <Cell N='Comment' V='bad\u{1}char'/>\n",
        "  <Text>bad\u{1}mid\u{1}end<![CDATA[raw\u{1}data]]>tail</Text>\n",
        "</Shape>\n</Shapes>\n</PageContents>",
    );
    let pkg = Pkg {
        page1: PAGE1,
        ..Pkg::default()
    };
    let diags = validate_bytes(&pkg_bytes(&pkg));
    let illegal: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "xml-illegal-char")
        .collect();
    assert_eq!(illegal.len(), 4, "got: {diags:?}");
    // The four forbidden characters at their stored-byte positions:
    // the attribute's value first, then the two in one text run, then
    // the CDATA one.
    let spots: Vec<usize> = PAGE1.match_indices('\u{1}').map(|(i, _)| i).collect();
    assert_eq!(spots.len(), 4);
    assert!(spots[1] != spots[2], "one text run, two positions");
    // The attribute's report keeps the event-end convention (the
    // attribute iterator carries no per-value span), so it names the
    // byte right after its start tag's `/>`.
    let cell = PAGE1.find("<Cell N='Comment'").unwrap();
    let tag_end = cell + PAGE1[cell..].find("/>").unwrap() + "/>".len();
    assert!(
        illegal[0].message.contains("in attribute V of <Cell>"),
        "got: {:?}",
        illegal[0].message
    );
    assert_eq!(offset_of(&illegal[0].message), tag_end);
    assert!(
        illegal[1].message.contains("in text content"),
        "got: {:?}",
        illegal[1].message
    );
    assert_eq!(offset_of(&illegal[1].message), spots[1]);
    assert!(
        illegal[2].message.contains("in text content"),
        "got: {:?}",
        illegal[2].message
    );
    assert_eq!(offset_of(&illegal[2].message), spots[2]);
    assert!(
        illegal[3].message.contains("in CDATA content"),
        "got: {:?}",
        illegal[3].message
    );
    assert_eq!(offset_of(&illegal[3].message), spots[3]);
}

#[test]
fn a_parse_failure_is_still_reported_beside_illegal_character_errors() {
    // An xml-illegal-char error cannot EXPLAIN a parse failure: the
    // opener reads those parts leniently — the raw characters never
    // blocked opening (#617). A package whose document root is also
    // damaged must still say why it cannot open, not point at page
    // text alone; before the carve-out the any-error guard swallowed
    // the parse-failed diagnosis (CodeRabbit on #661).
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        // The opener refuses anything but a `<VisioDocument>` root.
        (
            "visio/document.xml".into(),
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Unexpected/>"
                .as_bytes()
                .to_vec(),
        ),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        (
            "visio/pages/page1.xml".into(),
            ILLEGAL_CHAR_PAGE1.as_bytes().to_vec(),
        ),
    ]);
    let diags = validate_bytes(&bytes);
    assert_eq!(
        rules(&diags),
        ["xml-illegal-char", "xml-illegal-char", "parse-failed"],
        "got: {diags:?}"
    );
}

#[test]
fn diagnostic_context_stays_bounded() {
    // CodeRabbit on #631 (round 2): a supplied part sizes its own
    // element names at will, and 100 capped warnings that each copy a
    // megabyte-scale element name amplify into memory exhaustion
    // during validation. The copied context abbreviates — every
    // warning stays a readable preview no matter how long the name.
    let name = "H".repeat(1_048_576);
    let page1 = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<{name} Note='&foo;'/>
</Shapes>
</PageContents>"#
    );
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), page1.into_bytes()),
    ]);
    let diags = validate_bytes(&bytes);
    let entity: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "xml-entity-undeclared")
        .collect();
    assert_eq!(entity.len(), 1, "got: {diags:?}");
    assert!(
        entity[0].message.len() < 200,
        "the diagnostic context abbreviates: {} bytes",
        entity[0].message.len()
    );
    assert!(
        entity[0]
            .message
            .contains("&foo; in attribute Note of <HHHH"),
        "the preview still names the command, the attribute and the element: {:?}",
        entity[0].message
    );
}

#[test]
fn malformed_character_references_warn() {
    // CodeRabbit on #631: only a WELL-FORMED character reference is
    // one XML declares — `&#xZZ;`, `&#;`, `&#abc;` and `&#0;` (XML has
    // no character 0) are not. A blanket `#` prefix let each pass
    // silently in text and in attribute values while the opener
    // reconstructs them verbatim and Visio refuses the file — they
    // warn like any undeclared reference. The well-formed decimal and
    // hex forms stay silent (declared_references_and_cdata_never_warn).
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
  <Cell N='Comment' V='&#abc;'/>
  <Text>&#xZZ;&#0;&#;</Text>
</Shape>
</Shapes>
</PageContents>"#;
    let pkg = Pkg {
        page1,
        ..Pkg::default()
    };
    let diags = validate_bytes(&pkg_bytes(&pkg));
    let entity: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "xml-entity-undeclared")
        .collect();
    assert_eq!(entity.len(), 4, "got: {diags:?}");
    for reference in ["&#xZZ;", "&#0;", "&#;", "&#abc;"] {
        assert!(
            entity
                .iter()
                .any(|d| d.message.contains(&format!("entity reference {reference}"))),
            "{reference} not named: {:?}",
            entity.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
    }
    assert!(
        !rules(&diags).contains(&"xml-malformed"),
        "still a warning, never a drop criterion: {diags:?}"
    );
    // The opener reconstructs these verbatim too — the part opens.
    assert!(vsdx::parse::parse_bytes(&pkg_bytes(&pkg)).is_ok());
}

#[test]
fn a_doctype_part_is_not_judged_for_entity_references() {
    // A DOCTYPE can declare entities this validator does not read
    // (quick-xml never expands them either way) — the rule stays
    // silent for a part carrying one instead of guessing. The control:
    // the same reference without the DOCTYPE warns (the test above).
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE PageContents [<!ENTITY foo "declared">]>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
  <Text>&foo;</Text>
</Shape>
</Shapes>
</PageContents>"#;
    let pkg = Pkg {
        page1,
        ..Pkg::default()
    };
    let diags = validate_bytes(&pkg_bytes(&pkg));
    assert!(
        !rules(&diags).contains(&"xml-entity-undeclared"),
        "a DOCTYPE part is not judged: {diags:?}"
    );
    assert!(
        !rules(&diags).contains(&"xml-malformed"),
        "a DOCTYPE before the root is legal: {diags:?}"
    );
}

#[test]
fn an_undecodable_relationship_value_leaves_the_sidecar_untouched() {
    // `rel_from` reads through the opener's decoder, which takes a
    // value it cannot decode as a MISSING attribute and stores it
    // empty. The rebuild gate asked only that Id, Type and Target be
    // present, never that they decode: the prune kept rId2 (its
    // target exists) and the rebuild re-emitted it with a synthesized
    // `Type=""` — an entry the opener reads, where it refused the
    // original. Such a sidecar is not rebuildable; its prune declines.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="&undefined;" Target="page1.xml"/>
<Relationship Id="rId3" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page9.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            rels.as_bytes().to_vec(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    // The premise: the opener drops the entry whose Type does not
    // decode, and reads the other two.
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    let ids: Vec<String> = pkg
        .relationships("visio/pages/pages.xml")
        .into_iter()
        .map(|(id, _, _, _)| id)
        .collect();
    assert_eq!(ids, ["rId1", "rId3"], "the opener reads what decodes");
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"opc-dangling-rel"),
        "rId3 dangles"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
        "the sidecar is not rebuilt: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
        rels,
        "the sidecar keeps its original bytes"
    );
    // The diagnostic stands: the honest report for a declined prune.
    assert!(
        rules(&validate_bytes(&fixed)).contains(&"opc-dangling-rel"),
        "the dangling rel is still reported"
    );
}

#[test]
fn an_entry_the_opener_does_not_read_confers_no_role() {
    // `index_roles` typed a part by any internal relationship of the
    // page kind that named it — read by the opener or not. Roles now
    // follow the OPENER'S SELECTION, the relationship Id an index
    // ENTRY carries: a typed sidecar entry no entry selects — an Id
    // missing, or present but unchosen — is nothing to the opener,
    // and its target is typed by the extension fallbacks like any
    // other part, while an entry selecting an EMPTY Id still opens
    // that relationship (the control).
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="unread.dat"/>
<Relationship Id="" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="empty-id.dat"/>
</Relationships>"#;
    // Page-2 selects the empty Id; nothing selects `unread.dat`.
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
<Page ID='1' NameU='Page-2' Name='Page-2'>
<Rel r:id=''/>
</Page>
</Pages>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), pages.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            rels.as_bytes().to_vec(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/unread.dat".into(), PAGE1.into()),
        ("visio/pages/empty-id.dat".into(), PAGE1.into()),
    ]);
    let diags = validate_bytes(&bytes);
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.rule_id == "opc-content-type-missing")
            .count(),
        2,
        "both .dat parts are uncovered: {diags:?}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert_eq!(
        applied
            .iter()
            .filter(|r| r.rule_id == "opc-content-type-missing")
            .count(),
        2,
        "both gain an override: {applied:?}"
    );
    let manifest = extract_part(&fixed, "[Content_Types].xml");
    assert!(
        manifest.contains(
            r#"<Override PartName="/visio/pages/unread.dat" ContentType="application/octet-stream"/>"#
        ),
        "an entry the opener does not read types nothing: {manifest}"
    );
    assert!(
        manifest.contains(
            r#"<Override PartName="/visio/pages/empty-id.dat" ContentType="application/vnd.ms-visio.page+xml"/>"#
        ),
        "an empty Id is read and confers the role: {manifest}"
    );
}

#[test]
fn an_extension_declared_xml_page_is_scanned_and_salvageable() {
    // Effective type over name (round 5): an index-linked page at
    // `sheet.dat` whose Override declares page XML gets the
    // xml-malformed diagnosis and the empty-page salvage whatever
    // its name — the suffix checks used to skip it.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/sheet.dat" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false)
                .replace(r#"Target="page1.xml""#, r#"Target="sheet.dat""#)
                .into_bytes(),
        ),
        ("visio/pages/sheet.dat".into(), "<PageContents".into()),
    ]);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the truncated page is diagnosed by its declared type"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied.iter().any(|r| r.part == "visio/pages/sheet.dat"),
        "the salvage drops it: {applied:?}"
    );
    let remaining = validate_bytes(&fixed);
    assert!(
        remaining.iter().all(|d| d.severity != Severity::Error),
        "got: {remaining:?}"
    );
}

#[test]
fn rels_extension_markup_blocks_the_prune_rebuild() {
    // OPC lets a relationships part carry extension markup (round
    // 5): a comment inside, or an extra attribute on an entry, means
    // the canonical rebuild would silently discard it — the part is
    // left byte-identical and the dangling diagnostic stands.
    let with_comment = format!(
        "{pre}<!-- extension note -->\n{post}",
        pre = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        post = r#"<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="missing.xml"/>
</Relationships>"#
    );
    let with_attr = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="missing.xml" ext:mode="keep" xmlns:ext="http://example.com"/>
</Relationships>"#;
    for rels in [with_comment, with_attr.to_string()] {
        let bytes = build_pkg(vec![
            (
                "[Content_Types].xml".into(),
                content_types(false).into_bytes(),
            ),
            ("_rels/.rels".into(), ROOT_RELS.into()),
            ("visio/document.xml".into(), DOCUMENT.into()),
            ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                rels.clone().into_bytes(),
            ),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
        ]);
        assert!(
            rules(&validate_bytes(&bytes)).contains(&"opc-dangling-rel"),
            "the dangling entry still reports"
        );
        let (fixed, applied) = repair_package(&bytes);
        assert!(
            !applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
            "extension markup blocks the rebuild: {applied:?}"
        );
        assert_eq!(
            extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
            rels
        );
    }
}

#[test]
fn a_missing_content_types_part_still_reports_dangling_rels() {
    // The manifest failure skips only COVERAGE (round 5): an
    // independent dangling relationship still reports beside it.
    let mut parts: Vec<(String, Vec<u8>)> = vec![
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(true).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ];
    // No [Content_Types].xml at all.
    let bytes = build_pkg(parts.clone());
    let found = rules(&validate_bytes(&bytes));
    assert!(
        found.contains(&"opc-content-types-missing") && found.contains(&"opc-dangling-rel"),
        "both independent defects report: {found:?}"
    );
    // A malformed manifest behaves the same way.
    parts.insert(0, ("[Content_Types].xml".into(), b"<Types".to_vec()));
    let bytes = build_pkg(parts);
    let found = rules(&validate_bytes(&bytes));
    assert!(
        found.contains(&"opc-content-types-malformed") && found.contains(&"opc-dangling-rel"),
        "both independent defects report: {found:?}"
    );
}

#[test]
fn the_core_properties_part_keeps_its_media_type() {
    // When the core-properties relationship names the part (round
    // 5), its coverage repair carries the core-properties media
    // type — generic application/xml is the wrong type even though
    // it covers.
    let root_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"#;
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), root_rels.into()),
        ("docProps/core.xml".into(), b"<cp:coreProperties/>".to_vec()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    let core = applied
        .iter()
        .find(|r| r.part == "docProps/core.xml")
        .expect("the core part is uncovered");
    assert!(
        core.message.contains("core-properties+xml"),
        "typed from the package relationship: {core:?}"
    );
    let remaining = validate_bytes(&fixed);
    assert!(
        remaining.iter().all(|d| d.severity != Severity::Error),
        "got: {remaining:?}"
    );
}

// -- CodeRabbit round 6 ----------------------------------------------------

#[test]
fn zip_entries_folding_to_one_opc_part_name_are_rejected() {
    // `PAGE1.xml` beside `page1.xml` are ONE OPC part name (round 6):
    // the inventory would fold them while the opener could still
    // select either through its exact-first lookup.
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in [
        ("[Content_Types].xml", content_types(false)),
        ("_rels/.rels", ROOT_RELS.to_string()),
        ("visio/document.xml", DOCUMENT.to_string()),
        ("visio/_rels/document.xml.rels", DOC_RELS.to_string()),
        ("visio/pages/pages.xml", PAGES.to_string()),
        ("visio/pages/_rels/pages.xml.rels", pages_rels(false)),
        ("visio/pages/page1.xml", PAGE1.to_string()),
        ("visio/pages/PAGE1.xml", "<dup/>".to_string()),
    ] {
        w.start_file(name, opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    assert_eq!(rules(&validate_bytes(&bytes)), ["zip-open"]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty());
    assert_eq!(fixed, bytes);
}

#[test]
fn a_rels_entry_with_duplicate_attributes_is_never_rebuilt() {
    // XML forbids duplicate attributes (round 6): a retained entry
    // carrying `Target` twice would rebuild with ONE value — the
    // part is rejected (the well-formedness attribute check, or the
    // rebuild gate's duplicate-key set) and stays byte-identical.
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="missing.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            rels.as_bytes().to_vec(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
        "the duplicate-attribute part is not rebuilt: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
        rels
    );
}

#[test]
fn an_uppercase_rels_sidecar_is_protected_and_pruned() {
    // `pages.xml.RELS` is a rels part (round 6): malformed, it is
    // never DROPPED like a page would be; well-formed with a
    // dangling entry, it IS pruned — both by the case-insensitive
    // sidecar check.
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.RELS".into(),
            "<Relationships xmlns=\"#".into(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the truncated sidecar is a defect"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "xml-malformed"),
        "a rels part is never dropped, whatever case: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/_rels/pages.xml.RELS"),
        "<Relationships xmlns=\"#",
        "byte-identical"
    );
}

#[test]
fn a_binary_typed_part_with_an_xml_name_is_never_judged_malformed() {
    // The DECLARED type wins over the name (round 6): `payload.xml`
    // typed octet-stream is binary — no XML scan, no salvage drop on
    // bytes that are not markup.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="/visio/payload.xml" ContentType="application/octet-stream"/>
</Types>"#;
    let payload: Vec<u8> = b"\x00\x01payload\xFF\xFE".to_vec();
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/payload.xml".into(), payload.clone()),
    ]);
    assert!(
        !rules(&validate_bytes(&bytes))
            .iter()
            .any(|r| starts_with_xml(r)),
        "binary stays out of the XML scan: {:?}",
        rules(&validate_bytes(&bytes))
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "never touched: {applied:?}");
    assert_eq!(extract_part_bytes(&fixed, "visio/payload.xml"), payload);
}

#[test]
fn a_sidecar_and_the_manifest_are_xml_whatever_they_are_declared() {
    // XML membership follows the effective content type for ordinary
    // parts, but a relationship sidecar and `[Content_Types].xml` are
    // XML by ROLE: the opener parses both whatever the manifest
    // declares them. Typed octet-stream through a Default, a malformed
    // one used to leave the XML scan and go undiagnosed — nothing else
    // reports an ill-formed sidecar — while the opener still read it.
    let rels = format!("{}garbage", pages_rels(false));
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false)
                .replace(
                    r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
                    r#"<Default Extension="rels" ContentType="application/octet-stream"/>"#,
                )
                .into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        (
            "visio/_rels/document.xml.rels".into(),
            DOC_RELS.into(),
        ),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            rels.as_bytes().to_vec(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        diags
            .iter()
            .any(|d| d.rule_id == "xml-malformed" && d.part == "visio/pages/_rels/pages.xml.rels"),
        "the binary-typed sidecar is scanned: {diags:?}"
    );
    // Neither is ever rebuilt or dropped: the bytes stand.
    let (fixed, applied) = repair_package(&bytes);
    assert_eq!(
        extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
        rels
    );
    assert!(applied.is_empty(), "nothing to repair: {applied:?}");

    // The manifest under a binary `xml` Default, with a garbage tail:
    // the manifest read takes the declarations on a prefix, so only
    // the scan can report the tail.
    let ct = format!(
        "{}garbage",
        content_types(false).replace(
            "</Types>",
            r#"<Default Extension="xml" ContentType="application/octet-stream"/></Types>"#
        )
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.as_bytes().to_vec()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        diags
            .iter()
            .any(|d| d.rule_id == "xml-malformed" && d.part == "[Content_Types].xml"),
        "the binary-typed manifest is scanned: {diags:?}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert_eq!(extract_part(&fixed, "[Content_Types].xml"), ct);
    assert!(applied.is_empty(), "nothing to repair: {applied:?}");
}

/// Whether a rule id is one of the XML-layer rules.
fn starts_with_xml(rule: &str) -> bool {
    rule.starts_with("xml-")
}

#[test]
fn a_default_typed_page_at_an_odd_name_is_scanned() {
    // Default coverage counts too (round 6): `sheet.dat` under a
    // `Default Extension="dat"` of the page type is scanned by its
    // effective type, not just an Override.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="dat" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false)
                .replace(r#"Target="page1.xml""#, r#"Target="sheet.dat""#)
                .into_bytes(),
        ),
        ("visio/pages/sheet.dat".into(), "<PageContents".into()),
    ]);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the truncated page is diagnosed by its Default type"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied.iter().any(|r| r.part == "visio/pages/sheet.dat"),
        "the salvage drops it: {applied:?}"
    );
    let remaining = validate_bytes(&fixed);
    assert!(
        remaining.iter().all(|d| d.severity != Severity::Error),
        "got: {remaining:?}"
    );
}

#[test]
fn two_pages_relationships_protect_the_opener_choice() {
    // The opener's rel_target takes the FIRST typed relationship
    // (round 6): when the document carries two /pages rels, the
    // FIRST existing index is the one protection must cover —
    // last-wins protection used to leave the opener's own index
    // droppable, rerouting the drawing to the second.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/a.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/b.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        // The opener reads THIS one (first) — malformed.
        ("visio/pages/a.xml".into(), "<Pages".into()),
        ("visio/pages/b.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/a.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        (
            "visio/pages/_rels/b.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    // The fixture leaves a.xml/b.xml uncovered (unrelated coverage
    // repairs fire); the protection claim is narrower — NO DROP of
    // the opener's first index.
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/a.xml"),
        "the opener's own index is protected: {applied:?}"
    );
    assert_eq!(extract_part(&fixed, "visio/pages/a.xml"), "<Pages");
}

// -- CodeRabbit round 7 ----------------------------------------------------

#[test]
fn an_uppercase_rels_directory_keeps_its_base() {
    // `_RELS` in the sidecar path is the same segment (round 7): its
    // targets resolve from the OWNING part's directory — the base-dir
    // walk used to treat them as package-root-relative and prune the
    // healthy page link.
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_RELS/pages.xml.rels".into(),
            pages_rels(true).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let diags = validate_bytes(&bytes);
    let dangling: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "opc-dangling-rel")
        .collect();
    // Only rId2 (page9.xml) dangles; rId1 resolves from visio/pages/.
    assert_eq!(dangling.len(), 1, "got: {diags:?}");
    assert!(dangling[0].message.contains("rId2"), "{:?}", dangling[0]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "opc-dangling-rel" && r.message.contains("rId2")),
        "only the truly dangling entry goes: {applied:?}"
    );
    let doc = vsdx::parse::parse_bytes(&fixed)
        .unwrap_or_else(|e| panic!("the repaired package opens: {e:#}"));
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].shapes.len(), 1);
}

#[test]
fn a_second_xml_declaration_after_the_root_is_malformed() {
    // `</Relationships><?xml …?>` is a tail the grammar forbids
    // (round 7): the Decl event used to fall through unjudged, so a
    // prune could rebuild the part and discard it.
    let rels = format!("{rels}<?xml version=\"1.0\"?>", rels = pages_rels(true));
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            rels.clone().into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the trailing declaration is a defect"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
        "the malformed part is not rebuilt: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
        rels
    );
}

#[test]
fn a_case_variant_page_saves_under_its_stored_name() {
    // Opener/writer parity (round 7): a rel targeting PAGE1.xml
    // opens the stored page1.xml, and a SAVE replaces that entry —
    // the model records the STORED spelling, so the written package
    // carries no case-variant twin (which its own validator would
    // flag as a fold collision).
    let pkg = Pkg {
        pages_rels: pages_rels(false).replace(r#"Target="page1.xml""#, r#"Target="PAGE1.xml""#),
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(
        doc.pages[0].part, "visio/pages/page1.xml",
        "stored spelling"
    );
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    assert!(
        validate_bytes(&saved).is_empty(),
        "the saved package is clean (no case-variant twin): {:?}",
        validate_bytes(&saved)
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 1);
    assert_eq!(reopened.pages[0].shapes.len(), 1);
}

#[test]
fn the_opener_ignores_foreign_namespace_relationship_elements() {
    // Reader alignment (round 7): the opener's rels parser is
    // namespace-gated like the validator's. A part whose ROOT is
    // foreign is no relationships part at all — both readers refuse
    // it (the namespace-blind exact-name check used to promote its
    // entries) — and a foreign-namespace CHILD under an OPC root is
    // extension markup on both sides.
    let foreign_root = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://example.com/foreign">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="visio/pages/pages.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), foreign_root.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    // Neither reader promotes anything from it: the opener falls
    // back to the conventional visio/document.xml path and opens.
    let doc = vsdx::parse::parse_bytes(&bytes)
        .unwrap_or_else(|e| panic!("the conventional path opens: {e:#}"));
    assert_eq!(doc.doc_part, "visio/document.xml");
    assert!(
        !rules(&validate_bytes(&bytes)).contains(&"opc-dangling-rel"),
        "the validator promotes nothing from it either"
    );

    // An OPC root with one FOREIGN-namespace child: the child is
    // extension markup on both sides — it never dangles, and the
    // opener's /pages choice is the OPC entry.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships" xmlns:ext="http://example.com/foreign">
<ext:Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/missing.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/b.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/b.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/b.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes)
        .unwrap_or_else(|e| panic!("the opener reads the OPC entry: {e:#}"));
    assert_eq!(doc.pages_part, "visio/pages/b.xml", "the OPC entry wins");
    let diags = validate_bytes(&bytes);
    assert!(
        !diags.iter().any(|d| d.rule_id == "opc-dangling-rel"),
        "the foreign child is not a relationship: {diags:?}"
    );
}

#[test]
fn a_doctype_after_the_root_is_malformed() {
    // The Decl tail got its own rejection (round 7); round 8 closes
    // the sibling: a DOCTYPE after the root element is the same
    // grammar violation, and a prune rebuild must not discard it.
    let rels = format!("{rels}<!DOCTYPE Relationships>", rels = pages_rels(true));
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            rels.clone().into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the trailing DOCTYPE is a defect"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
        "the malformed part is not rebuilt: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
        rels
    );
}

#[test]
fn an_office_document_relationship_protects_its_target() {
    // The opener's find_main_part accepts BOTH spellings of the
    // package-to-document relationship; round 8 taught the
    // validator's structural discovery the `/officeDocument` one —
    // its target used to sit OUTSIDE the protected set, and a
    // malformed main part under that spelling was droppable.
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/officeDocument" Target="visio/document.xml"/>
</Relationships>"#;
    let malformed_doc = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets></VisioDocument>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), root_rels.into()),
        ("visio/document.xml".into(), malformed_doc.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the malformed main part is reported"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "xml-malformed"),
        "the main part is protected under the /officeDocument spelling: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/document.xml"),
        malformed_doc,
        "the protected part keeps its bytes"
    );
}

#[test]
fn a_default_typed_main_part_is_still_protected() {
    // Round 8: the opener's LAST main-part fallback reads the
    // EFFECTIVE content type (Override first, extension Default
    // second) — the validator's mirror only looked at overrides, so
    // a main part typed by a Default alone was droppable while the
    // opener kept opening it. Here the main part is `document.vdoc`
    // with `<Default Extension="vdoc" …main+xml>` and no Override.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="vdoc" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    // No document relationship at all: the root rels carries only an
    // external link, so BOTH readers reach the content-type fallback.
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/package/2006/relationships/externalLink" Target="https://example.com/none" TargetMode="External"/>
</Relationships>"#;
    let malformed_doc = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets></VisioDocument>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</Relationships>"#;
    let parts = |doc: &str| {
        build_pkg(vec![
            ("[Content_Types].xml".into(), ct.into()),
            ("_rels/.rels".into(), root_rels.into()),
            ("visio/document.vdoc".into(), doc.into()),
            ("visio/_rels/document.vdoc.rels".into(), doc_rels.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                pages_rels(false).into_bytes(),
            ),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
        ])
    };
    // Opener parity: the same fallback opens the Default-typed part.
    let doc = vsdx::parse::parse_bytes(&parts(DOCUMENT))
        .unwrap_or_else(|e| panic!("the opener resolves the Default-typed main part: {e:#}"));
    assert_eq!(doc.doc_part, "visio/document.vdoc");
    assert_eq!(doc.pages.len(), 1);
    // Protection: the malformed variant is reported but NEVER dropped.
    let bytes = parts(malformed_doc);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the malformed main part is reported"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "xml-malformed"),
        "the Default-typed main part is protected: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/document.vdoc"),
        malformed_doc,
        "the protected part keeps its bytes"
    );
}

// -- the main-part mirror reads the manifest the way the OPENER does -------
// The opener's last resort for the main document part is a
// content-type walk over a manifest read by its OWN reader: any root,
// a `Default`/`Override` known by its bare name in any namespace and
// at any depth, and — when case-variant Overrides fold to one part —
// whichever its map visits first. The validator's mirror ran its
// STRICT parse, and only on a manifest that parse called ready, and
// settled a fold by sort order. So a manifest the opener read fine
// could leave the part it opens as the main document, or the index
// behind it, outside the protected set.

/// A root rels that names no document: both readers reach the
/// content-type walk.
const LINK_ONLY_ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/externalLink" Target="https://example.com/none" TargetMode="External"/>
</Relationships>"#;

#[test]
fn a_manifest_without_its_namespace_still_protects_the_openers_main_part() {
    // The opener's reader asks no namespace: a `<Types>` root that
    // lost its declaration still types its parts there. The
    // validator's own reader calls the manifest malformed, and its
    // mirror ran only on a READY one — nothing was protected, and the
    // drop scan, on name-based membership, saw the main part itself
    // as droppable.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types>
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/drawing.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let malformed_doc = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<DecoyMarker></VisioDocument>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
        ("visio/drawing.xml".into(), malformed_doc.into()),
        ("visio/_rels/drawing.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    // Still reported: the mirror borrows the opener's reading to
    // protect, and does not make the manifest well-formed.
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"opc-content-types-malformed"),
        "the manifest is the validator's own diagnosis"
    );
    let err = vsdx::parse::parse_bytes(&bytes).unwrap_err().to_string();
    assert!(
        err.contains("DecoyMarker"),
        "the opener reads the manifest and selects this part: {err}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied.is_empty(),
        "the opener's main part is protected: {applied:?}"
    );
    assert_eq!(fixed, bytes, "nothing applied, nothing rewritten");
}

#[test]
fn an_override_in_another_namespace_still_types_the_openers_main_part() {
    // The opener knows a declaration by its bare name: this Override
    // sits in a foreign default namespace, and the opener types
    // `drawing.vdoc` as the main document from it all the same — the
    // malformed pages index behind that part was droppable while the
    // validator's own reader refused the declaration. #490 step 3
    // retired that reader onto the opener's scan, so all three
    // readers bind it now (the last reading divergence the issue
    // closes); protection was already the opener's, and the coverage
    // gap the strict reader used to report is gone with the reader.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/drawing.vdoc" ContentType="application/vnd.ms-visio.drawing.main+xml" xmlns="http://example.com/other"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let malformed_pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<Page ID='0'></Pages>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
        ("visio/drawing.vdoc".into(), DOCUMENT.into()),
        ("visio/_rels/drawing.vdoc.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), malformed_pages.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    assert!(
        !rules(&validate_bytes(&bytes)).contains(&"opc-content-type-missing"),
        "the one shared reading covers the part the opener opens"
    );
    let err = vsdx::parse::parse_bytes(&bytes).unwrap_err().to_string();
    assert!(
        err.contains("</Page>"),
        "the opener opens this main part and reads its index: {err}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "xml-malformed"),
        "the index behind the opener's main part is protected: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/pages.xml"),
        malformed_pages,
        "the protected index keeps its bytes"
    );
}

/// #490's step-1 harness: a part typed as the main document ONLY by a
/// PREFIXED Override — the spelling the validator's and the writer's
/// namespace-aware readers always honoured — is the opener's
/// content-type WALK candidate. Before the opener's reader learned
/// the prefix (#490 step 1, landed with PR #531), the declaration was
/// invisible to the one reader that opens the file: a package with no
/// document relationship and no conventional main path had NO main
/// part at all, and a rebuild that normalized the prefix away could
/// change which drawing opens.
#[test]
fn a_prefixed_main_override_makes_its_part_the_openers_walk_candidate() {
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types">
<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<ct:Override PartName="/visio/drawing.vdoc" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<ct:Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<ct:Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</ct:Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
        ("visio/drawing.vdoc".into(), DOCUMENT.into()),
        ("visio/_rels/drawing.vdoc.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes)
        .unwrap_or_else(|e| panic!("the walk stops at the prefixed Override's part: {e:#}"));
    assert_eq!(doc.doc_part, "visio/drawing.vdoc");
    assert_eq!(doc.pages.len(), 1);
    // All three readers bind the declaration (#490 steps 2–3 made
    // even the writer's and the validator's reads the same scan), so
    // the package is clean — nothing reports the part uncovered.
    let diags = validate_bytes(&bytes);
    assert!(diags.is_empty(), "the fixture is clean: {diags:?}");
}

/// #490's step-1 repair fixture: the malformed pages index behind a
/// part typed main only by a PREFIXED Override stays protected — the
/// opener's protection list reads the prefixed declaration, so repair
/// reports the malformed index and never drops it.
#[test]
fn repair_keeps_the_malformed_pages_index_behind_a_prefixed_main_override() {
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types">
<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<ct:Override PartName="/visio/drawing.vdoc" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<ct:Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<ct:Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</ct:Types>"#;
    let malformed_pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<Page ID='0'></Pages>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
        ("visio/drawing.vdoc".into(), DOCUMENT.into()),
        ("visio/_rels/drawing.vdoc.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), malformed_pages.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the malformed index is reported"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "xml-malformed"),
        "the index behind the prefixed Override's main part is protected: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/pages.xml"),
        malformed_pages,
        "the protected index keeps its bytes"
    );
}

/// CodeRabbit on #490's convergence: a part typed XML only by a
/// declaration the opener's LENIENCE reads — bare-named in a foreign
/// namespace, or nested — is REPORTED (the one shared reading scans
/// it) but never DROPPED on the manifest's word. Deletion follows the
/// strictest reading, protection the widest: a canonical Default
/// typing the very same part binary stands against the drop, and a
/// strict reader — Visio's own included — never saw the lenient
/// declaration at all. The control case proves the drop itself still
/// works on evidence every reader agrees on.
#[test]
fn a_lenient_declaration_does_not_authorize_a_drop() {
    let payload = "not xml at all";
    // Two lenient spellings: an unprefixed Override in a foreign
    // default namespace, and a canonical-namespace Override nested at
    // depth 3.
    for lenient in [
        r#"<Override xmlns="urn:example:other" PartName="/payload.dat" ContentType="application/xml"/>"#.to_string(),
        r#"<Wrap><Inner><Override PartName="/payload.dat" ContentType="application/xml"/></Inner></Wrap>"#.to_string(),
    ] {
        let ct = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="dat" ContentType="application/octet-stream"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
{lenient}
</Types>"#
        );
        let bytes = build_pkg(vec![
            ("[Content_Types].xml".into(), ct.into_bytes()),
            ("_rels/.rels".into(), ROOT_RELS.into()),
            ("visio/document.xml".into(), DOCUMENT.into()),
            ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                pages_rels(false).into_bytes(),
            ),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
            ("payload.dat".into(), payload.as_bytes().to_vec()),
        ]);
        assert!(
            validate_bytes(&bytes)
                .iter()
                .any(|d| d.rule_id == "xml-malformed" && d.part == "payload.dat"),
            "{lenient}: the shared reading scans the part it types XML"
        );
        let (fixed, applied) = repair_package(&bytes);
        assert!(
            !applied
                .iter()
                .any(|r| r.rule_id == "xml-malformed" && r.part == "payload.dat"),
            "{lenient}: the lenient declaration is not drop evidence: {applied:?}"
        );
        assert_eq!(
            extract_part(&fixed, "payload.dat"),
            payload,
            "{lenient}: the part keeps its bytes"
        );
    }
    // The control: the SAME Override, direct and resolved — evidence
    // every reader agrees on — and the drop works as it always has.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="dat" ContentType="application/octet-stream"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="/payload.dat" ContentType="application/xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("payload.dat".into(), payload.as_bytes().to_vec()),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "payload.dat"),
        "the control drops on evidence every reader agrees on: {applied:?}"
    );
    assert!(
        !zip_names(&fixed)
            .iter()
            .any(|n| n.eq_ignore_ascii_case("payload.dat")),
        "the dropped part is gone"
    );
}

/// CodeRabbit round 2 on #490, the strict view's own gate: a
/// MIS-KINDED direct declaration — `<Override Extension="dat"
/// ContentType="application/xml"/>`, an Override with no PartName —
/// kinds as the extension's Default in the shared lenient reading
/// (#484), but OPC never accepted the spelling and neither may the
/// strict view: it is not drop evidence for the extension. The part
/// is reported (the shared reading scans it); it is not deleted.
#[test]
fn a_miskinded_direct_declaration_is_not_strict_drop_evidence() {
    let payload = "not xml at all";
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override Extension="dat" ContentType="application/xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("payload.dat".into(), payload.as_bytes().to_vec()),
    ]);
    assert!(
        validate_bytes(&bytes)
            .iter()
            .any(|d| d.rule_id == "xml-malformed" && d.part == "payload.dat"),
        "the shared reading scans the part the lenient kinding types XML"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "payload.dat"),
        "the mis-kinded spelling is not drop evidence: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "payload.dat"),
        payload,
        "the part keeps its bytes"
    );
}

/// CodeRabbit round 2 on #490, the veto's other half: a part the
/// OPENER reads as BINARY — a lenient Override the strict view never
/// saw, winning OPC's precedence over the direct XML Default beside
/// it — is not deletable on the strict Default's word. Deletion needs
/// both readings' agreement.
#[test]
fn the_openers_binary_reading_vetoes_a_strict_xml_default_drop() {
    let payload = "not xml at all";
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="dat" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override xmlns="urn:example:other" PartName="/payload.dat" ContentType="application/octet-stream"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("payload.dat".into(), payload.as_bytes().to_vec()),
    ]);
    // The opener's reading: the Override wins over the Default.
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(
        pkg.content_type_of("payload.dat").as_deref(),
        Some("application/octet-stream"),
        "the opener reads the part binary"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "payload.dat"),
        "the strict Default's XML word does not delete what the opener reads binary: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "payload.dat"),
        payload,
        "the part keeps its bytes"
    );
}

/// CodeRabbit round 3 on #490: a Default group that DISAGREES — a
/// canonical `DAT` XML beside a lenient foreign-namespace `dat`
/// binary, folded to one key — settles for the opener by its
/// deterministic pick, and that pick is a way through a package that
/// must open, not agreement. The pick never authorizes a deletion:
/// strict membership sees only the canonical XML Default, and the
/// veto holds the part.
#[test]
fn disputing_default_declarations_do_not_authorize_a_drop() {
    let payload = "not xml at all";
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="DAT" ContentType="application/xml"/>
<Default xmlns="urn:example:other" Extension="dat" ContentType="application/octet-stream"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("payload.dat".into(), payload.as_bytes().to_vec()),
    ]);
    // Strict membership reads the canonical DAT Default — XML — so
    // only the veto can hold the part.
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "payload.dat"),
        "the opener's pick over a disputing Default group is not agreement: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "payload.dat"),
        payload,
        "the part keeps its bytes"
    );
}

/// CodeRabbit on PR #602: a SETTLED Override is the part's whole word
/// — it shadows the extension Default in the opener's own precedence,
/// so disagreeing dat Defaults must not veto the drop it authorizes.
/// Both readings agree on the Override; the malformed page-typed part
/// drops, as the pre-#490 repair path dropped it.
#[test]
fn a_settled_xml_override_is_not_vetoed_by_shadowed_default_disputes() {
    let payload = "not xml at all";
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="DAT" ContentType="text/plain"/>
<Default xmlns="urn:example:other" Extension="dat" ContentType="application/octet-stream"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="/payload.dat" ContentType="application/xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("payload.dat".into(), payload.as_bytes().to_vec()),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "payload.dat"),
        "the settled Override alone is the part's word: {applied:?}"
    );
    assert!(
        !zip_names(&fixed)
            .iter()
            .any(|n| n.eq_ignore_ascii_case("payload.dat")),
        "the dropped part is gone"
    );
}

/// CodeRabbit on PR #602: a declaration attribute value that does not
/// decode (`ContentType="&unknown;"`) is the validator's
/// malformed-manifest report again — its strict reader always refused
/// there, and the converged read must not accept the empty-string
/// binding as a word (a coverage rebuild replacing the defective
/// value with `ContentType=""` would launder the defect).
#[test]
fn an_undecodable_declaration_value_reports_the_manifest_malformed() {
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="dat" ContentType="&unknown;"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        diags
            .iter()
            .any(|d| d.rule_id == "opc-content-types-malformed"
                && d.message.contains("does not decode")),
        "the undecodable value is the malformed report it always was: {diags:?}"
    );
    // And the repair leaves such a manifest strictly alone — nothing
    // rebuilds over a word it could only read as empty.
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id.starts_with("opc-content-type")),
        "no manifest repair fires: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "[Content_Types].xml"),
        ct,
        "the manifest keeps its bytes"
    );
}

/// CodeRabbit round 3 on #490: a Default carrying a stray `PartName`
/// kinds as the extension's Default in the shared reading but is not
/// strict drop evidence — and the coverage rebuild used to re-emit it
/// WITHOUT the PartName, laundering it into evidence it never was (a
/// second repair then deleted the part). `ct_rebuildable` refuses the
/// spelling now: the manifest keeps its bytes, the uncovered part
/// stays an honest report, and no repair changes what is deletable.
#[test]
fn a_default_with_a_stray_partname_is_not_laundered_by_the_rebuild() {
    let payload = "not xml at all";
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="dat" PartName="/other.dat" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("payload.dat".into(), payload.as_bytes().to_vec()),
        (
            "extra.bin".into(),
            b"an uncovered part the repair would want to cover".to_vec(),
        ),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "payload.dat"),
        "the stray-PartName Default is not drop evidence: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "[Content_Types].xml"),
        ct,
        "the manifest keeps its bytes — the rebuild cannot re-emit the spelling"
    );
    assert!(
        report_has_part(&fixed, "extra.bin"),
        "the coverage gap stays the honest report: {:?}",
        validate_bytes(&fixed)
    );
    // And a SECOND repair over the first's output changes nothing —
    // no laundering in any number of passes.
    let (again, applied_again) = repair_package(&fixed);
    assert_eq!(applied_again, applied);
    assert_eq!(again, fixed);
}

/// CodeRabbit on PR #602: a RELATIVE `PartName="payload.dat"` — invalid
/// as an OPC part name, a lenience of the opener's trim — is not strict
/// drop evidence, and the coverage rebuild must not re-emit it with a
/// synthesized `/` and launder it into evidence it never was (the same
/// laundering the stray-`PartName` Default did above). The rebuild gate
/// refuses the spelling; no repair pass changes what is deletable.
#[test]
fn a_relative_partname_override_is_not_laundered_by_the_rebuild() {
    let payload = "not xml at all";
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="dat" ContentType="application/octet-stream"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="payload.dat" ContentType="application/xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("payload.dat".into(), payload.as_bytes().to_vec()),
        (
            "extra.bin".into(),
            b"an uncovered part the repair would want to cover".to_vec(),
        ),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "payload.dat"),
        "the relative spelling is not drop evidence: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "[Content_Types].xml"),
        ct,
        "the manifest keeps its bytes — the rebuild cannot re-emit the spelling"
    );
    assert!(
        report_has_part(&fixed, "extra.bin"),
        "the coverage gap stays the honest report: {:?}",
        validate_bytes(&fixed)
    );
    let (again, applied_again) = repair_package(&fixed);
    assert_eq!(applied_again, applied);
    assert_eq!(again, fixed);
}

/// CodeRabbit on #490: a DUPLICATED attribute — quick-xml errors on
/// the second spelling — is not a declaration a save may rebuild from:
/// the rebuild would re-emit one spelling of what the bytes spell
/// twice. The manifest keeps its bytes through a save that wants to
/// rebuild it, as for the #532 incomplete-declaration refusals.
#[test]
fn a_duplicated_attribute_leaves_the_manifest_as_stored_through_a_save() {
    let declaration =
        r#"<Default Extension="png" ContentType="image/png" ContentType="application/xml"/>"#;
    let ct = content_types(false).replace("</Types>", &format!("{declaration}</Types>"));
    let bytes = package_under(&ct);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct,
        "the manifest keeps its bytes"
    );
    assert!(
        !zip_names(&saved)
            .iter()
            .any(|n| n.eq_ignore_ascii_case("visio/windows.xml")),
        "no windows part without a manifest the pass may rebuild"
    );
}

/// CodeRabbit on #490: the DOCUMENT element is the FIRST element — a
/// stray element ahead of the root, or one trailing after it, never
/// lends the stream a root: the leading stray is the validator's
/// malformed report (the first element speaks for the document, and
/// it is not a `Types`), and both are streams a save leaves as stored
/// rather than rebuild under.
#[test]
fn a_stray_element_beside_the_root_is_not_a_root_to_rebuild_under() {
    let base = content_types(false);
    for (label, ct) in [
        ("ahead of the root", format!("<Other/>{base}")),
        ("after the root", format!("{base}\n<Other/>")),
        // Character data outside the root (CodeRabbit round 2 on
        // #490): junk text after the root is bytes a canonical
        // rebuild would drop without a trace — only whitespace-only
        // tails stay rebuildable.
        (
            "junk text after the root",
            format!("{base}\njunk after the root"),
        ),
        ("a whitespace tail", format!("{base}\n  ")),
    ] {
        let bytes = package_under(&ct);
        if label == "ahead of the root" {
            assert!(
                rules(&validate_bytes(&bytes)).contains(&"opc-content-types-malformed"),
                "{label}: the first element speaks for the document"
            );
        }
        let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
        let saved = save_doc(&doc);
        if label == "a whitespace tail" {
            // The legal tail stays rebuildable — the save adds the
            // windows part it came for, on a canonically rebuilt
            // manifest.
            assert!(
                zip_names(&saved)
                    .iter()
                    .any(|n| n.eq_ignore_ascii_case("visio/windows.xml")),
                "{label}: the whitespace tail does not block the rebuild"
            );
            continue;
        }
        assert_eq!(
            extract_part(&saved, "[Content_Types].xml"),
            ct,
            "{label}: the manifest keeps its bytes"
        );
        assert!(
            !zip_names(&saved)
                .iter()
                .any(|n| n.eq_ignore_ascii_case("visio/windows.xml")),
            "{label}: no windows part without a manifest the pass may rebuild"
        );
    }
}

/// #490's step-1 save fixture, the issue's filed symptom: a manifest
/// spelling one main Override with a PREFIX and one without. The save
/// that touches the manifest (the windows rebuild here — the fixture
/// carries no windows part) re-emits both declarations unprefixed, so
/// the opener's walk must take the SAME part before and after the
/// save — before the opener read the prefix, the pre-save walk
/// stopped at `z.vdoc` and the post-save walk at `a.vdoc`, a silent
/// change of which drawing opens. All three readers bind both
/// declarations throughout (#490 steps 1–3), and the rebuilt
/// manifest carries exactly the declarations every reader bound —
/// the step-2 round-trip harness.
#[test]
fn a_manifest_touching_save_keeps_the_openers_main_part_choice() {
    // The root binds the namespace BOTH ways — default and `ct:`
    // prefix — so the prefixed and unprefixed spellings sit in ONE
    // namespace and a canonical rebuild of either is safe.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types" xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<ct:Override PartName="/visio/a.vdoc" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/z.vdoc" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<ct:Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<ct:Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</ct:Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
        ("visio/a.vdoc".into(), DOCUMENT.into()),
        ("visio/_rels/a.vdoc.rels".into(), DOC_RELS.into()),
        ("visio/z.vdoc".into(), DOCUMENT.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let before = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(
        before.doc_part, "visio/a.vdoc",
        "the walk stops at the first main-typed part in sorted order"
    );
    let saved = save_doc(&before);
    let after = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(
        after.doc_part, "visio/a.vdoc",
        "the save that rebuilt the manifest did not change which drawing opens"
    );
    // The rebuild is canonical: every declaration the readers bound
    // re-emitted unprefixed — both mains, the rels Default — and the
    // windows addition the save came for.
    let rebuilt = extract_part(&saved, "[Content_Types].xml");
    assert!(
        rebuilt.contains(r#"<Override PartName="/visio/a.vdoc" ContentType="application/vnd.ms-visio.drawing.main+xml"/>"#)
            && rebuilt.contains(r#"<Override PartName="/visio/z.vdoc" ContentType="application/vnd.ms-visio.drawing.main+xml"/>"#),
        "both main Overrides survive the rebuild, unprefixed: {rebuilt}"
    );
    assert!(
        !rebuilt.contains("ct:"),
        "the canonical rebuild leaves no prefixed spelling: {rebuilt}"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

#[test]
fn contested_case_variant_overrides_protect_every_main_part_the_opener_could_take() {
    // Two Overrides fold to the stored `visio/A.xml` and disagree.
    // With no exact declaration the opener returns whichever its map
    // visits first — `A.xml` is its main document part on one read
    // and `b.xml` on the next. Both are protected, and so is the
    // pages index `b.xml` resolves. The mirror's folded map kept one
    // declaration, whichever spelling sorted last, and so protected
    // just that reading.
    let malformed_a = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<DecoyMarker></VisioDocument>"#;
    let malformed_pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<Page ID='0'></Pages>"#;
    for (upper, lower) in [
        (
            "application/vnd.ms-visio.drawing.main+xml",
            "application/xml",
        ),
        (
            "application/xml",
            "application/vnd.ms-visio.drawing.main+xml",
        ),
    ] {
        let ct = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/A.XML" ContentType="{upper}"/>
<Override PartName="/visio/a.xml" ContentType="{lower}"/>
<Override PartName="/visio/b.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#
        );
        let bytes = build_pkg(vec![
            ("[Content_Types].xml".into(), ct.into_bytes()),
            ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
            ("visio/A.xml".into(), malformed_a.into()),
            ("visio/b.xml".into(), DOCUMENT.into()),
            ("visio/_rels/b.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), malformed_pages.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                pages_rels(false).into_bytes(),
            ),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
        ]);
        // Which reading the opener takes is not ours to choose; each
        // fails on its own part.
        let err = vsdx::parse::parse_bytes(&bytes).unwrap_err().to_string();
        assert!(
            err.contains("DecoyMarker") || err.contains("</Page>"),
            "one of the two readings: {err}"
        );
        let (fixed, applied) = repair_package(&bytes);
        assert!(
            !applied.iter().any(|r| r.rule_id == "xml-malformed"),
            "both readings are protected ({upper}): {applied:?}"
        );
        for (part, original) in [
            ("visio/A.xml", malformed_a),
            ("visio/b.xml", DOCUMENT),
            ("visio/pages/pages.xml", malformed_pages),
        ] {
            assert_eq!(
                extract_part(&fixed, part),
                original,
                "{part} keeps its bytes"
            );
        }
    }
}

#[test]
fn an_unreadable_sidecar_on_an_alternate_main_leaves_discovery_unclean() {
    // #491: the primary candidate's sidecar gate, applied to every
    // candidate the walk protects. A sidecar the discovery cannot
    // read cannot be trusted to name its candidate's pages index —
    // the malformed index behind it would stay unprotected and the
    // drop pass would delete it. Discovery goes unclean and the drop
    // pass stands down entirely (the primary candidate's malformed
    // rels has always had exactly that effect), so even the
    // unrelated malformed `z.xml` keeps its bytes — while the
    // PRIMARY's readable chain keeps its roles: `page1.xml` sits
    // uncovered on purpose, and the coverage repair must type it
    // `page+xml` from the primary's index, not `octet-stream` from
    // its extension (CodeRabbit on #491 — discovery continues past
    // the skipped candidate; only drops are gated).
    let malformed_b_pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<Page ID='0'></Pages>"#;
    let malformed_z = r#"<?xml version="1.0" encoding="utf-8"?>
<Zed><Open></Zed>"#;
    // The alternate's sidecar, pointing at ITS pages index.
    let alt_rels = DOC_RELS.replace("pages/pages.xml", "b_pages/pages.xml");
    // One invalid UTF-8 byte mid-sidecar: undecodable as a whole.
    let mut undecodable = alt_rels.as_bytes().to_vec();
    undecodable.insert(undecodable.len() / 2, 0xFF);
    // Decodable XML whose root never closes: malformed markup.
    let malformed_rels = alt_rels.replace("</Relationships>", "");
    // No Override and no `.xml` Default covers `visio/pages/page1.xml`:
    // the coverage repair has to name a type for it.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/A.XML" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/a.xml" ContentType="application/xml"/>
<Override PartName="/visio/b.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/b_pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/z.xml" ContentType="application/xml"/>
</Types>"#;
    for sidecar in [undecodable, malformed_rels.into_bytes()] {
        let bytes = build_pkg(vec![
            ("[Content_Types].xml".into(), ct.into()),
            ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
            ("visio/A.xml".into(), DOCUMENT.into()),
            ("visio/_rels/A.xml.rels".into(), DOC_RELS.into()),
            ("visio/b.xml".into(), DOCUMENT.into()),
            ("visio/_rels/b.xml.rels".into(), sidecar),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                pages_rels(false).into_bytes(),
            ),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
            ("visio/b_pages/pages.xml".into(), malformed_b_pages.into()),
            ("visio/z.xml".into(), malformed_z.into()),
        ]);
        let (fixed, applied) = repair_package(&bytes);
        assert!(
            !applied.iter().any(|r| r.rule_id == "xml-malformed"),
            "an unclean discovery drops nothing: {applied:?}"
        );
        for (part, original) in [
            ("visio/b_pages/pages.xml", malformed_b_pages),
            ("visio/z.xml", malformed_z),
            ("visio/b.xml", DOCUMENT),
        ] {
            assert_eq!(
                extract_part(&fixed, part),
                original,
                "{part} keeps its bytes"
            );
        }
        // The primary's roles survive the skipped candidate: the
        // uncovered page is typed by its index relationship.
        let rebuilt_ct = extract_part(&fixed, "[Content_Types].xml");
        assert!(
            rebuilt_ct.contains(
                r#"PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml""#
            ),
            "coverage types the uncovered page from the primary's index: {rebuilt_ct}"
        );
    }
}

#[test]
fn an_unreadable_primary_sidecar_keeps_the_alternates_roles_for_coverage() {
    // The mirror of the gate above (CodeRabbit's round on #491): the
    // PRIMARY candidate's sidecar cannot be trusted to name ITS
    // indexes — but the readable ALTERNATE's roles are still
    // evidence, and discovery used to return before collecting them,
    // typing the alternate's uncovered page `octet-stream` where its
    // own index named it a page. Discovery now goes unclean (the
    // drop pass stands down — the malformed `z.xml` keeps its bytes)
    // and falls through to the content-role union.
    let malformed_z = r#"<?xml version="1.0" encoding="utf-8"?>
<Zed><Open></Zed>"#;
    let primary_rels = DOC_RELS.replace("pages/pages.xml", "a_pages/pages.xml");
    // One invalid UTF-8 byte mid-sidecar: undecodable as a whole.
    let mut undecodable = primary_rels.as_bytes().to_vec();
    undecodable.insert(undecodable.len() / 2, 0xFF);
    // Decodable XML whose root never closes: malformed markup.
    let malformed_rels = primary_rels.replace("</Relationships>", "");
    // No Override and no `.xml` Default covers `visio/pages/page1.xml`:
    // the coverage repair has to name a type for it.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/A.XML" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/a.xml" ContentType="application/xml"/>
<Override PartName="/visio/b.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/z.xml" ContentType="application/xml"/>
</Types>"#;
    for sidecar in [undecodable, malformed_rels.into_bytes()] {
        let bytes = build_pkg(vec![
            ("[Content_Types].xml".into(), ct.into()),
            ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
            ("visio/A.xml".into(), DOCUMENT.into()),
            ("visio/_rels/A.xml.rels".into(), sidecar),
            ("visio/b.xml".into(), DOCUMENT.into()),
            ("visio/_rels/b.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                pages_rels(false).into_bytes(),
            ),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
            ("visio/z.xml".into(), malformed_z.into()),
        ]);
        let (fixed, applied) = repair_package(&bytes);
        assert!(
            !applied.iter().any(|r| r.rule_id == "xml-malformed"),
            "an unclean discovery drops nothing: {applied:?}"
        );
        assert_eq!(extract_part(&fixed, "visio/z.xml"), malformed_z);
        // The readable alternate's role survives the unreadable
        // primary: the uncovered page is typed by its index.
        let rebuilt_ct = extract_part(&fixed, "[Content_Types].xml");
        assert!(
            rebuilt_ct.contains(
                r#"PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml""#
            ),
            "the alternate's role survives the unreadable primary: {rebuilt_ct}"
        );
    }
}

#[test]
fn a_certain_first_main_part_leaves_the_next_main_typed_part_droppable() {
    // The protection is only as wide as the opener's doubt: when the
    // walk's first main-typed part is certain, the opener never
    // reaches the next, and a malformed one stays droppable.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/a.vdoc" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/z.vdoc" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let malformed = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<DecoyMarker></VisioDocument>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
        ("visio/a.vdoc".into(), DOCUMENT.into()),
        ("visio/_rels/a.vdoc.rels".into(), DOC_RELS.into()),
        ("visio/z.vdoc".into(), malformed.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(
        doc.doc_part, "visio/a.vdoc",
        "the first main part is certain"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/z.vdoc"),
        "the part the opener never reaches is dropped: {applied:?}"
    );
    assert!(
        !zip_names(&fixed).iter().any(|n| n == "visio/z.vdoc"),
        "the malformed part is gone"
    );
    assert_eq!(extract_part(&fixed, "visio/a.vdoc"), DOCUMENT);
}

#[test]
fn directory_zip_entries_are_not_parts() {
    // Round 8 opc.rs: `visio/pages/` stored as a directory entry is
    // archive chrome, not a part — reading it as one produced a
    // phantom extension-less part the validator demanded coverage
    // for. The opener skips it exactly like the validator's reader.
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    w.add_directory("visio/", opts).unwrap();
    w.add_directory("visio/pages/", opts).unwrap();
    let parts: [(&str, String); 7] = [
        ("[Content_Types].xml", content_types(false)),
        ("_rels/.rels", ROOT_RELS.to_string()),
        ("visio/document.xml", DOCUMENT.to_string()),
        ("visio/_rels/document.xml.rels", DOC_RELS.to_string()),
        ("visio/pages/pages.xml", PAGES.to_string()),
        ("visio/pages/_rels/pages.xml.rels", pages_rels(false)),
        ("visio/pages/page1.xml", PAGE1.to_string()),
    ];
    for (name, data) in &parts {
        w.start_file(*name, opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    let diags = validate_bytes(&bytes);
    assert!(diags.is_empty(), "directory entries are chrome: {diags:?}");
    let doc = vsdx::parse::parse_bytes(&bytes)
        .unwrap_or_else(|e| panic!("the opener skips directory entries too: {e:#}"));
    assert_eq!(doc.pages.len(), 1);
}

#[test]
fn an_entry_ending_in_a_backslash_is_a_directory_entry() {
    // zip's `is_dir` — what the validator's reader asks — takes a
    // name ending in `\` for a directory as well as `/`. The opener
    // tested `/` alone, so one such entry was archive chrome to the
    // validator and a part to the opener: a stored payload was read
    // as a part the validator never saw.
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    w.start_file("visio\\", opts).unwrap();
    w.write_all(b"chrome").unwrap();
    let parts: [(&str, String); 7] = [
        ("[Content_Types].xml", content_types(false)),
        ("_rels/.rels", ROOT_RELS.to_string()),
        ("visio/document.xml", DOCUMENT.to_string()),
        ("visio/_rels/document.xml.rels", DOC_RELS.to_string()),
        ("visio/pages/pages.xml", PAGES.to_string()),
        ("visio/pages/_rels/pages.xml.rels", pages_rels(false)),
        ("visio/pages/page1.xml", PAGE1.to_string()),
    ];
    for (name, data) in &parts {
        w.start_file(*name, opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    let diags = validate_bytes(&bytes);
    assert!(diags.is_empty(), "directory entries are chrome: {diags:?}");
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(
        pkg.part("visio\\"),
        None,
        "the opener skips the entries the validator skips"
    );
}

#[test]
fn the_index_rel_warning_names_the_id_the_opener_selects() {
    // Round 8: the opener resolves an index entry by the `r:id` on
    // the ENTRY first and falls back to its `<Rel>` child — the
    // warning must judge the id that actually resolves.
    const ATTR_UNDEF: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1' r:id='rId9'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;
    // The entry's own rId9 is undefined: the page opens EMPTY (the
    // defined child id does not save it), and the warning says rId9.
    let pkg = Pkg {
        pages: ATTR_UNDEF,
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let diags = validate_bytes(&bytes);
    assert_eq!(
        rules(&diags),
        ["opc-index-rel-unresolved"],
        "the SELECTED id warns: {diags:?}"
    );
    assert!(
        diags[0].message.contains("rId9"),
        "the entry attribute is the selected id: {diags:?}"
    );
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages[0].part, "", "the opener opens the entry empty");

    // The mirror: the attribute is DEFINED and the child names an
    // undefined id — the opener uses the attribute, the page opens,
    // and nothing warns.
    const CHILD_UNDEF: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1' r:id='rId1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId9'/>
</Page>
</Pages>"#;
    let pkg = Pkg {
        pages: CHILD_UNDEF,
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let diags = validate_bytes(&bytes);
    assert!(
        diags.is_empty(),
        "the unselected child id is not judged: {diags:?}"
    );
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(
        doc.pages[0].part, "visio/pages/page1.xml",
        "the opener resolves by the attribute"
    );
    assert_eq!(doc.pages[0].shapes.len(), 1);
}

#[test]
fn a_case_variant_sidecar_saves_under_its_stored_name() {
    // Round 8 write.rs: the doc rels sidecar stored as
    // `visio/_rels/DOCUMENT.xml.rels` while the main part keeps the
    // canonical spelling — the writer derives the sidecar name from
    // the main part (`visio/_rels/document.xml.rels`) and used to ADD
    // it beside the copied stored entry: two case-equivalent zip
    // entries the package's own validator folds to one part. The
    // fresh bytes now claim the STORED twin's slot.
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/DOCUMENT.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages.len(), 1, "the variant sidecar still resolves");
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(
        diags.is_empty(),
        "no case-variant twin survives the save: {diags:?}"
    );
    // Exactly one doc sidecar, under the STORED spelling.
    let mut r = zip::ZipArchive::new(std::io::Cursor::new(&saved)).unwrap();
    let mut doc_rels_entries = 0;
    for i in 0..r.len() {
        let name = r
            .by_index(i)
            .unwrap()
            .name()
            .unwrap_or_default()
            .to_string();
        if name.eq_ignore_ascii_case("visio/_rels/document.xml.rels") {
            doc_rels_entries += 1;
            assert_eq!(name, "visio/_rels/DOCUMENT.xml.rels", "stored spelling");
        }
    }
    assert_eq!(doc_rels_entries, 1, "one sidecar entry");
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 1);
    assert_eq!(reopened.pages[0].shapes.len(), 1);
}

#[test]
fn an_uncovered_index_linked_dat_page_drops_in_one_pass() {
    // Round 8: the drop scan and the coverage pass must agree — an
    // index-linked `sheet.dat` with NO coverage is page XML by the
    // type the coverage pass would assign, so a malformed one drops
    // in the SAME repair. The name/manifest verdict alone used to
    // skip it, the coverage pass then typed it page+xml, and the CLI
    // wrote a package that still failed to open (a SECOND repair was
    // needed to remove it).
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
</Types>"#;
    let pages_rels = pages_rels(false).replace(r#"Target="page1.xml""#, r#"Target="sheet.dat""#);
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels.into_bytes(),
        ),
        (
            "visio/pages/sheet.dat".into(),
            MALFORMED_PAGE1.as_bytes().to_vec(),
        ),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/sheet.dat"),
        "the uncovered page drops in the same pass: {applied:?}"
    );
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "opc-content-type-missing" && r.part == "visio/pages/sheet.dat"),
        "no coverage is assigned to a part the same pass drops: {applied:?}"
    );
    let remaining = validate_bytes(&fixed);
    assert!(
        remaining.iter().all(|d| d.severity != Severity::Error),
        "one repair opens: {remaining:?}"
    );
    let doc = vsdx::parse::parse_bytes(&fixed)
        .unwrap_or_else(|e| panic!("the repaired package opens without a second pass: {e:#}"));
    assert_eq!(doc.pages.len(), 1, "the empty page survives");
}

#[test]
fn external_target_mode_relationships_keep_their_targets() {
    // Round 8 opc.rs: externality is TargetMode, not a `/external`
    // type suffix — the opener used to resolve an external
    // hyperlink target against the owning part's directory and
    // record `visio/https:/example.org/a`.
    let doc_rels = format!(
        "{rels}<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"https://example.org/a\" TargetMode=\"External\"/>\n</Relationships>",
        rels = DOC_RELS.trim_end().trim_end_matches("</Relationships>")
    );
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let rels = doc
        .package
        .as_ref()
        .expect("the document retains its package")
        .relationships("visio/document.xml");
    let external = rels
        .iter()
        .find(|(id, _, _, _)| id == "rId2")
        .expect("the external relationship is kept");
    assert_eq!(
        external.2, "https://example.org/a",
        "an external target is never resolved against the package"
    );
    let diags = validate_bytes(&bytes);
    assert!(
        diags.is_empty(),
        "the opener alignment stays clean: {diags:?}"
    );
}

#[test]
fn a_page_relationship_to_a_missing_part_recovers_on_save() {
    // Round 8: the model KEEPS the rel's own path when the target's
    // ZIP part is missing (`visio/pages/my-page.xml` below) — the
    // save's page reconciliation then materializes the part under
    // that path and keeps the ONE existing relationship (no dangling
    // rel, no duplicate), instead of emptying the part name and
    // silently pruning the relationship.
    let pages_rels = pages_rels(false).replace(r#"Target="page1.xml""#, r#"Target="my-page.xml""#);
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false)
                .replace(r#"/visio/pages/page1.xml"#, r#"/visio/pages/my-page.xml"#)
                .into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels.into_bytes(),
        ),
        // visio/pages/my-page.xml deliberately ABSENT.
    ]);
    // Pre-save state: the part is missing, the rel dangles.
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"opc-dangling-rel"),
        "the fixture really is broken"
    );
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(
        doc.pages[0].part, "visio/pages/my-page.xml",
        "the model keeps the rel's own path"
    );
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(
        diags.is_empty(),
        "the save recovers the page at its own path: {diags:?}"
    );
    // Exactly ONE page relationship — recovery, not duplication.
    let rels = extract_part(&saved, "visio/pages/_rels/pages.xml.rels");
    assert_eq!(
        rels.matches(r#"Type="http://schemas.microsoft.com/visio/2010/relationships/page""#)
            .count(),
        1,
        "one page relationship: {rels}"
    );
    assert!(
        extract_part(&saved, "visio/pages/my-page.xml").contains("PageContents"),
        "the part is materialized at the rel's path"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 1);
}

#[test]
fn zip_entries_sharing_one_exact_name_are_rejected() {
    // Round 9: the LOCKED zip (9.9.0) keys its central-directory map
    // by name, so two members with the EXACT same name collapse
    // before the fold check ever runs (`archive.len()` counts the
    // survivors) and one payload would silently vanish from an
    // unrelated repair — the round-8 refutation read a different
    // minor's source tree. The archive's own duplicate count now
    // fails the read; the fixture (#480) bumps BOTH EOCD entry
    // counts so the archive actually opens — a single-count splice
    // reads as multi-disk, which the reader refuses before any
    // duplicate check runs, and the guard below was never reached.
    let bytes = zip_with_an_exact_duplicate_entry();

    let diags = validate_bytes(&bytes);
    assert!(
        rules(&diags) == ["zip-open"],
        "the exact duplicate fails the read: {diags:?}"
    );
    // `zip-open` covers every read failure; the message proves THIS
    // failure is the duplicate-name guard, not the open refusal.
    assert!(
        diags[0]
            .message
            .contains("two zip entries share one exact name"),
        "{:?}",
        diags[0]
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied.is_empty(),
        "an unreadable archive is never rewritten"
    );
    assert_eq!(fixed, bytes, "the bytes come back untouched");
}

#[test]
fn an_external_pages_relationship_is_not_a_part_lookup() {
    // Round 9: externality is `TargetMode`, and an external rel is
    // excluded from every part lookup — an EXTERNAL pages-typed rel
    // whose relative target HAPPENS to name a real archive part must
    // not win the pages-index selection over the internal one.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml" TargetMode="External"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes)
        .unwrap_or_else(|e| panic!("the opener resolves the internal rel: {e:#}"));
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].shapes.len(), 1, "the page loads its part");
    let diags = validate_bytes(&bytes);
    assert!(
        diags.is_empty(),
        "the external rel is not dangling: {diags:?}"
    );
}

#[test]
fn a_typeless_relationship_does_not_define_an_index_id() {
    // Round 9: the opener's rels reader requires Id AND Type AND
    // Target — a `<Relationship>` missing its Type is dropped there,
    // so the validator's defined-set must not count its id either:
    // a page selecting it opens EMPTY and must warn.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Target="page1.xml"/>
</Relationships>"#;
    let pkg = Pkg {
        pages_rels: rels.to_string(),
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let diags = validate_bytes(&bytes);
    assert!(
        rules(&diags).contains(&"opc-index-rel-unresolved"),
        "the typeless entry does not define rId1: {diags:?}"
    );
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages[0].part, "", "the opener drops the entry");
}

#[test]
fn a_rels_part_with_a_typeless_entry_is_never_rebuilt() {
    // Round 9: the prune rebuild re-emits Id/Type/Target
    // unconditionally — an entry missing its Type would come back
    // with a synthesized `Type=""` the source never carried (the
    // opener refused it before the repair and would accept it
    // after). Such a sidecar is left untouched: the dangling
    // diagnostic stands.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Target="page9.xml"/>
</Relationships>"#;
    let pkg = Pkg {
        pages_rels: rels.to_string(),
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"opc-dangling-rel"),
        "the fixture dangles"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
        "the sidecar is not rebuilt: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/_rels/pages.xml.rels"),
        rels,
        "the typeless entry keeps its bytes"
    );
}

#[test]
fn an_override_typing_a_case_variant_part_name_is_folded() {
    // Round 9: Override PartNames compare case-insensitively (OPC) —
    // the opener's exact-key lookup used to miss `/A.xml` for the
    // stored `a.xml` while the validator's folded mirror hit it, so
    // the two could select DIFFERENT main parts and repair could
    // drop the one the opener opens.
    //
    // The folded override is the ONLY thing that makes `a.xml` a
    // main part here: no relationship names it. A healthy `a.xml`
    // opens through that override alone — the control — and the
    // malformed variant is protected by the same lookup.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/A.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</Relationships>"#;
    let package = |main: &str| {
        build_pkg(vec![
            ("[Content_Types].xml".into(), ct.into()),
            ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
            ("visio/a.xml".into(), main.into()),
            ("visio/_rels/a.xml.rels".into(), doc_rels.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                pages_rels(false).into_bytes(),
            ),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
        ])
    };
    // The control: through the folded override alone the opener takes
    // `a.xml` as the main part and reads its pages.
    let healthy = package(DOCUMENT);
    let doc = vsdx::parse::parse_bytes(&healthy)
        .unwrap_or_else(|e| panic!("the folded override alone makes a.xml the main part: {e:#}"));
    assert_eq!(doc.pages.len(), 1, "the control opens with its page");
    let malformed_doc = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/office/visio/2012/main'>
<StyleSheets></VisioDocument>"#;
    let bytes = package(malformed_doc);
    assert!(
        rules(&validate_bytes(&bytes)).contains(&"xml-malformed"),
        "the malformed main part is reported"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied.iter().any(|r| r.rule_id == "xml-malformed"),
        "the folded override alone protects the opener's main part: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/a.xml"),
        malformed_doc,
        "the protected part keeps its bytes"
    );
}

#[test]
fn materializing_a_missing_part_never_rewrites_the_sidecar() {
    // Round 9: a save that only MATERIALIZES a missing part (the rel
    // already names it) keeps the sidecar's bytes — the rebuild used
    // to re-serialize it, dropping comments and everything else
    // `RelEntry` does not represent.
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<!-- pages -->\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n<Relationship Id=\"rId1\" Type=\"http://schemas.microsoft.com/visio/2010/relationships/page\" Target=\"my-page.xml\"/>\n</Relationships>";
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false)
                .replace(r#"/visio/pages/page1.xml"#, r#"/visio/pages/my-page.xml"#)
                .into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            rels.as_bytes().to_vec(),
        ),
        // visio/pages/my-page.xml deliberately ABSENT.
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the save recovers the page: {diags:?}");
    assert_eq!(
        extract_part(&saved, "visio/pages/_rels/pages.xml.rels"),
        rels,
        "an unchanged relationship list keeps its bytes, comment intact"
    );
}

#[test]
fn a_target_matching_relationship_is_rebound_to_the_index_id() {
    // Round 9: when the rel already names the target but under a
    // DIFFERENT id than the index selects, the entry is REBOUND — a
    // skip alone would leave the materialized part unreachable.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="my-page.xml"/>
<Relationship Id="rId9" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="my-page.xml"/>
</Relationships>"#;
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId9'/>
</Page>
</Pages>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false)
                .replace(r#"/visio/pages/page1.xml"#, r#"/visio/pages/my-page.xml"#)
                .into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), pages.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        // visio/pages/my-page.xml deliberately ABSENT.
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages[0].part, "visio/pages/my-page.xml");
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(
        diags.is_empty(),
        "the saved index and rels agree: {diags:?}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(
        reopened.pages[0].part, "visio/pages/my-page.xml",
        "the page reaches its part"
    );
}

#[test]
fn two_case_variant_absent_targets_materialize_as_one_part() {
    // Round 9: two rels naming `my-page.xml` and `MY-PAGE.xml` with
    // NEITHER part present — the model keeps both spellings, and the
    // materialization claims ONE stored slot instead of writing two
    // fold-equivalent zip entries the reader rejects.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="my-page.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="MY-PAGE.xml"/>
</Relationships>"#;
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'><Rel r:id='rId1'/></Page>
<Page ID='1' NameU='Page-2' Name='Page-2'><Rel r:id='rId2'/></Page>
</Pages>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false)
                .replace(r#"/visio/pages/page1.xml"#, r#"/visio/pages/my-page.xml"#)
                .into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), pages.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        // both page parts deliberately ABSENT.
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages.len(), 2);
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(
        !diags.iter().any(|d| d.rule_id == "zip-open"),
        "no fold-equivalent pair survives the save: {diags:?}"
    );
    assert!(
        diags.iter().all(|d| d.severity != Severity::Error),
        "the saved package opens: {diags:?}"
    );
}

#[test]
fn a_prefixed_sidecar_gains_the_windows_relationship_surgically() {
    // Round 9: the windows append SPLICES into the stored bytes — a
    // prefixed, commented sidecar keeps its comment, its prefixed
    // pages entry, and gains the windows entry; the exact-name rels
    // parser used to read it as EMPTY and the rebuild wrote the
    // windows entry alone, stranding the pages relationship.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<!-- document rels -->
<r:Relationships xmlns:r="http://schemas.openxmlformats.org/package/2006/relationships">
<r:Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</r:Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/DOCUMENT.xml.rels".into(), rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        // no windows part, no windows override: the save must add one.
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages.len(), 1, "the prefixed rels parse");
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
    let out = extract_part(&saved, "visio/_rels/DOCUMENT.xml.rels");
    assert!(out.contains("<!-- document rels -->"), "the comment: {out}");
    assert!(
        out.contains(r#"<r:Relationship Id="rId1""#),
        "the prefixed entry survives verbatim: {out}"
    );
    assert!(
        out.contains(r#"Type="http://schemas.microsoft.com/visio/2010/relationships/windows""#),
        "the windows entry is spliced in: {out}"
    );
    assert_eq!(
        out.matches("<r:Relationship").count() + out.matches("<Relationship ").count() - 1,
        2,
        "exactly two entries: {out}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 1, "the pages relationship survives");
    assert_eq!(reopened.pages[0].shapes.len(), 1);
}

#[test]
fn a_stored_windows_part_is_never_replaced_by_the_placeholder() {
    // Round 9: a stored `visio/Windows.xml` with real content and a
    // windows relationship, but no windows Override — the fold-aware
    // existence check keeps the original bytes; only the override is
    // added, naming the STORED spelling.
    let windows = r#"<?xml version="1.0" encoding="utf-8"?>
<Windows xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Window ID='0'><Cell N='WindowWidth' V='8'/></Window>
</Windows>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/windows" Target="Windows.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/Windows.xml".into(), windows.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
    assert_eq!(
        extract_part(&saved, "visio/Windows.xml"),
        windows,
        "the stored windows part keeps its bytes"
    );
    assert!(
        !extract_part(&saved, "[Content_Types].xml").contains("/visio/windows.xml\""),
        "the override names the STORED spelling"
    );
}

// -- a manifest the writer cannot read is left as stored --------------------
// The writer keeps its own manifest reader, and the passes that rebuild
// `[Content_Types].xml` from what it read — the windows append, the
// page and master reconciles — could not tell a manifest that reader
// RECOGNIZED with no declarations from one it did not recognize at
// all: both parsed as two empty lists. So a manifest the opener reads
// (its reader asks no namespace) but the writer does not lost every
// declaration the first time a save touched it, and came back
// carrying only the pass's own addition.

/// A manifest with no namespace declaration: the opener's reader takes
/// its declarations by bare name; the writer's and the validator's
/// require the OPC content-types namespace.
const MANIFEST_WITHOUT_NAMESPACE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types>
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="png" ContentType="image/png"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;

/// The drawing fixture under a manifest of the caller's choosing,
/// with no windows part: a save wants to add one and declare it.
fn package_under(ct: &str) -> Vec<u8> {
    build_pkg(vec![
        ("[Content_Types].xml".into(), ct.as_bytes().to_vec()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ])
}

/// A document saved once through the writer.
fn save_doc(doc: &vsdx::model::Document) -> Vec<u8> {
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(doc, &mut saved).unwrap();
    saved.into_inner()
}

#[test]
fn an_unrecognized_manifest_is_kept_as_stored_when_the_save_wants_a_windows_part() {
    // The manifest used to come back carrying ONLY the windows
    // override: the main document override, the PNG default and every
    // other declaration were gone. Nothing half-done either — no
    // windows part goes in without the declaration the pass cannot add.
    let bytes = package_under(MANIFEST_WITHOUT_NAMESPACE);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        MANIFEST_WITHOUT_NAMESPACE,
        "every stored declaration stays, byte for byte"
    );
    assert!(
        !zip_names(&saved)
            .iter()
            .any(|n| n.eq_ignore_ascii_case("visio/windows.xml")),
        "no windows part without its declaration"
    );
    assert_eq!(
        rules(&validate_bytes(&saved)),
        rules(&validate_bytes(&bytes)),
        "the save adds no defect and hides none"
    );
    assert_eq!(
        vsdx::parse::parse_bytes(&saved).unwrap().pages.len(),
        1,
        "the drawing still opens"
    );
}

#[test]
fn a_recognized_manifest_with_no_declarations_still_gains_the_windows_override() {
    // The other side of the distinction: an EMPTY manifest the writer
    // does recognize is rebuilt — there is nothing in it to lose.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#;
    let doc = vsdx::parse::parse_bytes(&package_under(ct)).unwrap();
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/windows.xml").as_deref(),
        Some("application/vnd.ms-visio.windows+xml"),
        "the pass still declares the part it adds"
    );
}

#[test]
fn adding_the_windows_override_keeps_the_stored_declarations() {
    // A recognized manifest: the rebuild carries forward what was
    // declared — the main document override, the PNG default a media
    // part relies on, the pages and page overrides — beside the new
    // windows one.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="png" ContentType="image/png"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.as_bytes().to_vec()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        // A media part that depends on the PNG default.
        (
            "visio/media/image1.png".into(),
            b"\x89PNG\r\n\x1a\n".to_vec(),
        ),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    for (part, expected) in [
        (
            "visio/document.xml",
            "application/vnd.ms-visio.drawing.main+xml",
        ),
        ("visio/media/image1.png", "image/png"),
        (
            "visio/pages/pages.xml",
            "application/vnd.ms-visio.pages+xml",
        ),
        ("visio/pages/page1.xml", "application/vnd.ms-visio.page+xml"),
        ("visio/windows.xml", "application/vnd.ms-visio.windows+xml"),
    ] {
        assert_eq!(
            pkg.content_type_of(part).as_deref(),
            Some(expected),
            "{part} is declared after the save"
        );
    }
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

#[test]
fn an_added_page_on_an_unrecognized_manifest_fails_the_save() {
    // The page reconcile shares the manifest reader: the new page's
    // part and relationship are the model's to write, but the manifest
    // they would have been declared in is not the writer's to rebuild.
    // A silent skip used to report success over a package whose new
    // page carried no content type (CodeRabbit round 3 on #490) — the
    // save now refuses the edit it cannot declare.
    let bytes = package_under(MANIFEST_WITHOUT_NAMESPACE);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let mut page = doc.pages[0].clone();
    page.part = "visio/pages/page2.xml".to_string();
    page.children
        .retain(|c| !matches!(c, vsdx::model::IndexChild::Rel(_)));
    page.attrs
        .retain(|(k, _)| !(k.len() > 2 && k.ends_with(":id")));
    doc.pages.push(page);
    let mut out = std::io::Cursor::new(Vec::new());
    let err = vsdx::write::save_with(&doc, &mut out)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("cannot declare the added pages"),
        "the save refuses the edit it cannot declare: {err}"
    );
    assert!(
        err.contains("[Content_Types].xml"),
        "the error names the manifest: {err}"
    );
}

#[test]
fn an_added_master_on_an_unrecognized_manifest_fails_the_save() {
    // The master reconcile, same reader: an imported master brings its
    // part, its index and their relationships — and a manifest the
    // writer cannot rebuild refuses the save rather than reporting
    // success over an undeclared master part.
    let bytes = package_under(MANIFEST_WITHOUT_NAMESPACE);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    doc.masters.push(vsdx::model::Master {
        id: 1,
        name_u: Some("Square".into()),
        attrs: vec![("ID".into(), "1".into()), ("NameU".into(), "Square".into())],
        part: "visio/masters/master1.xml".into(),
        contents_attrs: vec![
            (
                "xmlns".into(),
                "http://schemas.microsoft.com/office/visio/2012/main".into(),
            ),
            (
                "xmlns:r".into(),
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships".into(),
            ),
        ],
        ..vsdx::model::Master::default()
    });
    let mut out = std::io::Cursor::new(Vec::new());
    let err = vsdx::write::save_with(&doc, &mut out)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("cannot declare the added masters"),
        "the save refuses the edit it cannot declare: {err}"
    );
}

/// CodeRabbit on PR #602: an unrebuildable manifest the save needs
/// NOTHING from is preserved, not refused — a page materialized at a
/// part whose correct Override the manifest already carries (an
/// indexed target missing from the ZIP, say) restores fine while the
/// stored markup keeps its bytes. The refusal stands only for an edit
/// the manifest still owes a declaration for.
#[test]
fn an_added_page_already_declared_saves_over_an_unrebuildable_manifest() {
    // The root binds no namespace: the OPENER reads its declarations
    // (bare-name lenience), the writer refuses to rebuild it.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types>
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="/visio/pages/page2.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let bytes = package_under(ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let mut page = doc.pages[0].clone();
    page.part = "visio/pages/page2.xml".to_string();
    page.children
        .retain(|c| !matches!(c, vsdx::model::IndexChild::Rel(_)));
    page.attrs
        .retain(|(k, _)| !(k.len() > 2 && k.ends_with(":id")));
    doc.pages.push(page);
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct,
        "the manifest the save needed nothing from keeps its bytes"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 2, "the added page is written");
    assert_eq!(reopened.pages[1].part, "visio/pages/page2.xml");
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/pages/page2.xml").as_deref(),
        Some("application/vnd.ms-visio.page+xml"),
        "the page is typed by the declaration the manifest already carried"
    );
}

/// CodeRabbit on PR #602: the data embed's have-check reads through
/// the opener when the manifest cannot be rebuilt — every wanted
/// declaration already present and correct is the no-edit return
/// (an unrelated duplicated-attribute Default used to fail the embed
/// before the check ran); a MISSING declaration takes the SPLICE
/// (round 2 on PR #602 — it used to refuse).
#[test]
fn authored_data_preserves_an_unrebuildable_manifest_that_already_declares_it() {
    let for_wanted = |overrides: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="png" ContentType="image/png" ContentType="image/x-private"/>
{overrides}
</Types>"#
        )
    };
    let all_declared = for_wanted(concat!(
        r#"<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>"#,
        r#"<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>"#,
        r#"<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>"#,
        r#"<Override PartName="/visio/data/recordsets.xml" ContentType="application/vnd.ms-visio.recordsets+xml"/>"#,
        r#"<Override PartName="/visio/data/recordset1.xml" ContentType="application/vnd.ms-visio.recordset+xml"/>"#,
        r#"<Override PartName="/visio/data/_rels/recordsets.xml.rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
    ));
    let bytes = package_under(&all_declared);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    doc.authored_data = Some(vsdx::model::AuthoredDataParts {
        recordsets_xml: "<DataRecordsets/>".into(),
        cache_xml: "<ADOSnapshot/>".into(),
    });
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        all_declared,
        "the embed that needed nothing keeps the manifest's bytes"
    );
    assert!(
        zip_names(&saved)
            .iter()
            .any(|n| n.eq_ignore_ascii_case("visio/data/recordsets.xml")),
        "the data parts are written"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/data/recordsets.xml").as_deref(),
        Some("application/vnd.ms-visio.recordsets+xml"),
        "typed by the declaration the manifest already carried"
    );

    // The same manifest WITHOUT the recordset declarations: the embed
    // splices all three wanted declarations before the closing tag
    // (round 2 on PR #602) — every other byte, the duplicated
    // attribute included, keeps its place.
    let missing = for_wanted(concat!(
        r#"<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>"#,
        r#"<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>"#,
        r#"<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>"#,
    ));
    let bytes = package_under(&missing);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    doc.authored_data = Some(vsdx::model::AuthoredDataParts {
        recordsets_xml: "<DataRecordsets/>".into(),
        cache_xml: "<ADOSnapshot/>".into(),
    });
    let saved = save_doc(&doc);
    let expected = missing.replace(
        "</Types>",
        concat!(
            r#"<Override PartName="/visio/data/recordsets.xml" ContentType="application/vnd.ms-visio.recordsets+xml"/>"#,
            r#"<Override PartName="/visio/data/recordset1.xml" ContentType="application/vnd.ms-visio.recordset+xml"/>"#,
            r#"<Override PartName="/visio/data/_rels/recordsets.xml.rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
            "</Types>"
        ),
    );
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        expected,
        "the splice declares the data parts and touches nothing else"
    );
}

/// CodeRabbit round 2 on PR #602: media types are case-insensitive
/// tokens — a declaration spelling the page type in UPPERCASE is the
/// same word the writer checks for, and the preservation have-check
/// used to read it as a MISdeclaration, failing a save that needed
/// nothing from the manifest on markup it never had to touch.
#[test]
fn a_case_variant_media_type_still_counts_as_declared() {
    // No namespace on the root: the OPENER reads the declarations
    // (bare-name lenience), the writer refuses to rebuild it.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types>
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="/visio/pages/page2.xml" ContentType="APPLICATION/VND.MS-VISIO.PAGE+XML"/>
</Types>"#;
    let bytes = package_under(ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let mut page = doc.pages[0].clone();
    page.part = "visio/pages/page2.xml".to_string();
    page.children
        .retain(|c| !matches!(c, vsdx::model::IndexChild::Rel(_)));
    page.attrs
        .retain(|(k, _)| !(k.len() > 2 && k.ends_with(":id")));
    doc.pages.push(page);
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct,
        "the case-variant declaration the save needed nothing beyond keeps its bytes"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert!(
        pkg.content_type_of("visio/pages/page2.xml")
            .is_some_and(|ct| ct.eq_ignore_ascii_case("application/vnd.ms-visio.page+xml")),
        "the added page is typed by the case-variant declaration the manifest carried"
    );
}

/// CodeRabbit round 2 on PR #602: a missing data declaration over a
/// manifest the writer cannot REBUILD takes the byte-preserving SPLICE
/// instead of failing the embed — the additions need only a recognized
/// root with a closing tag, never a rebuild. Every other byte
/// (including the duplicated attribute that blocks the rebuild) keeps
/// its place.
#[test]
fn an_embed_splices_its_missing_declarations_into_an_unrebuildable_manifest() {
    // recordset1.xml is the one wanted declaration missing; the
    // duplicated png Default attribute is what blocks the rebuild.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="png" ContentType="image/png" ContentType="image/x-private"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="/visio/data/recordsets.xml" ContentType="application/vnd.ms-visio.recordsets+xml"/>
<Override PartName="/visio/data/_rels/recordsets.xml.rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
</Types>"#;
    let bytes = package_under(ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    doc.authored_data = Some(vsdx::model::AuthoredDataParts {
        recordsets_xml: "<DataRecordsets/>".into(),
        cache_xml: "<ADOSnapshot/>".into(),
    });
    let saved = save_doc(&doc);
    let expected = ct.replace(
        "</Types>",
        concat!(
            r#"<Override PartName="/visio/data/recordset1.xml" ContentType="application/vnd.ms-visio.recordset+xml"/>"#,
            "</Types>"
        ),
    );
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        expected,
        "the splice adds the missing declaration before the closing tag and touches nothing else"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert!(
        pkg.content_type_of("visio/data/recordset1.xml")
            .is_some_and(|ct| ct.eq_ignore_ascii_case("application/vnd.ms-visio.recordset+xml")),
        "the spliced declaration types the cache part"
    );
}

/// CodeRabbit round 2 on PR #602: a removal owes the manifest nothing
/// when it names no Override to prune — a page covered only by the xml
/// Default (or by nothing) leaves the manifest correct as stored, and
/// deleting it over an unrebuildable manifest used to fail the save on
/// markup the deletion never needed to touch.
#[test]
fn a_removal_without_an_override_to_prune_saves() {
    // page2.xml is stored and index-selected but carries no Override;
    // the root binds no namespace, so the manifest cannot be rebuilt.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types>
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let two_pages = PAGES.replace(
        "</Pages>",
        r#"<Page ID='1' NameU='Page-2' Name='Page-2'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId2'/>
</Page>
</Pages>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), two_pages.into_bytes()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(true)
                .replace(r#"Target="page9.xml""#, r#"Target="page2.xml""#)
                .into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/page2.xml".into(), PAGE1.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(
        doc.pages.len(),
        2,
        "the opener reads both index-selected pages"
    );
    doc.pages.truncate(1);
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct,
        "a removal naming no Override leaves the manifest's bytes alone"
    );
    assert!(
        !zip_names(&saved)
            .iter()
            .any(|n| n.eq_ignore_ascii_case("visio/pages/page2.xml")),
        "the removed part is gone"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(
        reopened.pages.len(),
        1,
        "the saved package reopens one page"
    );
}

/// CodeRabbit round 2 on PR #602: the shared scan's convergence made a
/// NESTED declaration the validator's report now reads — an
/// undecodable value in one refuses the whole manifest, and under the
/// refusal the drop path falls back to relationship vouching alone. A
/// relationship vouches XML-hood; it does not overrule the OPENER
/// typing the part binary — the opener scan is lenient where the
/// report is strict, and its maps veto the drop on that path exactly
/// as they do under a trusted manifest (they prevent a deletion, they
/// never authorize one). The control proves the vouch itself still
/// drops when the opener carries no binary word for the part.
#[test]
fn a_relationship_vouch_does_not_overrule_the_openers_binary_word() {
    let pkg_under = |ct: String| {
        build_pkg(vec![
            ("[Content_Types].xml".into(), ct.into_bytes()),
            ("_rels/.rels".into(), ROOT_RELS.into()),
            ("visio/document.xml".into(), DOCUMENT.into()),
            ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                pages_rels(false)
                    .replace(r#"Target="page1.xml""#, r#"Target="sheet.dat""#)
                    .into_bytes(),
            ),
            ("visio/pages/sheet.dat".into(), "not xml at all".into()),
        ])
    };
    // The undecodable value sits in a NESTED declaration the old
    // validator never read — the manifest stayed reportable before the
    // convergence, and the binary dat Default beside it kept its veto.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="dat" ContentType="application/octet-stream"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Wrap><Inner><Override PartName="/payload.dat" ContentType="&unknown;"/></Inner></Wrap>
</Types>"#
        .to_string();
    let (fixed, applied) = repair_package(&pkg_under(ct.clone()));
    assert!(
        !applied.iter().any(|r| r.part == "visio/pages/sheet.dat"),
        "the opener's binary word stands against the relationship vouch: {applied:?}"
    );
    assert!(
        extract_part(&fixed, "visio/pages/sheet.dat").contains("not xml"),
        "the vetoed part keeps its bytes"
    );

    // The control: the same refused manifest WITHOUT the binary word —
    // no Override and no dat Default names the part — and the
    // relationship vouch drops the malformed part as it always did.
    let control = ct.replace(
        r#"<Default Extension="dat" ContentType="application/octet-stream"/>"#,
        "",
    );
    let (fixed, applied) = repair_package(&pkg_under(control));
    assert!(
        applied.iter().any(|r| r.part == "visio/pages/sheet.dat"),
        "the vouch alone still drops the malformed part: {applied:?}"
    );
    assert!(
        !zip_names(&fixed)
            .iter()
            .any(|n| n.eq_ignore_ascii_case("visio/pages/sheet.dat")),
        "the dropped part is gone"
    );
}

#[test]
fn a_repair_pruned_page_rel_keeps_its_honest_warning_through_a_save() {
    // Round 9 (the round-8 narrative question): the dangling rel
    // repair prunes is the one the pages index selects — rId1,
    // defined, pointing at an unstored page9.xml. Before repair that
    // is a dangling TARGET and nothing more: the id is defined, and
    // the unresolved-id warning is absent. The prune leaves the page
    // EMPTY (its index entry now selects an id nothing defines): the
    // warning is repair's own honest report of what it removed, a
    // save does NOT invent contents — it survives the save — and no
    // ERROR ever appears.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page9.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(true).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        rules(&diags).contains(&"opc-dangling-rel"),
        "the index's own rel dangles: {diags:?}"
    );
    assert!(
        !rules(&diags).contains(&"opc-index-rel-unresolved"),
        "the id is defined until the prune: {diags:?}"
    );
    let (repaired, applied) = repair_package(&bytes);
    assert!(
        applied.iter().any(|r| r.rule_id == "opc-dangling-rel"),
        "the dangling rel is pruned: {applied:?}"
    );
    let diags = validate_bytes(&repaired);
    assert!(
        rules(&diags).contains(&"opc-index-rel-unresolved"),
        "the pruned rel leaves the honest warning: {diags:?}"
    );
    let doc = vsdx::parse::parse_bytes(&repaired).unwrap();
    assert_eq!(doc.pages[0].part, "", "the page opens empty");
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(
        diags.iter().all(|d| d.severity != Severity::Error),
        "the saved package opens: {diags:?}"
    );
    assert!(
        rules(&diags).contains(&"opc-index-rel-unresolved"),
        "the warning survives the save — contents are never invented: {diags:?}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 1, "the empty page survives");
}

#[test]
fn a_bare_document_type_does_not_divert_protection() {
    // Round 10: the opener's find_main_part requires `/document` or
    // `/officeDocument` — a bare `Type="document"` rel selects
    // nothing there, and discovery's bare-token match used to
    // protect the DECOY while the real main part stayed droppable.
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="document" Target="visio/decoy.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let malformed_doc = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets></VisioDocument>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), root_rels.into()),
        (
            "visio/decoy.xml".into(),
            r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<DecoyMarker></VisioDocument>"#
                .into(),
        ),
        ("visio/document.xml".into(), malformed_doc.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    // The opener selects the REAL document part — its parse failure
    // names visio/document.xml, not the decoy.
    let err = vsdx::parse::parse_bytes(&bytes).unwrap_err().to_string();
    assert!(
        err.contains("StyleSheets") && !err.contains("DecoyMarker"),
        "the REAL part was selected: {err}"
    );
    let (fixed, applied) = repair_package(&bytes);
    // The no-drop check names the main part alone: the decoy is
    // malformed too, and whether repair drops it is not this test's
    // question.
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/document.xml"),
        "the opener's main part is protected: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/document.xml"),
        malformed_doc,
        "the protected part keeps its bytes"
    );
}

#[test]
fn an_idless_pages_relationship_does_not_divert_protection() {
    // Round 10: the opener's rels reader requires Id+Type+Target, so
    // an id-less `/pages` rel first in document order selects
    // nothing — discovery used to protect its DECOY target while the
    // complete rel's malformed index stayed droppable.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/decoy.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</Relationships>"#;
    let malformed_pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<Page ID='0'></Pages>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/decoy.xml".into(), PAGES.into()),
        ("visio/pages/pages.xml".into(), malformed_pages.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    // The opener resolves the complete rel — its parse failure names
    // pages/pages.xml, not the decoy.
    let err = vsdx::parse::parse_bytes(&bytes).unwrap_err().to_string();
    assert!(
        err.contains("</Page>"),
        "the malformed REAL index was selected (the decoy is healthy): {err}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/pages.xml"),
        "the opener's index is protected: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/pages.xml"),
        malformed_pages,
        "the protected index keeps its bytes"
    );
}

// -- an EMPTY Id is not a missing one ---------------------------------------
// The opener reads an entry whose Id, Type and Target are all PRESENT
// — `Id=""` included — and drops only an entry with an attribute
// absent. Discovery's `is_empty()` checks could not tell the two
// apart. An entry with an empty Id named the main part or the index
// the opener opens yet got no protection, and repair dropped it; a
// page selecting it through `r:id=''` opens with its shapes yet was
// reported as opening empty.

#[test]
fn an_empty_id_document_relationship_selects_the_opener_main_part() {
    // `find_main_part` takes the first typed internal entry, `Id=""`
    // included, so this decoy IS the main part the opener opens.
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/decoy.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let malformed_decoy = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<DecoyMarker></VisioDocument>"#;
    // The decoy carries its coverage, so dropping it would be the ONE
    // repair this package has to offer.
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/decoy.xml" ContentType="application/xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), root_rels.into()),
        ("visio/decoy.xml".into(), malformed_decoy.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    // The opener selects the decoy — its parse failure names the
    // decoy's own markup, not the healthy document's.
    let err = vsdx::parse::parse_bytes(&bytes).unwrap_err().to_string();
    assert!(
        err.contains("DecoyMarker"),
        "the empty-Id entry selects the main part: {err}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied.is_empty(),
        "the opener's main part is protected: {applied:?}"
    );
    assert_eq!(fixed, bytes, "nothing applied, nothing rewritten");
}

#[test]
fn a_missing_id_document_relationship_still_selects_nothing() {
    // The other half of the rule: a MISSING Id stays unread. The
    // opener's `find_main_part` skips this entry, so it must not claim
    // the protection either — the complete entry's malformed document
    // stays the protected main part.
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/decoy.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let malformed_doc = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets></VisioDocument>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), root_rels.into()),
        (
            "visio/decoy.xml".into(),
            r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<DecoyMarker></VisioDocument>"#
                .into(),
        ),
        ("visio/document.xml".into(), malformed_doc.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let err = vsdx::parse::parse_bytes(&bytes).unwrap_err().to_string();
    assert!(
        err.contains("StyleSheets") && !err.contains("DecoyMarker"),
        "the REAL part was selected: {err}"
    );
    let (fixed, applied) = repair_package(&bytes);
    // The no-drop check names the main part alone: the decoy is
    // malformed too, and whether repair drops it is not this test's
    // question.
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/document.xml"),
        "the opener's main part is protected: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/document.xml"),
        malformed_doc,
        "the protected part keeps its bytes"
    );
}

#[test]
fn an_empty_id_pages_relationship_selects_the_opener_index() {
    // The index level: `rel_target` takes the first internal `/pages`
    // entry, `Id=""` included, so the empty-Id entry's target is the
    // index the opener reads. Discovery skipped the entry and left
    // the malformed index droppable while protecting the healthy decoy
    // behind it.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/decoy.xml"/>
</Relationships>"#;
    let malformed_pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<Page ID='0'></Pages>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/pages/decoy.xml" ContentType="application/vnd.ms-visio.pages+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/decoy.xml".into(), PAGES.into()),
        ("visio/pages/pages.xml".into(), malformed_pages.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    // The opener resolves the empty-Id entry — its parse failure names
    // pages/pages.xml (the decoy is healthy and would open).
    let err = vsdx::parse::parse_bytes(&bytes).unwrap_err().to_string();
    assert!(
        err.contains("</Page>"),
        "the malformed REAL index was selected (the decoy is healthy): {err}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied.is_empty(),
        "the opener's index is protected: {applied:?}"
    );
    assert_eq!(fixed, bytes, "nothing applied, nothing rewritten");
}

#[test]
fn an_empty_id_page_relationship_resolves_an_empty_index_rid() {
    // An index entry selects its relationship by string equality, so
    // `r:id=''` names the entry with `Id=""` and the opener opens the
    // page with its shapes. The defined-id set skipped the entry and
    // reported a page that opens FINE as empty.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;
    let pages = PAGES.replace(r#"<Rel r:id='rId1'/>"#, r#"<Rel r:id=''/>"#);
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), pages.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(
        doc.pages[0].shapes.len(),
        1,
        "the opener resolves the empty id"
    );
    let diags = validate_bytes(&bytes);
    assert!(
        !rules(&diags).contains(&"opc-index-rel-unresolved"),
        "the entry the opener resolves is defined: {diags:?}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "{applied:?}");
    assert_eq!(fixed, bytes);
}

#[test]
fn a_malformed_manifest_is_not_evidence_for_dropping_a_part() {
    // Round 10: `read_manifest` accepts a prefix-parseable stream —
    // an Override typing a binary-named `payload.dat` as page XML,
    // from a manifest with trailing garbage after `</Types>`, must
    // not make that part droppable. The name-based verdict (not an
    // XML name) stands for the drop scan.
    let ct = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\n<Override PartName=\"/visio/document.xml\" ContentType=\"application/vnd.ms-visio.drawing.main+xml\"/>\n<Override PartName=\"/visio/pages/pages.xml\" ContentType=\"application/vnd.ms-visio.pages+xml\"/>\n<Override PartName=\"/visio/pages/page1.xml\" ContentType=\"application/vnd.ms-visio.page+xml\"/>\n<Override PartName=\"/visio/pages/payload.dat\" ContentType=\"application/vnd.ms-visio.page+xml\"/>\n</Types>trailing garbage";
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        (
            "visio/pages/payload.dat".into(),
            MALFORMED_PAGE1.as_bytes().to_vec(),
        ),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        diags
            .iter()
            .any(|d| d.rule_id == "xml-malformed" && d.part == "[Content_Types].xml"),
        "the manifest defect is reported: {diags:?}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/payload.dat"),
        "a malformed manifest is not drop evidence: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/payload.dat"),
        MALFORMED_PAGE1,
        "the part keeps its bytes"
    );
}

#[test]
fn an_xml_name_under_an_unreliable_manifest_is_no_evidence_for_a_drop() {
    // The other half of that rule: with the manifest unreliable, the
    // drop scan fell back to NAME-based membership — so an unlinked
    // `payload.xml`, declared octet-stream in the very manifest that
    // could not be trusted, was judged malformed and dropped on its
    // name alone, while the diagnostic scan, reading that manifest's
    // prefix, took the same part for binary and reported nothing. A
    // name under an unreliable manifest is no evidence of an XML
    // role; a relationship typed page or master — read from the
    // index rels, not the manifest — is.
    let ct = format!(
        "{}trailing garbage",
        content_types(false).replace(
            "</Types>",
            r#"<Override PartName="/visio/payload.xml" ContentType="application/octet-stream"/></Types>"#
        )
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        (
            "visio/pages/page1.xml".into(),
            MALFORMED_PAGE1.as_bytes().to_vec(),
        ),
        (
            "visio/payload.xml".into(),
            MALFORMED_PAGE1.as_bytes().to_vec(),
        ),
    ]);
    let diags = validate_bytes(&bytes);
    for part in ["[Content_Types].xml", "visio/pages/page1.xml"] {
        assert!(
            diags
                .iter()
                .any(|d| d.rule_id == "xml-malformed" && d.part == part),
            "{part} is reported: {diags:?}"
        );
    }
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/page1.xml"),
        "the index-linked page is dropped on its relationship's word: {applied:?}"
    );
    assert!(
        !applied.iter().any(|r| r.part == "visio/payload.xml"),
        "a name alone never drops a part: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/payload.xml"),
        MALFORMED_PAGE1,
        "the part keeps its bytes"
    );
}

#[test]
fn a_poisoned_trailing_comment_does_not_capture_the_append() {
    // Round 10: a legal trailing comment CONTAINING
    // `</Relationships>` used to win the splice — the appended
    // relationship landed inside the comment and silently vanished.
    // The splice goes in front of the root's closing tag as the XML
    // reader finds it, and the appended child carries the root's OPC
    // prefix.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<r:Relationships xmlns:r="http://schemas.openxmlformats.org/package/2006/relationships">
<r:Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</r:Relationships><!-- trailing note: </Relationships> really -->"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/DOCUMENT.xml.rels".into(), rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
    let out = extract_part(&saved, "visio/_rels/DOCUMENT.xml.rels");
    assert!(
        out.contains("<!-- trailing note: </Relationships> really -->"),
        "the trailing comment survives verbatim and LAST: {out}"
    );
    assert!(
        out.contains(r#"<r:Relationship Id="rId2""#),
        "the appended entry carries the root's prefix: {out}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 1, "the pages relationship survives");
    assert_eq!(reopened.pages[0].shapes.len(), 1);
}

// -- the splice sits in front of the ROOT's closing tag ----------------------
// The writer used to find that tag by string search: the rightmost
// `</…>` with a plain name and only whitespace, comments, and
// processing instructions after it. An end tag inside an UNTERMINATED
// trailing comment or processing instruction has nothing after it, so
// it won the splice and the appended relationship landed where no
// reader would ever see it. And a tail the search did not recognise
// made the writer rebuild the sidecar from its parsed entries,
// discarding the tail and every comment, prefix and unknown attribute
// with it.

/// The package whose document sidecar is `rels` (and which has no
/// windows part), saved once through the writer: (as built, as saved).
fn save_with_document_rels(rels: &str) -> (Vec<u8>, Vec<u8>) {
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    (bytes, saved.into_inner())
}

/// Whether the OPENER resolves the windows relationship the writer
/// added to a saved package's document sidecar.
fn opener_resolves_windows(saved: &[u8]) -> bool {
    vsdx::opc::Package::from_reader(std::io::Cursor::new(saved))
        .unwrap()
        .rel_target("visio/document.xml", "windows")
        .is_some()
}

/// The saved sidecar against the stored one: the head before the
/// root's closing tag and the `tail` after it keep their bytes, and
/// one windows entry sits between.
fn assert_spliced_before_root_end(out: &str, rels: &str, tail: &str) {
    let end = format!("</Relationships>{tail}");
    let head = rels.strip_suffix(&end).unwrap();
    assert!(
        out.starts_with(head) && out.ends_with(&end) && out.len() >= head.len() + end.len(),
        "everything but the entry keeps its bytes: {out}"
    );
    let inserted = &out[head.len()..out.len() - end.len()];
    assert!(
        inserted.starts_with("<Relationship ")
            && inserted.ends_with("/>")
            && inserted.matches("<Relationship").count() == 1
            && inserted.contains("relationships/windows\""),
        "one windows entry is spliced in: {out}"
    );
}

#[test]
fn an_unterminated_tail_cannot_capture_the_append() {
    // Each tail is cut off before its close and holds an end tag with
    // nothing after it.
    for tail in ["<!-- </Relationships>", "<?tool </Relationships>"] {
        let rels = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</Relationships>{tail}"#
        );
        let (bytes, saved) = save_with_document_rels(&rels);
        let out = extract_part(&saved, "visio/_rels/document.xml.rels");
        assert_spliced_before_root_end(&out, &rels, tail);
        assert!(
            opener_resolves_windows(&saved),
            "{tail}: the appended relationship is read: {out}"
        );
        assert_eq!(
            rules(&validate_bytes(&saved)),
            rules(&validate_bytes(&bytes)),
            "{tail}: the save adds no defect and hides none"
        );
    }
}

#[test]
fn trailing_markup_after_the_root_is_kept_as_stored() {
    // What follows the root's closing tag is not the writer's to
    // judge: stray text, or a processing instruction whose content
    // looks like markup, stays byte for byte and the entry goes in
    // front of the real closing tag.
    for tail in ["junk", "<?tool export </Relationships> later ?>"] {
        let rels = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.org/a" TargetMode="External"/>
</Relationships>{tail}"#
        );
        let (bytes, saved) = save_with_document_rels(&rels);
        let out = extract_part(&saved, "visio/_rels/document.xml.rels");
        assert_spliced_before_root_end(&out, &rels, tail);
        assert!(opener_resolves_windows(&saved), "{tail}: {out}");
        assert_eq!(
            rules(&validate_bytes(&saved)),
            rules(&validate_bytes(&bytes)),
            "{tail}: the save adds no defect and hides none"
        );
    }
}

#[test]
fn a_rebuilt_sidecar_keeps_external_target_mode() {
    // Round 10: when there is no closing tag to splice in front of — a
    // sidecar truncated BEFORE its root closes here — the fallback
    // rebuild re-serializes, and used to drop `TargetMode="External"`,
    // internalizing an external hyperlink target.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.org/a" TargetMode="External"/>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let out = extract_part(&saved, "visio/_rels/document.xml.rels");
    assert!(
        out.contains(r#"Target="https://example.org/a" TargetMode="External""#),
        "the external hyperlink stays external through the rebuild: {out}"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the rebuilt sidecar is clean: {diags:?}");
}

#[test]
fn the_rid_floor_ignores_incomplete_sidecar_entries() {
    // Round 10: a sidecar with a complete rId1 and a TYPELESS rId9 —
    // the opener drops the typeless one, and the index serializer
    // floors over the opener's list. A page the model adds without
    // its own rId must get the SAME synthesized id in the index and
    // the sidecar (rId2), not rId2 beside rId10.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId9" Target="x"/>
</Relationships>"#;
    let pkg = Pkg {
        pages_rels: rels.to_string(),
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    // Simulate an added page (the edit path): a page with a part of
    // its own and NO rId, not present in the source rels.
    let mut page = doc.pages[0].clone();
    page.part = "visio/pages/page2.xml".to_string();
    page.children
        .retain(|c| !matches!(c, vsdx::model::IndexChild::Rel(_)));
    page.attrs
        .retain(|(k, _)| !(k.len() > 2 && k.ends_with(":id")));
    doc.pages.push(page);
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let rels = extract_part(&saved, "visio/pages/_rels/pages.xml.rels");
    assert!(
        rels.contains(r#"Id="rId2""#),
        "the synthesized id floors over complete entries only: {rels}"
    );
    assert!(
        !rels.contains("rId10"),
        "the typeless entry does not raise the floor: {rels}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 2);
    assert_eq!(
        reopened.pages[1].part, "visio/pages/page2.xml",
        "the added page reaches its part"
    );
}

#[test]
fn a_case_variant_rel_target_is_an_unchanged_page() {
    // Round 10: the rel names `PAGE1.xml`, the stored part is
    // `page1.xml`, and the model records the STORED spelling — the
    // literal target comparison used to report one addition AND one
    // removal for an unchanged page, rebuilding the sidecar for
    // nothing. Folded comparison: no change at all.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="PAGE1.xml"/>
</Relationships>"#;
    let pkg = Pkg {
        pages_rels: rels.to_string(),
        ..Pkg::default()
    };
    let bytes = pkg_bytes(&pkg);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(
        doc.pages[0].part, "visio/pages/page1.xml",
        "stored spelling"
    );
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the round-trip is clean: {diags:?}");
    assert_eq!(
        extract_part(&saved, "visio/pages/_rels/pages.xml.rels"),
        rels,
        "an unchanged page leaves the sidecar byte-identical"
    );
}

#[test]
fn an_id_still_used_by_another_entry_is_not_rebound() {
    // Round 10: two rels name the same missing part under rId1 and
    // rId9, and two index entries select them — the rebind must not
    // overwrite rId1 (still used) to rId9. Both bindings keep their
    // ids; both pages materialize the one part.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="my-page.xml"/>
<Relationship Id="rId9" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="my-page.xml"/>
</Relationships>"#;
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'><Rel r:id='rId1'/></Page>
<Page ID='1' NameU='Page-2' Name='Page-2'><Rel r:id='rId9'/></Page>
</Pages>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false)
                .replace(r#"/visio/pages/page1.xml"#, r#"/visio/pages/my-page.xml"#)
                .into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), pages.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        // visio/pages/my-page.xml deliberately ABSENT.
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let mut saved = std::io::Cursor::new(Vec::new());
    vsdx::write::save_with(&doc, &mut saved).unwrap();
    let saved = saved.into_inner();
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "both bindings survive: {diags:?}");
    assert_eq!(
        extract_part(&saved, "visio/pages/_rels/pages.xml.rels"),
        rels,
        "neither entry is rebound while both ids are in use"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 2);
    assert_eq!(reopened.pages[0].part, "visio/pages/my-page.xml");
    assert_eq!(reopened.pages[1].part, "visio/pages/my-page.xml");
}

// -- the opener mirrors the validator's duplicate-name checks -------------

/// The healthy package plus one more entry under another spelling of
/// `visio/pages/page1.xml`.
fn pkg_bytes_with_a_page1_twin(twin: &str) -> Vec<u8> {
    build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        (twin.into(), b"<dup/>".to_vec()),
    ])
}

/// A zip whose central directory lists one entry twice. The locked
/// zip writer refuses duplicate names, so the fixture splices a copy
/// of one central-directory record by hand (both records point at the
/// same stored local header).
fn zip_with_an_exact_duplicate_entry() -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    w.start_file("p1", opts).unwrap();
    w.write_all(b"one").unwrap();
    w.start_file("p2", opts).unwrap();
    w.write_all(b"two").unwrap();
    let base = w.finish().unwrap().into_inner();
    // EOCD: signature(4), disk(2) at 4, cd_disk(2) at 6, then
    // entries_on_this_disk(2) at 8, total_entries(2) at 10,
    // cd_size(4) at 12, cd_offset(4) at 16, comment_len(2) at 20.
    let eocd_at = base.len() - 22;
    let cd_offset =
        u32::from_le_bytes(base[eocd_at + 16..eocd_at + 20].try_into().unwrap()) as usize;
    // The FIRST central-directory record: 46 fixed bytes + name.
    let name_len =
        u16::from_le_bytes(base[cd_offset + 28..cd_offset + 30].try_into().unwrap()) as usize;
    let extra_len =
        u16::from_le_bytes(base[cd_offset + 30..cd_offset + 32].try_into().unwrap()) as usize;
    let comment_len =
        u16::from_le_bytes(base[cd_offset + 32..cd_offset + 34].try_into().unwrap()) as usize;
    let rec_len = 46 + name_len + extra_len + comment_len;
    let mut bytes = base[..eocd_at].to_vec();
    bytes.extend_from_slice(&base[cd_offset..cd_offset + rec_len]); // the duplicate
    let mut eocd = base[eocd_at..].to_vec();
    // BOTH entry counts move: "on this disk" differing from "total"
    // reads as a multi-disk archive, which the reader refuses at open
    // — before any duplicate check runs.
    eocd[8..10].copy_from_slice(&3u16.to_le_bytes());
    eocd[10..12].copy_from_slice(&3u16.to_le_bytes());
    let cd_size =
        u32::from_le_bytes(base[eocd_at + 12..eocd_at + 16].try_into().unwrap()) + rec_len as u32;
    eocd[12..16].copy_from_slice(&cd_size.to_le_bytes());
    bytes.extend_from_slice(&eocd);
    bytes
}

#[test]
fn opener_rejects_entries_folding_to_one_opc_part_name() {
    // The opener carries the validator's round-5/round-6 rule:
    // `PAGE1.xml` beside `page1.xml` (or beside `/visio/pages/
    // page1.xml`) is ONE OPC part with two payloads, and the opener
    // used to keep both — the exact-first lookup picked one, a
    // case-variant query picked the other at map order.
    for twin in ["visio/pages/PAGE1.xml", "/visio/pages/page1.xml"] {
        let err =
            vsdx::Package::from_reader(std::io::Cursor::new(pkg_bytes_with_a_page1_twin(twin)))
                .unwrap_err();
        assert!(
            matches!(
                &err,
                vsdx::opc::OpcError::CollidingPartName(k)
                    if k.eq_ignore_ascii_case("visio/pages/page1.xml")
            ),
            "{twin}: got: {err}"
        );
    }
}

#[test]
fn opener_rejects_entries_sharing_one_exact_name() {
    // And the validator's round-9 rule: exact duplicates collapse in
    // the archive reader before any loop sees them, so only the
    // archive's own duplicate count can catch them.
    let err = vsdx::Package::from_reader(std::io::Cursor::new(zip_with_an_exact_duplicate_entry()))
        .unwrap_err();
    assert!(
        matches!(err, vsdx::opc::OpcError::DuplicateEntryName),
        "got: {err}"
    );
}

#[test]
fn opener_still_resolves_a_folded_name_to_its_one_stored_spelling() {
    // Rejecting twins must not cost the opener its OPC
    // case-insensitive match: one stored spelling still answers any
    // case-variant query, and names itself for the writer.
    let pkg = vsdx::Package::from_reader(std::io::Cursor::new(pkg_bytes(&Pkg::default()))).unwrap();
    assert_eq!(
        pkg.resolve_part("visio/pages/PAGE1.XML"),
        Some("visio/pages/page1.xml")
    );
    assert_eq!(pkg.part("/VISIO/PAGES/PAGE1.XML"), Some(PAGE1.as_bytes()));
}

// -- contested Override declarations are not drop evidence ----------------

/// The healthy package plus one malformed part whose content type the
/// given Override declarations (PartName, ContentType — document
/// order) speak for.
fn pkg_bytes_with_payload_overrides(stored: &str, declarations: &[(&str, &str)]) -> Vec<u8> {
    let overrides = declarations
        .iter()
        .map(|(pn, ct)| format!(r#"<Override PartName="{pn}" ContentType="{ct}"/>"#))
        .collect::<Vec<_>>()
        .join("\n");
    let ct = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
{overrides}
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#
    );
    build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        (stored.into(), MALFORMED_PAGE1.as_bytes().to_vec()),
    ])
}

/// Every entry name of a package, for gone/present assertions.
fn zip_names(bytes: &[u8]) -> Vec<String> {
    let mut r = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..r.len())
        .map(|i| {
            r.by_index(i)
                .unwrap()
                .name()
                .map(|n| n.into_owned())
                .unwrap()
        })
        .collect()
}

#[test]
fn a_single_case_variant_override_still_types_its_part() {
    // One declaration, spelled differently from the stored part, is
    // not contested: it types the part as XML, so the malformed
    // payload is reported and dropped.
    let bytes = pkg_bytes_with_payload_overrides(
        "visio/pages/payload.dat",
        &[("/visio/pages/Payload.dat", "application/xml")],
    );
    assert_eq!(rules(&validate_bytes(&bytes)), ["xml-malformed"]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/payload.dat"),
        "got: {applied:?}"
    );
    assert!(
        zip_names(&fixed)
            .iter()
            .all(|n| !n.eq_ignore_ascii_case("visio/pages/payload.dat")),
        "the part is gone"
    );
    assert!(validate_bytes(&fixed).is_empty(), "the repair is complete");
}

#[test]
fn contested_folded_overrides_are_not_evidence_for_dropping_a_part() {
    // Two declarations fold to one part name and disagree — one says
    // binary, the other XML — and the stored spelling matches
    // neither exactly. The folded index used to keep whichever
    // spelling sorted last (the XML one), and a malformed binary
    // payload was droppable on that alone. Contested declarations
    // say nothing; the DISPUTE is the report (#487), and a binary
    // name is never scanned.
    let bytes = pkg_bytes_with_payload_overrides(
        "visio/pages/PAYLOAD.DAT",
        &[
            ("/visio/pages/Payload.dat", "application/octet-stream"),
            ("/visio/pages/payload.dat", "application/xml"),
        ],
    );
    let diags = validate_bytes(&bytes);
    assert_eq!(
        rules(&diags),
        ["opc-content-type-contested"],
        "the dispute is the report, nothing else: {diags:?}"
    );
    assert_eq!(diags[0].part, "visio/pages/PAYLOAD.DAT");
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "got: {applied:?}");
    assert_eq!(fixed, bytes, "nothing applied means nothing rewritten");
}

#[test]
fn an_exact_xml_override_match_outranks_its_case_variant_twin() {
    // Exact-match precedence: the declaration spelling the part's own
    // name is the evidence, whatever a case-variant twin says. It
    // says XML, so the malformed part is still droppable.
    let bytes = pkg_bytes_with_payload_overrides(
        "visio/pages/payload.dat",
        &[
            ("/visio/pages/Payload.dat", "application/octet-stream"),
            ("/visio/pages/payload.dat", "application/xml"),
        ],
    );
    assert_eq!(rules(&validate_bytes(&bytes)), ["xml-malformed"]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/payload.dat"),
        "got: {applied:?}"
    );
    assert!(
        zip_names(&fixed)
            .iter()
            .all(|n| !n.eq_ignore_ascii_case("visio/pages/payload.dat")),
        "the part is gone"
    );
    assert!(validate_bytes(&fixed).is_empty(), "the repair is complete");
}

/// The #481 site-1 manifest: one PartName declared twice, with
/// disagreeing types. The keyed inserts used to keep only the LAST
/// declaration, so document order alone decided what every reader
/// saw — order 1 typed the payload XML and a malformed part was
/// reported and dropped on the strength of a declaration the manifest
/// also contradicts; order 2 hid a genuinely malformed part. Every
/// declaration survives the parse now, the group is contested
/// whichever order carries it, and repair keeps the part either way.
#[test]
fn exact_colliding_override_declarations_read_as_contested() {
    for (first, second) in [
        ("application/octet-stream", "application/xml"),
        ("application/xml", "application/octet-stream"),
    ] {
        let bytes = pkg_bytes_with_payload_overrides(
            "visio/pages/payload.dat",
            &[
                ("/visio/pages/payload.dat", first),
                ("/visio/pages/payload.dat", second),
            ],
        );
        assert_eq!(
            rules(&validate_bytes(&bytes)),
            ["opc-content-type-contested"],
            "the collision itself is the report ({first} first)"
        );
        let (fixed, applied) = repair_package(&bytes);
        assert!(
            applied.iter().all(|r| r.part != "visio/pages/payload.dat"),
            "no side's word drops the part ({first} first): {applied:?}"
        );
        assert_eq!(
            extract_part(&fixed, "visio/pages/payload.dat"),
            MALFORMED_PAGE1,
            "the part survives the collision ({first} first)"
        );
        assert!(
            validate_bytes(&fixed)
                .iter()
                .any(|d| d.rule_id == "opc-content-type-contested"),
            "the disagreement stays reported after repair ({first} first)"
        );
    }
}

/// The Default side of the same defect (#481): two declarations for
/// one extension — an exact collision here; `dat`/`DAT` folds to the
/// same group — disagree. The survivor a keyed insert used to keep
/// typed every `.dat` part by document order; the dispute now types
/// nothing. The extension stays covered (no gap report), a malformed
/// payload is not scanned on one side's word alone, and the opener
/// reads the group by one deterministic pick — the same answer on
/// every read of the same package.
#[test]
fn colliding_default_declarations_read_as_contested() {
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="dat" ContentType="application/octet-stream"/>
<Default Extension="dat" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        (
            "visio/pages/payload.dat".into(),
            MALFORMED_PAGE1.as_bytes().to_vec(),
        ),
    ]);
    assert_eq!(
        rules(&validate_bytes(&bytes)),
        ["opc-content-type-contested"],
        "the dispute is the report, nothing else"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "repair takes no side: {applied:?}");
    assert_eq!(fixed, bytes, "nothing applied means nothing rewritten");
    // The opener's own reading is defined — duplicates read
    // last-wins, by rule — and stable across reads of the same bytes.
    for _ in 0..15 {
        let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
        assert_eq!(
            pkg.content_type_of("visio/pages/payload.dat").as_deref(),
            Some("application/xml")
        );
    }
}

/// #481 step 4: a repair that must rebuild the manifest re-emits
/// EVERY declaration of a contested group as-is — never the survivor
/// a keyed parse would have kept. A stale override (its part absent)
/// forces the rebuild; both an exact collision and a case-variant
/// group ride through it.
#[test]
fn a_manifest_rebuild_carries_every_declaration_of_a_contested_group() {
    for (spelling_a, spelling_b, stored) in [
        // An exact collision…
        (
            "/visio/pages/payload.dat",
            "/visio/pages/payload.dat",
            "visio/pages/payload.dat",
        ),
        // …and a case-variant group matching neither spelling exactly.
        (
            "/visio/pages/Payload.dat",
            "/visio/pages/payload.dat",
            "visio/pages/PAYLOAD.DAT",
        ),
    ] {
        let ct = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="{spelling_a}" ContentType="application/octet-stream"/>
<Override PartName="{spelling_b}" ContentType="application/xml"/>
<Override PartName="/visio/gone.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#
        );
        let bytes = build_pkg(vec![
            ("[Content_Types].xml".into(), ct.into_bytes()),
            ("_rels/.rels".into(), ROOT_RELS.into()),
            ("visio/document.xml".into(), DOCUMENT.into()),
            ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                pages_rels(false).into_bytes(),
            ),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
            (stored.into(), b"plain text, not markup".to_vec()),
        ]);
        let (fixed, applied) = repair_package(&bytes);
        assert!(
            applied
                .iter()
                .any(|r| r.rule_id == "opc-content-type-stale" && r.part == "visio/gone.xml"),
            "the stale override forces the manifest rebuild ({spelling_a}): {applied:?}"
        );
        assert!(
            !applied.iter().any(|r| r.part == stored),
            "the contested part itself is untouched ({spelling_a}): {applied:?}"
        );
        let rebuilt = extract_part(&fixed, "[Content_Types].xml");
        assert!(
            !rebuilt.contains("gone.xml"),
            "the stale override is gone ({spelling_a})"
        );
        for (spelling, ct) in [
            (spelling_a, "application/octet-stream"),
            (spelling_b, "application/xml"),
        ] {
            assert!(
                rebuilt.contains(&format!(
                    r#"<Override PartName="{spelling}" ContentType="{ct}"/>"#
                )),
                "every declaration of the contested group rides the rebuild verbatim ({spelling_a}):\n{rebuilt}"
            );
        }
        assert!(
            validate_bytes(&fixed)
                .iter()
                .any(|d| d.rule_id == "opc-content-type-contested"),
            "the disagreement stays reported after the rebuild ({spelling_a})"
        );
    }
}

/// #481 step 1: the opener's contested fallback used to take whichever
/// declaration its HashMap visited first, so the same package could
/// open on a different main part per read. The contested pick is now
/// defined — the group's first spelling in sorted order — and
/// repeated opens take the same main part every time. `/visio/A.XML`
/// sorts before `/visio/a.XML`, so polarity 1 reads `A.xml` as the
/// main document part and polarity 2 passes over it to the certain
/// `b.xml`.
#[test]
fn a_contested_group_types_the_same_main_part_on_every_read() {
    for (upper, lower, expected) in [
        (
            "application/vnd.ms-visio.drawing.main+xml",
            "application/xml",
            "visio/A.xml",
        ),
        (
            "application/xml",
            "application/vnd.ms-visio.drawing.main+xml",
            "visio/b.xml",
        ),
    ] {
        let ct = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/A.XML" ContentType="{upper}"/>
<Override PartName="/visio/a.XML" ContentType="{lower}"/>
<Override PartName="/visio/b.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#
        );
        let bytes = build_pkg(vec![
            ("[Content_Types].xml".into(), ct.into_bytes()),
            ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
            ("visio/A.xml".into(), DOCUMENT.into()),
            ("visio/_rels/A.xml.rels".into(), DOC_RELS.into()),
            ("visio/b.xml".into(), DOCUMENT.into()),
            ("visio/_rels/b.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                pages_rels(false).into_bytes(),
            ),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
        ]);
        for _ in 0..25 {
            let doc = vsdx::parse::parse_bytes(&bytes)
                .unwrap_or_else(|e| panic!("({upper}) the package opens: {e}"));
            assert_eq!(doc.doc_part, expected, "({upper}) one answer every read");
        }
    }
}

#[test]
fn an_exact_binary_override_match_outranks_an_xml_case_variant_twin() {
    // …and the other way round: the exact match says binary, so the
    // XML twin cannot make the payload droppable — the folded index
    // used to take the twin's word, because its spelling sorted last.
    let bytes = pkg_bytes_with_payload_overrides(
        "visio/pages/Payload.dat",
        &[
            ("/visio/pages/Payload.dat", "application/octet-stream"),
            ("/visio/pages/payload.dat", "application/xml"),
        ],
    );
    assert!(
        validate_bytes(&bytes).is_empty(),
        "the exact match says binary: not scanned"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "got: {applied:?}");
    assert_eq!(fixed, bytes, "nothing applied means nothing rewritten");
}

// -- #487: a name is not XML evidence under a well-formed manifest ----------

#[test]
fn an_unlinked_uncovered_xml_part_is_kept_and_its_gap_reported() {
    // Nothing covers `visio/pages/notes.xml` and no relationship the
    // opener follows leads to it — its `.xml` name (and the coverage
    // sniff's `visio/pages/` convention) used to be the evidence that
    // scanned it, and plain text inside read as malformed XML: the
    // part was deleted. The coverage GAP is the report; the part
    // survives with its bytes. `page1` is malformed too, so the
    // package genuinely fails the plain open — repair's real trigger
    // — and the linked, covered page is the salvage this time.
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        (
            "visio/pages/page1.xml".into(),
            MALFORMED_PAGE1.as_bytes().to_vec(),
        ),
        (
            "visio/pages/notes.xml".into(),
            b"plain text, not markup".to_vec(),
        ),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        diags
            .iter()
            .any(|d| d.rule_id == "opc-content-type-missing" && d.part == "visio/pages/notes.xml"),
        "the coverage gap is the report: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d.rule_id == "xml-malformed" && d.part == "visio/pages/notes.xml"),
        "a name alone is not evidence of an XML role: {diags:?}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/page1.xml"),
        "the linked, covered page is the salvage: {applied:?}"
    );
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/notes.xml"),
        "an uncovered part nothing links is never dropped: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/notes.xml"),
        "plain text, not markup",
        "the part keeps its bytes"
    );
    // The coverage gap still repairs — with the honest unknown, never
    // an XML type this pass invented and a later pass would drop the
    // part on.
    let covered = applied
        .iter()
        .find(|r| r.part == "visio/pages/notes.xml")
        .expect("the coverage gap is repaired");
    assert_eq!(covered.rule_id, "opc-content-type-missing");
    assert!(
        covered.message.contains("application/octet-stream"),
        "no XML type is guessed for a part nothing links: {covered:?}"
    );
    let remaining = validate_bytes(&fixed);
    assert!(
        !remaining
            .iter()
            .any(|d| d.part == "visio/pages/notes.xml" && d.severity == Severity::Error),
        "the kept part carries no error the repair itself invented: {remaining:?}"
    );
}

#[test]
fn a_typed_sidecar_entry_no_index_entry_selects_confers_no_role() {
    // CodeRabbit on #487: `index_roles` used to scan the sidecar by
    // relationship TYPE, so a page-typed entry NO entry of the index
    // selects — a leftover from a deleted page — typed its target page
    // XML, and an uncovered plain-text `notes.xml` was both typed
    // `page+xml` by a coverage repair and DROPPED as malformed,
    // though the opener never reads the entry. The role now comes
    // from the relationship Id each ENTRY selects (the opener's own
    // lookup): the unselected target keeps no role, while the
    // SELECTED uncovered `sheet.dat` page still drops in the same
    // pass (round 8).
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
</Types>"#;
    // rId1 is the id PAGES opens its page with (→ sheet.dat); rId2
    // carries the page Type but no entry names it (→ notes.xml).
    let pages_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="sheet.dat"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="notes.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), pages_rels.into()),
        (
            "visio/pages/sheet.dat".into(),
            MALFORMED_PAGE1.as_bytes().to_vec(),
        ),
        (
            "visio/pages/notes.xml".into(),
            b"plain text, not markup".to_vec(),
        ),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        !diags
            .iter()
            .any(|d| d.rule_id == "xml-malformed" && d.part == "visio/pages/notes.xml"),
        "an unselected sidecar entry vouches for nothing: {diags:?}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/sheet.dat"),
        "the SELECTED uncovered page still drops: {applied:?}"
    );
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/notes.xml"),
        "the plain-text part is never dropped: {applied:?}"
    );
    let covered = applied
        .iter()
        .find(|r| r.part == "visio/pages/notes.xml")
        .expect("the coverage gap is repaired");
    assert_eq!(covered.rule_id, "opc-content-type-missing");
    assert!(
        covered.message.contains("application/octet-stream"),
        "no page type for an unselected target: {covered:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/notes.xml"),
        "plain text, not markup",
        "the part keeps its bytes"
    );
    let doc = vsdx::parse::parse_bytes(&fixed)
        .unwrap_or_else(|e| panic!("the repaired package opens: {e:#}"));
    assert_eq!(doc.pages.len(), 1, "the emptied page survives");
}

#[test]
fn a_secondary_main_parts_pages_index_keeps_the_plural_type() {
    // CodeRabbit on #487: with a contested first candidate and a
    // later definite main part, `index_parts` protects the secondary
    // part's pages index through `also_structural` — but the coverage
    // sniff never consulted that set, so an UNCOVERED secondary index
    // got `application/octet-stream` where the deleted `.xml` name
    // branch had said `pages+xml`. The secondary main part's /pages
    // relationship establishes the role; the coverage repair now
    // types it with the primary index's plural type. And the
    // secondary index's OWN entry selects contents the same way the
    // primary's does (round 2 on the same finding): an uncovered
    // `page1.xml` it selects carries the page role — the opener can
    // stop at the secondary main and follow the page relationship.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/A.XML" ContentType="application/xml"/>
<Override PartName="/visio/a.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/b.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
</Types>"#;
    let b_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/alt.xml"/>
</Relationships>"#;
    let alt_index = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;
    let alt_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), LINK_ONLY_ROOT_RELS.into()),
        ("visio/A.xml".into(), DOCUMENT.into()),
        ("visio/b.xml".into(), DOCUMENT.into()),
        ("visio/_rels/b.xml.rels".into(), b_rels.into()),
        // Uncovered: nothing in the manifest names them.
        ("visio/pages/alt.xml".into(), alt_index.into()),
        ("visio/pages/_rels/alt.xml.rels".into(), alt_rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    let covered = applied
        .iter()
        .find(|r| r.part == "visio/pages/alt.xml")
        .expect("the uncovered secondary index is covered");
    assert_eq!(covered.rule_id, "opc-content-type-missing");
    assert!(
        covered
            .message
            .contains("application/vnd.ms-visio.pages+xml"),
        "the secondary index keeps the plural pages type: {covered:?}"
    );
    let page = applied
        .iter()
        .find(|r| r.part == "visio/pages/page1.xml")
        .expect("the page the secondary index selects is covered");
    assert_eq!(page.rule_id, "opc-content-type-missing");
    assert!(
        page.message.contains("application/vnd.ms-visio.page+xml"),
        "the secondary index's entry carries the page role: {page:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/page1.xml"),
        PAGE1,
        "the page keeps its bytes"
    );
}

#[test]
fn a_shared_id_chain_never_surfaces_a_malformed_shadowed_page() {
    // CodeRabbit on #487: two sidecar entries can share one Id, and
    // the page loader opens the FIRST match. Repair's prune removes
    // entries one at a time, so pruning the first (its target absent
    // from the package) PROMOTED the next same-Id entry — a
    // malformed part the drop scan had left untyped (not the first
    // match, no role) — to the loader's pick, and the repaired
    // package still failed to open. Every PRESENT target of a
    // selected Id now carries the role: a malformed page anywhere in
    // the chain drops, and the post-prune first match is a healthy
    // page or nothing. Payloads of ids no entry selects still keep
    // no role (rId2 → notes.xml is kept whatever happens to rId1).
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
</Types>"#;
    let page_ty = "http://schemas.microsoft.com/visio/2010/relationships/page";
    /// One shared-Id chain shape: the two rId1 entries, the parts the
    /// package stores beside them, and the shape count the repaired
    /// page opens with.
    struct Chain<'a> {
        rels: String,
        extra: Vec<(&'a str, Vec<u8>)>,
        expect_shapes: usize,
    }
    let variants = vec![
        Chain {
            // The chain's first target is ABSENT: its prune promotes
            // the shadowed malformed page to the loader's pick — it
            // drops with the chain rule, and the page opens EMPTY.
            rels: format!(
                r#"<Relationship Id="rId1" Type="{page_ty}" Target="gone.xml"/>
<Relationship Id="rId1" Type="{page_ty}" Target="shadow.xml"/>"#
            ),
            extra: vec![(
                "visio/pages/shadow.xml",
                MALFORMED_PAGE1.as_bytes().to_vec(),
            )],
            expect_shapes: 0,
        },
        Chain {
            // The chain's first target IS the malformed page; the
            // healthy page behind it survives as the loader's pick.
            rels: format!(
                r#"<Relationship Id="rId1" Type="{page_ty}" Target="shadow.xml"/>
<Relationship Id="rId1" Type="{page_ty}" Target="page1.xml"/>"#
            ),
            extra: vec![
                (
                    "visio/pages/shadow.xml",
                    MALFORMED_PAGE1.as_bytes().to_vec(),
                ),
                ("visio/pages/page1.xml", PAGE1.as_bytes().to_vec()),
            ],
            expect_shapes: 1,
        },
    ];
    for v in variants {
        let pages_rels = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
{}
<Relationship Id="rId2" Type="{page_ty}" Target="notes.xml"/>
</Relationships>"#,
            v.rels
        );
        let mut parts: Vec<(String, Vec<u8>)> = vec![
            ("[Content_Types].xml".into(), ct.into()),
            ("_rels/.rels".into(), ROOT_RELS.into()),
            ("visio/document.xml".into(), DOCUMENT.into()),
            ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            (
                "visio/pages/_rels/pages.xml.rels".into(),
                pages_rels.into_bytes(),
            ),
            (
                "visio/pages/notes.xml".into(),
                b"plain text, not markup".to_vec(),
            ),
        ];
        parts.extend(v.extra.into_iter().map(|(n, b)| (n.to_string(), b)));
        let bytes = build_pkg(parts);
        let (fixed, applied) = repair_package(&bytes);
        assert!(
            applied
                .iter()
                .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/shadow.xml"),
            "the malformed page in the selected chain drops: {applied:?}"
        );
        assert!(
            !applied
                .iter()
                .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/notes.xml"),
            "an unselected payload is never dropped: {applied:?}"
        );
        assert_eq!(
            extract_part(&fixed, "visio/pages/notes.xml"),
            "plain text, not markup",
            "the unselected payload keeps its bytes"
        );
        let doc = vsdx::parse::parse_bytes(&fixed)
            .unwrap_or_else(|e| panic!("the repaired package opens: {e:#}"));
        assert_eq!(doc.pages.len(), 1, "the page survives");
        assert_eq!(
            doc.pages[0].shapes.len(),
            v.expect_shapes,
            "the post-prune first match is a healthy page or nothing"
        );
    }
}

#[test]
fn a_contested_override_pair_keeps_the_part_and_reports_the_dispute() {
    // `PAYLOAD.xml` is declared twice, in case variants that disagree
    // (one says binary, one XML), and neither spelling matches the
    // stored name exactly. `override_type_for` yields nothing for the
    // group — which the membership lookup used to treat as an absent
    // Override, consulting the `.xml` name — one declaration's word
    // that the part is BINARY notwithstanding — so a plain-text
    // payload was droppable. The DISPUTE is the report; the part
    // survives it, and repair takes no side.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="/visio/pages/payload.xml" ContentType="application/octet-stream"/>
<Override PartName="/visio/pages/Payload.xml" ContentType="application/xml"/>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        (
            "visio/pages/PAYLOAD.xml".into(),
            b"plain text, not markup".to_vec(),
        ),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(
        diags
            .iter()
            .any(|d| d.rule_id == "opc-content-type-contested"
                && d.part == "visio/pages/PAYLOAD.xml"
                && d.message.contains("application/octet-stream")
                && d.message.contains("application/xml")),
        "the dispute itself is reported: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d.rule_id == "xml-malformed" && d.part == "visio/pages/PAYLOAD.xml"),
        "a disputed declaration is not evidence of an XML role: {diags:?}"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied.iter().all(|r| r.part != "visio/pages/PAYLOAD.xml"),
        "repair takes no side in the dispute: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "visio/pages/PAYLOAD.xml"),
        "plain text, not markup",
        "the part survives the dispute"
    );
    assert!(
        validate_bytes(&fixed)
            .iter()
            .any(|d| d.rule_id == "opc-content-type-contested"),
        "the disagreement stays reported after repair"
    );
}

#[test]
fn agreeing_case_variant_overrides_type_their_part() {
    // Two declarations fold to one part name and AGREE (CodeRabbit on
    // #487) — the group speaks with one voice, whatever spellings it
    // carries and whatever case the media type itself sits in, so a
    // malformed payload is reported and dropped. Only a DISAGREEING
    // group is contested; agreement used to leave the part untyped
    // and its malformed payload escaped the scan.
    let bytes = pkg_bytes_with_payload_overrides(
        "visio/pages/PAYLOAD.DAT",
        &[
            ("/visio/pages/Payload.dat", "application/xml"),
            ("/visio/pages/payload.dat", "Application/XML"),
        ],
    );
    assert_eq!(
        rules(&validate_bytes(&bytes)),
        ["xml-malformed"],
        "the agreeing group types the part: no dispute, no gap"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "visio/pages/PAYLOAD.DAT"),
        "got: {applied:?}"
    );
    assert!(
        zip_names(&fixed)
            .iter()
            .all(|n| !n.eq_ignore_ascii_case("visio/pages/PAYLOAD.DAT")),
        "the part is gone"
    );
    assert!(validate_bytes(&fixed).is_empty(), "the repair is complete");
}

#[test]
fn an_uncovered_malformed_core_properties_part_drops_in_one_pass() {
    // The package rels NAME the core-properties part — a relationship
    // the opener follows — so the role vouches for the XML drop the
    // way an index link does (CodeRabbit on #487): an uncovered
    // MALFORMED one drops in the same pass. Without the role here the
    // coverage repair typed it core-properties+xml, validation
    // reported the part the repair kept, and a SECOND repair deleted
    // the unchanged part on the type the first pass invented.
    let root_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), root_rels.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        // Uncovered (no core override) and malformed — unclosed.
        ("docProps/core.xml".into(), b"<cp:coreProperties>".to_vec()),
    ]);
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        applied
            .iter()
            .any(|r| r.rule_id == "xml-malformed" && r.part == "docProps/core.xml"),
        "the malformed core part drops on its relationship's word: {applied:?}"
    );
    assert!(
        !applied
            .iter()
            .any(|r| r.part == "docProps/core.xml" && r.rule_id != "xml-malformed"),
        "no coverage is assigned to a part the same pass drops: {applied:?}"
    );
    let remaining = validate_bytes(&fixed);
    assert!(
        remaining.iter().all(|d| d.severity != Severity::Error),
        "one repair opens: {remaining:?}"
    );
    let doc = vsdx::parse::parse_bytes(&fixed)
        .unwrap_or_else(|e| panic!("the repaired package opens: {e:#}"));
    assert_eq!(doc.pages.len(), 1, "the drawing survives without it");
}

// -- an index entry naming an EXTERNAL relationship ------------------------

#[test]
fn a_page_entry_naming_an_external_relationship_warns() {
    // An EXTERNAL relationship is complete — Id, Type and Target all
    // present — so it used to count as defined. The pages read skips
    // external entries (round 10), so the entry opens EMPTY and must
    // warn; the complete INTERNAL entry beside it still defines its
    // id.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="https://example.invalid/page.xml" TargetMode="External"/>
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
<Page ID='1' NameU='Page-2' Name='Page-2'><Rel r:id='rId2'/></Page>
</Pages>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), pages.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let diags = validate_bytes(&bytes);
    assert_eq!(
        rules(&diags),
        ["opc-index-rel-unresolved"],
        "got: {diags:?}"
    );
    assert_eq!(diags[0].severity, Severity::Warning);
    assert!(
        diags[0].message.contains("rId2"),
        "the warning names the external id: {:?}",
        diags[0].message
    );
    // The opener agrees: rId1 still resolves its part, the external
    // page records no part and opens empty.
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages.len(), 2);
    assert_eq!(doc.pages[0].part, "visio/pages/page1.xml");
    assert!(!doc.pages[0].shapes.is_empty(), "rId1 defines its page");
    assert_eq!(doc.pages[1].part, "", "the opener drops the entry");
    assert!(
        doc.pages[1].shapes.is_empty(),
        "the external page opens empty"
    );
    // Not repairable — nothing is applied.
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "got: {applied:?}");
    assert_eq!(fixed, bytes);
}

#[test]
fn a_master_entry_naming_an_external_relationship_warns() {
    // The masters read skips external entries outright (round 9), so
    // a master whose r:id names one opens with no shapes — the same
    // warning as an undefined id.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Master box' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="https://example.invalid/master.xml" TargetMode="External"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/masters/masters.xml".into(), masters.into()),
        (
            "visio/masters/_rels/masters.xml.rels".into(),
            masters_rels.into(),
        ),
    ]);
    let diags = validate_bytes(&bytes);
    assert_eq!(
        rules(&diags),
        ["opc-index-rel-unresolved"],
        "got: {diags:?}"
    );
    assert_eq!(diags[0].part, "visio/masters/masters.xml");
    // The opener agrees: the master opens with no part and no shapes.
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.masters.len(), 1);
    assert_eq!(
        doc.masters[0].part, "",
        "the external entry resolves nothing"
    );
    assert!(doc.masters[0].shapes.is_empty());
    // Not repairable — nothing is applied.
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "got: {applied:?}");
    assert_eq!(fixed, bytes);
}

// -- an external relationship is not a part link ------------------------------
//
// The page and master reconciles drew their removal candidates from
// EVERY source relationship's resolved target, externals included — a
// URL, or a relative reference to something OUTSIDE the package, pushed
// through the part-path resolver as though it named a part. Three
// consequences, one root: a save pruned every external relationship from
// the index's sidecar; an external whose target text merely RESEMBLED a
// package path deleted the real part of that name with its Override;
// and an external sharing a removed page's path left with it. Removal
// candidates are now the INTERNAL page/master links alone.

/// The pages index with a second entry selecting `rId2`.
const PAGES_TWO: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
<Page ID='1' NameU='Page-2' Name='Page-2'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId2'/>
</Page>
</Pages>"#;

/// A healthy master contents part: the master analog of `PAGE1`.
const MASTER1_CONTENTS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
</Shape>
</Shapes>
</MasterContents>"#;

#[test]
fn external_relationships_survive_a_save_whatever_their_target_looks_like() {
    // Three externals on the pages sidecar: a page link the index still
    // selects (that page opens empty and keeps its honest warning), a
    // hyperlink, and a page link whose target text names a real part the
    // index does not reference.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="https://example.invalid/page.xml" TargetMode="External"/>
<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/help" TargetMode="External"/>
<Relationship Id="rId9" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="../pages/extra.xml" TargetMode="External"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/pages/extra.xml" ContentType="application/vnd.ms-visio.page+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES_TWO.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/extra.xml".into(), PAGE1.into()),
    ]);
    let saved = save_doc(&vsdx::parse::parse_bytes(&bytes).unwrap());
    assert_eq!(
        extract_part(&saved, "visio/pages/_rels/pages.xml.rels"),
        rels,
        "the sidecar keeps every external entry, byte for byte"
    );
    assert_eq!(
        extract_part(&saved, "visio/pages/extra.xml"),
        PAGE1,
        "a part an external target merely names is no removal"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/pages/extra.xml").as_deref(),
        Some("application/vnd.ms-visio.page+xml"),
        "its Override stays declared"
    );
    assert_eq!(
        rules(&validate_bytes(&saved)),
        rules(&validate_bytes(&bytes)),
        "the save adds no defect and hides none: {:?}",
        validate_bytes(&saved)
    );
}

#[test]
fn a_pages_relationship_of_another_type_owns_no_page_content() {
    // An INTERNAL relationship of another type on the pages sidecar — a
    // hyperlink to a part of the package here — names a real part that
    // is no page. It used to be a removal candidate like any external:
    // the part went with its Override and the entry was pruned. Only a
    // page link owns a page part.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="../media/image1.png"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/media/image1.png" ContentType="image/png"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        (
            "visio/media/image1.png".into(),
            b"\x89PNG\r\n\x1a\n".to_vec(),
        ),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(diags.is_empty(), "the fixture is healthy: {diags:?}");
    let saved = save_doc(&vsdx::parse::parse_bytes(&bytes).unwrap());
    assert_eq!(
        extract_part(&saved, "visio/pages/_rels/pages.xml.rels"),
        rels,
        "the sidecar keeps the entry, byte for byte"
    );
    assert_eq!(
        extract_part_bytes(&saved, "visio/media/image1.png"),
        b"\x89PNG\r\n\x1a\n",
        "the part it names is no removal"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "its Override stays declared"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

#[test]
fn an_external_relationship_outlives_the_page_whose_path_its_target_shares() {
    // Page 2 leaves the model: its part goes and its relationship is
    // pruned. The external entry beside it, whose target text resolves
    // to that same path, is another relationship entirely and stays.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page2.xml"/>
<Relationship Id="rId8" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="../pages/page2.xml" TargetMode="External"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/pages/page2.xml" ContentType="application/vnd.ms-visio.page+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES_TWO.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/page2.xml".into(), PAGE1.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages.len(), 2);
    doc.pages.remove(1);
    let saved = save_doc(&doc);
    assert!(
        !zip_names(&saved)
            .iter()
            .any(|n| n == "visio/pages/page2.xml"),
        "the removed page's part is gone: {:?}",
        zip_names(&saved)
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/pages/pages.xml");
    assert!(
        entries
            .iter()
            .any(|(id, _, _, external)| id == "rId8" && *external),
        "the external entry stays: {entries:?}"
    );
    assert!(
        !entries.iter().any(|(id, ..)| id == "rId2"),
        "the removed page's relationship is pruned: {entries:?}"
    );
    assert_eq!(
        pkg.content_type_of("visio/pages/page2.xml").as_deref(),
        None,
        "its Override leaves with the part"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 1);
}

#[test]
fn an_external_master_relationship_survives_a_save() {
    // The masters reconcile had the same shape: the one internal link
    // kept, the external dropped from the rebuilt sidecar.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Master box' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
<Relationship Id="rId8" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="https://example.invalid/master.xml" TargetMode="External"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/><Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/masters/masters.xml".into(), masters.into()),
        (
            "visio/masters/_rels/masters.xml.rels".into(),
            masters_rels.into(),
        ),
        ("visio/masters/master1.xml".into(), MASTER1_CONTENTS.into()),
    ]);
    let diags = validate_bytes(&bytes);
    assert!(diags.is_empty(), "the fixture is healthy: {diags:?}");
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.masters.len(), 1);
    assert_eq!(doc.masters[0].part, "visio/masters/master1.xml");
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "visio/masters/_rels/masters.xml.rels"),
        masters_rels,
        "the sidecar keeps the external entry, byte for byte"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

// -- an external relationship is not a binding ---------------------------------
//
// The binding direction of the same root (#488, after #482 stopped
// the reconciles from DELETING external entries): the reconciles'
// target lookups — the "already added" test and the rebind search
// with its binding-exists skip — and the document link-existence
// checks all counted an EXTERNAL entry as an internal one. An
// external entry whose target text names a page or master part was
// REBOUND to the added entry's index rId (its Id changed, its
// TargetMode kept), so the part gained no internal relationship and
// reopened EMPTY; a matching target made a new part look already
// bound, so its relationship was never appended; and a document
// sidecar whose only `/windows` or `/masters` relationship is
// external stood in for the link, leaving the part written but
// unlinked. Internal entries alone are bindings.

#[test]
fn an_external_entry_is_not_rebound_to_an_added_page() {
    // rId8 is an external page link whose target text names the very
    // part a page is added at. The reconcile used to find it by that
    // text and REBIND it to the page's index rId — the external entry
    // came out with a changed Id and the page with NO internal
    // relationship, reopening empty.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId8" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page2.xml" TargetMode="External"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages.len(), 1, "the external entry binds no page");
    push_added_page(&mut doc, "visio/pages/page2.xml", None);
    let saved = save_doc(&doc);
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 2);
    assert_eq!(
        reopened.pages[1].part, "visio/pages/page2.xml",
        "the added page is bound to its part"
    );
    assert_eq!(
        reopened.pages[1].shapes.len(),
        1,
        "and reopens with its contents"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/pages/pages.xml");
    assert!(
        entries
            .iter()
            .any(|(id, _, target, external)| id == "rId8" && *external && target == "page2.xml"),
        "the external entry keeps its Id and TargetMode: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|(_, _, target, external)| !*external && target == "visio/pages/page2.xml"),
        "the page gains an internal relationship of its own: {entries:?}"
    );
    let diags = validate_bytes(&saved);
    assert!(
        diags.iter().all(|d| d.severity != Severity::Error),
        "the saved package carries no error: {diags:?}"
    );
}

#[test]
fn an_external_entry_is_not_rebound_to_an_added_master() {
    // The masters reconcile had the same shape: rId8, an external
    // master link naming the part an import arrives at, was rebound
    // to the import's index rId — Id changed, TargetMode kept, and
    // the imported master reopened empty.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Master box' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
<Relationship Id="rId8" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master2.xml" TargetMode="External"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/><Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/masters/masters.xml".into(), masters.into()),
        (
            "visio/masters/_rels/masters.xml.rels".into(),
            masters_rels.into(),
        ),
        ("visio/masters/master1.xml".into(), MASTER1_CONTENTS.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.masters.len(), 1, "the external entry binds no master");
    // An import the way ImportMaster leaves the model: a fresh id, a
    // part of its own, no relationship of its own.
    let mut imported = doc.masters[0].clone();
    imported.id = 8;
    imported.name_u = Some("Imported".into());
    imported
        .attrs
        .retain(|(k, _)| !(k.len() > 2 && k.ends_with(":id")));
    for (k, v) in imported.attrs.iter_mut() {
        match k.as_str() {
            "ID" => *v = "8".to_string(),
            "NameU" => *v = "Imported".to_string(),
            _ => {}
        }
    }
    imported
        .children
        .retain(|c| !matches!(c, vsdx::model::IndexChild::Rel(_)));
    imported.part = "visio/masters/master2.xml".to_string();
    doc.masters.push(imported);
    let saved = save_doc(&doc);
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.masters.len(), 2);
    let by_id = |id: i64| reopened.masters.iter().find(|m| m.id == id);
    assert_eq!(
        by_id(8).unwrap().part,
        "visio/masters/master2.xml",
        "the import is bound to its part"
    );
    assert_eq!(
        by_id(8).unwrap().shapes.len(),
        1,
        "and reopens with its contents"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/masters/masters.xml");
    assert!(
        entries
            .iter()
            .any(|(id, _, target, external)| id == "rId8" && *external && target == "master2.xml"),
        "the external entry keeps its Id and TargetMode: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|(_, _, target, external)| !*external && target == "visio/masters/master2.xml"),
        "the import gains an internal relationship of its own: {entries:?}"
    );
    let diags = validate_bytes(&saved);
    assert!(
        diags.iter().all(|d| d.severity != Severity::Error),
        "the saved package carries no error: {diags:?}"
    );
}

#[test]
fn an_added_page_whose_own_rid_an_entry_holds_gains_no_duplicate_id() {
    // The append path's complement to the rebind guards above (#488
    // review): a directly-built model can name an own r:id the
    // sidecar already holds — dc's own commands allocate past every
    // stored Id, externals included, so they never do. Honoring it
    // would carry two relationships under one id; the page keeps its
    // honest unresolved warning instead, and the external entry
    // stays untouched.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId8" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page2.xml" TargetMode="External"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_added_page(&mut doc, "visio/pages/page2.xml", Some("rId8"));
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/pages/pages.xml");
    assert_eq!(
        entries.iter().filter(|(id, ..)| id == "rId8").count(),
        1,
        "one relationship under the held id, not two: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .all(|(id, _, _, external)| id != "rId8" || *external),
        "the held id stays the external entry's alone: {entries:?}"
    );
    assert!(
        !entries
            .iter()
            .any(|(_, _, target, external)| !*external && target == "visio/pages/page2.xml"),
        "no internal relationship is appended under the held id: {entries:?}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 2);
    assert_eq!(
        reopened.pages[1].part, "",
        "the page keeps its honest unresolved state"
    );
    assert!(reopened.pages[1].shapes.is_empty());
    let diags = validate_bytes(&saved);
    assert_eq!(
        rules(&diags),
        ["opc-index-rel-unresolved"],
        "the honest warning, and nothing else: {diags:?}"
    );
}

#[test]
fn an_added_master_whose_own_rid_an_entry_holds_gains_no_duplicate_id() {
    // The masters append, same as the pages one (#488 review): an
    // import a directly-built model names rId8 — the id the external
    // entry holds — keeps its honest unresolved warning instead of a
    // second relationship under the id.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Master box' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
<Relationship Id="rId8" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master2.xml" TargetMode="External"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/><Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/masters/masters.xml".into(), masters.into()),
        (
            "visio/masters/_rels/masters.xml.rels".into(),
            masters_rels.into(),
        ),
        ("visio/masters/master1.xml".into(), MASTER1_CONTENTS.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    // The import, named rId8 — the id the external entry holds.
    let mut imported = doc.masters[0].clone();
    imported.id = 8;
    imported.name_u = Some("Imported".into());
    imported
        .attrs
        .retain(|(k, _)| !(k.len() > 2 && k.ends_with(":id")));
    for (k, v) in imported.attrs.iter_mut() {
        match k.as_str() {
            "ID" => *v = "8".to_string(),
            "NameU" => *v = "Imported".to_string(),
            _ => {}
        }
    }
    imported
        .children
        .retain(|c| !matches!(c, vsdx::model::IndexChild::Rel(_)));
    imported.attrs.push(("r:id".into(), "rId8".into()));
    imported.part = "visio/masters/master2.xml".to_string();
    doc.masters.push(imported);
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/masters/masters.xml");
    assert_eq!(
        entries.iter().filter(|(id, ..)| id == "rId8").count(),
        1,
        "one relationship under the held id, not two: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .all(|(id, _, _, external)| id != "rId8" || *external),
        "the held id stays the external entry's alone: {entries:?}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.masters.len(), 2);
    let by_id = |id: i64| reopened.masters.iter().find(|m| m.id == id);
    assert_eq!(
        by_id(8).unwrap().part,
        "",
        "the import keeps its honest unresolved state"
    );
    assert!(by_id(8).unwrap().shapes.is_empty());
    let diags = validate_bytes(&saved);
    assert_eq!(
        rules(&diags),
        ["opc-index-rel-unresolved"],
        "the honest warning, and nothing else: {diags:?}"
    );
}

#[test]
fn an_external_windows_relationship_stands_in_for_no_link() {
    // The document sidecar's only windows relationship is external:
    // the part was written anyway — with no internal link beside the
    // external entry, and the opener ignores an external entry, so
    // the part opened unbound. The link is appended past it now.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/windows" Target="windows.xml" TargetMode="External"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    assert!(
        zip_names(&saved).iter().any(|n| n == "visio/windows.xml"),
        "the windows part is written"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/document.xml");
    assert!(
        entries
            .iter()
            .any(|(id, _, target, external)| id == "rId2" && *external && target == "windows.xml"),
        "the external entry keeps its Id and TargetMode: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|(_, _, target, external)| !*external && target == "visio/windows.xml"),
        "the part is linked by an internal relationship: {entries:?}"
    );
    assert_eq!(
        pkg.content_type_of("visio/windows.xml").as_deref(),
        Some("application/vnd.ms-visio.windows+xml"),
        "and declared"
    );

    // A sidecar that already carries the internal link is left alone:
    // the part and its declaration are still written (the fixture
    // ships neither), but no second link is appended.
    let doc_rels = doc_rels.replace(
        "</Relationships>",
        r#"<Relationship Id="rId3" Type="http://schemas.microsoft.com/visio/2010/relationships/windows" Target="windows.xml"/></Relationships>"#,
    );
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        (
            "visio/_rels/document.xml.rels".into(),
            doc_rels.clone().into(),
        ),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "visio/_rels/document.xml.rels"),
        doc_rels,
        "the sidecar is left alone"
    );
    assert!(
        zip_names(&saved).iter().any(|n| n == "visio/windows.xml"),
        "the windows part is still written"
    );
}

#[test]
fn an_external_masters_relationship_stands_in_for_no_link() {
    // The package ships without a masters part; the document
    // sidecar's only masters relationship is external. A master
    // imported afterwards synthesizes the index — which was written
    // with no internal document link beside the external entry, so
    // the reopened document saw no masters part at all.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml" TargetMode="External"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert!(
        doc.masters_part.is_none(),
        "the external entry stands in for no masters part"
    );
    // An import the way ImportMaster leaves the model: fresh id, its
    // own part, no relationship of its own.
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
    let saved = save_doc(&doc);
    assert!(
        zip_names(&saved)
            .iter()
            .any(|n| n == "visio/masters/masters.xml"),
        "the masters index is synthesized"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/document.xml");
    assert!(
        entries.iter().any(|(id, _, target, external)| id == "rId2"
            && *external
            && target == "masters/masters.xml"),
        "the external entry keeps its Id and TargetMode: {entries:?}"
    );
    assert!(
        entries
            .iter()
            .any(|(_, _, target, external)| !*external && target == "visio/masters/masters.xml"),
        "the index is linked by an internal relationship: {entries:?}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.masters.len(), 1);
    assert_eq!(
        reopened.masters[0].part, "visio/masters/master1.xml",
        "the import is bound to its part"
    );
    assert_eq!(reopened.masters[0].shapes.len(), 1, "contents bound");
}

// -- id allocation past a hostile sidecar --------------------------------------
//
// The rels appends drew their new id as `1 + max` over the stored
// ones (#488 review): a sidecar naming `rId4294967295` — u32::MAX —
// overflowed the increment, a PANIC in debug builds and a wrapped
// `rId0` (a duplicate waiting) in release ones. The allocation is
// checked now and falls back to the first hole among the stored ids.

/// The document sidecar of the family's fixtures plus one entry at
/// `rId4294967295` — u32::MAX, the id that exhausts the space.
fn doc_rels_with_last_rid() -> String {
    DOC_RELS.replace(
        "</Relationships>",
        r#"<Relationship Id="rId4294967295" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/help" TargetMode="External"/></Relationships>"#,
    )
}

#[test]
fn a_sidecar_naming_the_last_rid_still_links_a_synthesized_masters_index() {
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        (
            "visio/_rels/document.xml.rels".into(),
            doc_rels_with_last_rid().into(),
        ),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert!(doc.masters_part.is_none());
    // An import the way ImportMaster leaves the model, as in the
    // synthesis test above.
    doc.masters.push(vsdx::model::Master {
        id: 1,
        name_u: Some("Imported".into()),
        attrs: vec![
            ("ID".into(), "1".into()),
            ("NameU".into(), "Imported".into()),
            ("BaseID".into(), "{LAST-RID-1}".into()),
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
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/document.xml");
    let mut ids: Vec<&str> = entries.iter().map(|(id, ..)| id.as_str()).collect();
    let total = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), total, "no id is emitted twice: {entries:?}");
    assert!(
        entries.iter().any(|(id, _, target, external)| id == "rId2"
            && !*external
            && target == "visio/masters/masters.xml"),
        "the link takes the first hole past rId1: {entries:?}"
    );
    assert!(
        entries.iter().any(|(id, ..)| id == "rId4294967295"),
        "the exhausting entry stays: {entries:?}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.masters.len(), 1);
    assert_eq!(reopened.masters[0].shapes.len(), 1, "contents bound");
}

#[test]
fn a_sidecar_naming_the_last_rid_still_links_the_windows_part() {
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        (
            "visio/_rels/document.xml.rels".into(),
            doc_rels_with_last_rid().into(),
        ),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    assert!(
        zip_names(&saved).iter().any(|n| n == "visio/windows.xml"),
        "the windows part is written"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/document.xml");
    let mut ids: Vec<&str> = entries.iter().map(|(id, ..)| id.as_str()).collect();
    let total = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), total, "no id is emitted twice: {entries:?}");
    assert!(
        entries.iter().any(|(id, _, target, external)| id == "rId2"
            && !*external
            && target == "visio/windows.xml"),
        "the link takes the first hole past rId1: {entries:?}"
    );
    assert!(
        entries.iter().any(|(id, ..)| id == "rId4294967295"),
        "the exhausting entry stays: {entries:?}"
    );
    assert_eq!(
        pkg.content_type_of("visio/windows.xml").as_deref(),
        Some("application/vnd.ms-visio.windows+xml"),
        "and the part is declared"
    );
}

// -- the same overflow on the index serializer path ----------------------------
//
// The two tests above cover the rels APPEND paths (#488). The index
// rId helpers had the same shape one level up (#536): `index_rids`
// walked `1 + max` past a numeric floor while synthesizing for an
// own-less index entry, so a sidecar naming `rId4294967295` overflowed
// — a debug panic mid-save, a wrapped `rId0` re-walking the stored
// numbering (a misbinding waiting) in release ones. The allocator is
// now `next_free_rid` over the sidecar's entry ids: checked, first
// hole on exhaustion, and normal-regime output unchanged.

/// The standard pages sidecar plus one entry at `rId4294967295` —
/// u32::MAX, the id that exhausts the space — on an EXTERNAL entry
/// (TargetMode reserves nothing in the opener's walk, but the floor
/// counted it and the rebuild keeps the entry).
fn pages_rels_with_last_rid() -> String {
    pages_rels(false).replace(
        "</Relationships>",
        r#"<Relationship Id="rId4294967295" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/p2" TargetMode="External"/></Relationships>"#,
    )
}

/// The standard pages index plus a second, own-less entry — no `<Rel>`
/// child, so parse keeps `part == ""` and a plain save still runs the
/// synthesis for it.
const PAGES_OWNESS_LESS: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
<Page ID='1' NameU='Loose'/>
</Pages>"#;

#[test]
fn a_pages_sidecar_naming_the_last_rid_leaves_an_ownless_entry_honest() {
    // The pages sidecar binds rId1 and carries rId4294967295 —
    // u32::MAX — on an external entry, and the index holds an own-less
    // second entry: `page_index_rids` must synthesize for it without
    // overflow. The part-less entry still gets no synthesized binding
    // on the retained path (it stays exactly as parsed — the honest
    // unresolved arm of the round-trip).
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES_OWNESS_LESS.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels_with_last_rid().into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages.len(), 2);
    assert!(
        doc.pages[1].part.is_empty(),
        "the own-less entry binds nothing at parse"
    );
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/pages/pages.xml");
    let mut ids: Vec<&str> = entries.iter().map(|(id, ..)| id.as_str()).collect();
    let total = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), total, "no id is emitted twice: {entries:?}");
    assert!(
        entries.iter().any(|(id, ..)| id == "rId4294967295"),
        "the exhausting entry stays: {entries:?}"
    );
    let idx = extract_part(&saved, "visio/pages/pages.xml");
    assert_eq!(
        idx.matches("<Rel").count(),
        1,
        "the part-less entry gets no synthesized binding: {idx}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages.len(), 2);
    assert!(
        reopened.pages[1].part.is_empty(),
        "the own-less entry stays honestly unresolved"
    );
}

#[test]
fn a_masters_sidecar_naming_the_last_rid_binds_an_added_ownless_master() {
    // The masters analog with the bound arm: the sidecar binds rId1
    // and carries rId4294967295 on an external entry, and an own-less
    // master import forces synthesis in BOTH the index serializer and
    // the reconcile — under ONE id, the first hole past rId1, so the
    // import opens bound and nothing wraps to rId0.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Master box' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
<Relationship Id="rId4294967295" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/m" TargetMode="External"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/><Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/masters/masters.xml".into(), masters.into()),
        (
            "visio/masters/_rels/masters.xml.rels".into(),
            masters_rels.into(),
        ),
        ("visio/masters/master1.xml".into(), MASTER1_CONTENTS.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    // An import the way ImportMaster leaves the model: an index entry
    // with no `*:id` attribute and no `<Rel>` child, but a part of its
    // own — the shape that forces a synthesized binding.
    doc.masters.push(vsdx::model::Master {
        id: 2,
        name_u: Some("Imported".into()),
        attrs: vec![
            ("ID".into(), "2".into()),
            ("NameU".into(), "Imported".into()),
            ("BaseID".into(), "{LAST-RID-2}".into()),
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
        part: "visio/masters/master2.xml".into(),
        ..vsdx::model::Master::default()
    });
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    let entries = pkg.relationships("visio/masters/masters.xml");
    let mut ids: Vec<&str> = entries.iter().map(|(id, ..)| id.as_str()).collect();
    let total = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), total, "no id is emitted twice: {entries:?}");
    assert!(
        entries.iter().any(|(id, ..)| id == "rId4294967295"),
        "the exhausting entry stays: {entries:?}"
    );
    assert!(
        entries.iter().any(|(id, _, target, external)| id == "rId2"
            && !*external
            && target == "visio/masters/master2.xml"),
        "the import takes the first hole past rId1: {entries:?}"
    );
    let idx = extract_part(&saved, "visio/masters/masters.xml");
    assert!(
        idx.contains("rId2"),
        "the index names the same id the sidecar does: {idx}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.masters.len(), 2);
    assert_eq!(reopened.masters[1].part, "visio/masters/master2.xml");
    assert_eq!(reopened.masters[1].shapes.len(), 1, "contents bound");
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

// -- an incomplete relationship is never rebuilt -------------------------------
//
// The opener reads an entry whose Id, Type and Target are all PRESENT
// and drops one with an attribute absent. The writer's rels reader
// flattened the two, so a rebuild re-emitted an entry the opener had
// refused — with a synthesized attribute the source never carried, which
// made the opener ACCEPT it after the save — under an id the floor had
// not reserved. A rebuild now omits what the opener does not read, and
// the index serializer and the rels reconciliation draw their floor
// from one function: the opener's own list.

/// A page the model added on top of a parsed document: a copy of the
/// first with a part of its own, a fresh index ID and name, and the rId
/// the caller names — `dc`'s add-page gives the page its own `<Rel
/// r:id>`; `None` is the in-code-built page that takes a synthesized one.
fn push_added_page(doc: &mut vsdx::model::Document, part: &str, own_rid: Option<&str>) {
    let mut page = doc.pages[0].clone();
    page.id = 1;
    page.name = "Page-2".to_string();
    page.part = part.to_string();
    page.children
        .retain(|c| !matches!(c, vsdx::model::IndexChild::Rel(_)));
    page.attrs
        .retain(|(k, _)| !(k.len() > 2 && k.ends_with(":id")));
    for (k, v) in page.attrs.iter_mut() {
        match k.as_str() {
            "ID" => *v = "1".to_string(),
            "NameU" | "Name" => *v = "Page-2".to_string(),
            _ => {}
        }
    }
    if let Some(rid) = own_rid {
        page.children.push(vsdx::model::IndexChild::Rel(vec![(
            "r:id".to_string(),
            rid.to_string(),
        )]));
    }
    doc.pages.push(page);
}

// -- two model entries on one folded name ------------------------------------
// OPC part names compare ASCII-case-insensitively: a page stored as
// `PAGE1.XML` holds the name a later `page1.xml` claims. Both resolved
// to the one stored part, so the reconcile took the second for a
// rewrite of the first — it grew no relationship of its own — and the
// rewrite loop's bytes for it replaced the stored page's. The entry
// that is stored under the name keeps it; a second claimant is given a
// part of its own, whichever comes first in the model.

#[test]
fn two_pages_on_one_folded_name_keep_parts_of_their_own() {
    for newcomer_first in [false, true] {
        let rels = pages_rels(false).replace(r#"Target="page1.xml""#, r#"Target="PAGE1.XML""#);
        let ct = content_types(false).replace("/visio/pages/page1.xml", "/visio/pages/PAGE1.XML");
        let bytes = build_pkg(vec![
            ("[Content_Types].xml".into(), ct.into_bytes()),
            ("_rels/.rels".into(), ROOT_RELS.into()),
            ("visio/document.xml".into(), DOCUMENT.into()),
            ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            ("visio/pages/_rels/pages.xml.rels".into(), rels.into_bytes()),
            ("visio/pages/PAGE1.XML".into(), PAGE1.into()),
        ]);
        assert!(validate_bytes(&bytes).is_empty(), "the fixture is healthy");
        let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
        assert_eq!(doc.pages[0].part, "visio/pages/PAGE1.XML");
        // The newcomer carries the name the old allocator gave it — the
        // same OPC name — and a shape the stored page lacks.
        push_added_page(&mut doc, "visio/pages/page1.xml", Some("rId2"));
        let mut extra = doc.pages[1].shapes[0].clone();
        extra.id = 99;
        for (k, v) in extra.attrs.iter_mut() {
            if k == "ID" {
                *v = "99".to_string();
            }
        }
        doc.pages[1].shapes.push(extra);
        if newcomer_first {
            doc.pages.swap(0, 1);
        }
        let saved = save_doc(&doc);
        let reopened = vsdx::parse::parse_bytes(&saved)
            .unwrap_or_else(|e| panic!("newcomer first {newcomer_first}: {e:#}"));
        assert_eq!(reopened.pages.len(), 2, "newcomer first {newcomer_first}");
        for page in &reopened.pages {
            if page.name == "Page-1" {
                assert_eq!(
                    page.part, "visio/pages/PAGE1.XML",
                    "the stored page keeps its part"
                );
                assert_eq!(page.shapes.len(), 1, "and its own contents");
            } else {
                assert_eq!(
                    page.part, "visio/pages/page2.xml",
                    "the newcomer gets a part of its own"
                );
                assert_eq!(page.shapes.len(), 2, "and keeps its contents");
            }
        }
        let diags = validate_bytes(&saved);
        assert!(
            diags.iter().all(|d| d.severity != Severity::Error),
            "the saved package carries no error (newcomer first {newcomer_first}): {diags:?}"
        );
    }
}

#[test]
fn two_masters_on_one_folded_name_keep_parts_of_their_own() {
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/office/visio/2012/main'>
<Master ID='7' NameU='Master box' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="MASTER1.XML"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/><Override PartName="/visio/masters/MASTER1.XML" ContentType="application/vnd.ms-visio.master+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/masters/masters.xml".into(), masters.into()),
        (
            "visio/masters/_rels/masters.xml.rels".into(),
            masters_rels.into(),
        ),
        ("visio/masters/MASTER1.XML".into(), MASTER1_CONTENTS.into()),
    ]);
    assert!(validate_bytes(&bytes).is_empty(), "the fixture is healthy");
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.masters[0].part, "visio/masters/MASTER1.XML");
    // An imported master under the name the old allocator gave it. It
    // brings no relationship of its own: neither the index attribute
    // nor a Rel child.
    let mut imported = doc.masters[0].clone();
    imported.id = 8;
    imported.name_u = Some("Imported".into());
    imported
        .attrs
        .retain(|(k, _)| !(k.len() > 2 && k.ends_with(":id")));
    for (k, v) in imported.attrs.iter_mut() {
        match k.as_str() {
            "ID" => *v = "8".to_string(),
            "NameU" => *v = "Imported".to_string(),
            _ => {}
        }
    }
    imported
        .children
        .retain(|c| !matches!(c, vsdx::model::IndexChild::Rel(_)));
    let mut extra = imported.shapes[0].clone();
    extra.id = 99;
    for (k, v) in extra.attrs.iter_mut() {
        if k == "ID" {
            *v = "99".to_string();
        }
    }
    imported.shapes.push(extra);
    imported.part = "visio/masters/master1.xml".to_string();
    doc.masters.push(imported);
    let saved = save_doc(&doc);
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.masters.len(), 2);
    let by_id = |id: i64| reopened.masters.iter().find(|m| m.id == id);
    assert_eq!(by_id(7).unwrap().part, "visio/masters/MASTER1.XML");
    assert_eq!(
        by_id(7).unwrap().shapes.len(),
        1,
        "the stored master keeps its contents"
    );
    assert_eq!(
        by_id(8).unwrap().part,
        "visio/masters/master2.xml",
        "the import gets a part of its own"
    );
    assert_eq!(by_id(8).unwrap().shapes.len(), 2, "and keeps its contents");
    let diags = validate_bytes(&saved);
    assert!(
        diags.iter().all(|d| d.severity != Severity::Error),
        "the saved package carries no error: {diags:?}"
    );
}

#[test]
fn two_pages_anchored_to_one_name_both_keep_it() {
    // The control: two relationships to one stored part is the
    // package's own arrangement — here under two spellings of one
    // name. Both pages are anchored to it, and a save leaves that
    // exactly so: nothing is split, nothing merged.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="PAGE1.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES_TWO.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    // The opener names each page by the stored spelling.
    assert_eq!(doc.pages[0].part, "visio/pages/page1.xml");
    assert_eq!(doc.pages[1].part, "visio/pages/page1.xml");
    let saved = save_doc(&doc);
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages[0].part, "visio/pages/page1.xml");
    assert_eq!(reopened.pages[1].part, "visio/pages/page1.xml");
    // (A save also adds the windows part every drawing with pages
    // carries, #375 — outside the page parts.)
    let page_parts_of = |b: &[u8]| {
        let mut names: Vec<String> = zip_names(b)
            .into_iter()
            .filter(|n| n.starts_with("visio/pages/"))
            .collect();
        names.sort();
        names
    };
    assert_eq!(
        page_parts_of(&saved),
        page_parts_of(&bytes),
        "no page part is added"
    );
    let out = extract_part(&saved, "visio/pages/_rels/pages.xml.rels");
    assert_eq!(out, rels, "the sidecar keeps its bytes");
}

#[test]
fn an_incomplete_relationship_is_not_rebuilt_under_an_allocated_id() {
    // rId2 has no Type, so the opener does not read the entry and its id
    // is free: a page that brings rId2 as its own, or one that takes the
    // synthesized binding, gets it. (`dc`'s add-page scans the stored
    // text, steps past the entry to rId3, and writes that — the third
    // case.) The rebuilt sidecar used to re-emit the incomplete entry
    // with a synthesized `Type=""` the source never carried: under the
    // same id as the new page, the opener — reading both — resolved the
    // page through the first and it opened empty; under another, the
    // entry simply became one the opener accepts, aimed at a part that
    // does not exist.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Target="x"/>
</Relationships>"#;
    for (own_rid, id) in [
        (Some("rId2"), "rId2"),
        (None, "rId2"),
        (Some("rId3"), "rId3"),
    ] {
        let bytes = build_pkg(vec![
            (
                "[Content_Types].xml".into(),
                content_types(false).into_bytes(),
            ),
            ("_rels/.rels".into(), ROOT_RELS.into()),
            ("visio/document.xml".into(), DOCUMENT.into()),
            ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), PAGES.into()),
            ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
        ]);
        let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
        push_added_page(&mut doc, "visio/pages/page2.xml", own_rid);
        let saved = save_doc(&doc);
        let out = extract_part(&saved, "visio/pages/_rels/pages.xml.rels");
        assert!(
            !out.contains(r#"Type="""#),
            "no attribute is synthesized for an entry the source lacks (own rid {own_rid:?}): {out}"
        );
        assert_eq!(
            out.matches(&format!(r#"Id="{id}""#)).count(),
            1,
            "one entry holds the new page's id (own rid {own_rid:?}): {out}"
        );
        assert!(out.contains(r#"Target="page2.xml""#), "{out}");
        let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
        assert_eq!(reopened.pages.len(), 2);
        assert_eq!(
            reopened.pages[1].part, "visio/pages/page2.xml",
            "the new page reaches its part (own rid {own_rid:?})"
        );
        assert!(!reopened.pages[1].shapes.is_empty(), "and opens its shapes");
        let diags = validate_bytes(&saved);
        assert!(
            diags.is_empty(),
            "the saved package is clean (own rid {own_rid:?}): {diags:?}"
        );
    }
}

#[test]
fn the_index_and_sidecar_share_one_floor_for_an_entry_with_an_empty_type() {
    // rId9 carries an EMPTY Type: present, so the opener reads the entry
    // and the index serializer floors over its id. The sidecar's floor
    // counted only entries with every value non-empty, saw rId1 alone,
    // and bound the same page as rId2 while the index named rId10 — the
    // page opened empty after the save.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId9" Type="" Target="x"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_added_page(&mut doc, "visio/pages/page2.xml", None);
    let saved = save_doc(&doc);
    let index = extract_part(&saved, "visio/pages/pages.xml");
    assert!(
        index.contains(r#"<Rel r:id="rId10"/>"#),
        "the index floors over the opener's list: {index}"
    );
    let out = extract_part(&saved, "visio/pages/_rels/pages.xml.rels");
    assert!(
        out.contains(
            r#"<Relationship Id="rId10" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page2.xml"/>"#
        ),
        "the sidecar binds the page under the SAME id: {out}"
    );
    // The entry itself is re-emitted as stored, its empty Type included:
    // the opener reads it.
    assert!(
        out.contains(r#"<Relationship Id="rId9" Type="" Target="x"/>"#),
        "{out}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.pages[1].part, "visio/pages/page2.xml");
}

#[test]
fn an_incomplete_master_relationship_is_not_rebuilt_under_an_allocated_id() {
    // The masters reconcile, same shape as the pages one.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Master box' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
<Relationship Id="rId2" Target="x"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/><Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/masters/masters.xml".into(), masters.into()),
        (
            "visio/masters/_rels/masters.xml.rels".into(),
            masters_rels.into(),
        ),
        ("visio/masters/master1.xml".into(), MASTER1_CONTENTS.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    doc.masters.push(vsdx::model::Master {
        id: 8,
        name_u: Some("Square".into()),
        attrs: vec![("ID".into(), "8".into()), ("NameU".into(), "Square".into())],
        part: "visio/masters/master2.xml".into(),
        contents_attrs: vec![
            (
                "xmlns".into(),
                "http://schemas.microsoft.com/office/visio/2012/main".into(),
            ),
            (
                "xmlns:r".into(),
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships".into(),
            ),
        ],
        ..vsdx::model::Master::default()
    });
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "visio/masters/_rels/masters.xml.rels");
    assert!(
        !out.contains(r#"Type="""#),
        "no attribute is synthesized for an entry the source lacks: {out}"
    );
    assert_eq!(
        out.matches(r#"Id="rId2""#).count(),
        1,
        "one entry holds the allocated id: {out}"
    );
    assert!(out.contains(r#"Target="master2.xml""#), "{out}");
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(reopened.masters.len(), 2);
    assert_eq!(reopened.masters[1].part, "visio/masters/master2.xml");
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

#[test]
fn a_rebuilt_document_sidecar_omits_an_incomplete_entry() {
    // No closing tag to splice in front of, so the windows relationship
    // forces the document sidecar's rebuild. The entry without a Type
    // used to come back as `Type=""` — accepted by an opener that had
    // refused it.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId8" Target="x"/>"#;
    let (bytes, saved) = save_with_document_rels(rels);
    let out = extract_part(&saved, "visio/_rels/document.xml.rels");
    assert!(
        !out.contains(r#"Type="""#),
        "the entry the opener does not read is not rebuilt: {out}"
    );
    assert!(
        out.contains(r#"Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml""#),
        "the read entry is kept: {out}"
    );
    assert!(opener_resolves_windows(&saved), "{out}");
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the rebuilt sidecar is clean: {diags:?}");
    assert!(
        rules(&validate_bytes(&bytes)).len() > rules(&diags).len(),
        "the fixture really was broken"
    );
}

#[test]
fn a_spliced_relationship_reserves_the_id_of_a_stored_incomplete_entry() {
    // The other path: the sidecar closes, so the windows relationship is
    // SPLICED and every stored byte stays — the entry without a Type
    // included, under its own id. The new entry steps past it: here it
    // is emitted, so it reserves.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId3" Target="x"/>
</Relationships>"#;
    let (bytes, saved) = save_with_document_rels(rels);
    let out = extract_part(&saved, "visio/_rels/document.xml.rels");
    assert_spliced_before_root_end(&out, rels, "");
    assert!(
        out.contains(r#"<Relationship Id="rId4" Type="http://schemas.microsoft.com/visio/2010/relationships/windows""#),
        "the new id steps past every stored entry: {out}"
    );
    assert!(opener_resolves_windows(&saved), "{out}");
    assert_eq!(
        rules(&validate_bytes(&saved)),
        rules(&validate_bytes(&bytes)),
        "the save adds no defect and hides none"
    );
}

#[test]
fn a_media_rebuild_omits_an_incomplete_entry_and_binds_the_picture() {
    // A page part's sidecar with a read entry and one without a Type. A
    // picture inserted on the page is allocated the id the opener leaves
    // free — rId2 — and the media rebuild used to find the incomplete
    // entry "already holding" it: the image relationship was skipped and
    // the incomplete entry re-emitted under the picture's r:id.
    let page_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/help" TargetMode="External"/>
<Relationship Id="rId2" Target="x"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/_rels/page1.xml.rels".into(), page_rels.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    doc.extra_media.push(vsdx::model::MediaRef {
        part: "visio/media/image1.png".into(),
        bytes: b"\x89PNG\r\n\x1a\n".to_vec(),
        page: doc.pages[0].id,
        rid: "rId2".into(),
        ext: "png".into(),
    });
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "visio/pages/_rels/page1.xml.rels");
    assert!(
        out.contains(r#"<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/image" Target="../media/image1.png"/>"#),
        "the picture keeps its id: {out}"
    );
    assert!(
        !out.contains(r#"Type="""#),
        "no attribute is synthesized for an entry the source lacks: {out}"
    );
    assert!(
        out.contains(r#"Target="https://example.invalid/help" TargetMode="External""#),
        "the read entry is kept: {out}"
    );
    assert_eq!(
        extract_part_bytes(&saved, "visio/media/image1.png"),
        b"\x89PNG\r\n\x1a\n",
        "the picture's part is written"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        // The opener's target is resolved against the owning part.
        pkg.rel_target("visio/pages/page1.xml", "image").as_deref(),
        Some("visio/media/image1.png"),
        "the opener resolves the picture to its part"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

// -- the writer reads a sidecar as the opener does -----------------------------
//
// The opener takes a sidecar's namespace bindings from its ROOT alone.
// The writer's reader took them from any element that looked like a
// root, at any depth.

#[test]
fn a_nested_relationships_element_cannot_reread_the_roots_children() {
    // A `Relationships` element nested in the root, bound to the OPC
    // relationships namespace by a prefix and re-declaring the DEFAULT
    // namespace as something else. The direct child after it used to
    // resolve through those nested declarations and was missed by a
    // rebuild; the opener reads it.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<p:Relationships xmlns:p="http://schemas.openxmlformats.org/package/2006/relationships" xmlns="http://example.invalid/other">
<p:Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.org/nested" TargetMode="External"/>
</p:Relationships>
<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.org/a" TargetMode="External"/>"#;
    let (bytes, saved) = save_with_document_rels(rels);
    let out = extract_part(&saved, "visio/_rels/document.xml.rels");
    assert!(
        out.contains(
            r#"<Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.org/a" TargetMode="External"/>"#
        ),
        "the direct child after the nested element survives the rebuild: {out}"
    );
    assert!(
        !out.contains("example.org/nested"),
        "a child of the nested element is no relationship of the root: {out}"
    );
    assert!(opener_resolves_windows(&saved), "{out}");
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the rebuilt sidecar is clean: {diags:?}");
    assert!(
        !validate_bytes(&bytes).is_empty(),
        "the fixture really was broken"
    );
}

#[test]
fn a_nested_types_element_cannot_reread_the_roots_declarations() {
    // The manifest reader had the same flaw. A `Types` element nested in
    // the root replaced the bindings, and the Override after it was
    // dropped by the rebuild the windows addition forces — a declaration
    // the opener reads, which asks no namespace at all.
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<p:Types xmlns:p="http://schemas.openxmlformats.org/package/2006/content-types" xmlns="http://example.invalid/other"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Types>"#;
    let bytes = package_under(ct);
    assert!(
        validate_bytes(&bytes).is_empty(),
        "the opener reads every declaration: {:?}",
        validate_bytes(&bytes)
    );
    let saved = save_doc(&vsdx::parse::parse_bytes(&bytes).unwrap());
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    for (part, expected) in [
        (
            "visio/document.xml",
            "application/vnd.ms-visio.drawing.main+xml",
        ),
        (
            "visio/pages/pages.xml",
            "application/vnd.ms-visio.pages+xml",
        ),
        ("visio/pages/page1.xml", "application/vnd.ms-visio.page+xml"),
        ("visio/windows.xml", "application/vnd.ms-visio.windows+xml"),
    ] {
        assert_eq!(
            pkg.content_type_of(part).as_deref(),
            Some(expected),
            "{part} is declared after the save"
        );
    }
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

// -- an Override is looked up under OPC name equivalence -----------------------

/// How many `Override` declarations of the saved manifest name `part`,
/// spellings that differ only by case counting as the same part.
fn override_count(saved: &[u8], part: &str) -> usize {
    let manifest = extract_part(saved, "[Content_Types].xml").to_ascii_lowercase();
    manifest.matches(&format!("partname=\"/{part}\"")).count()
}

#[test]
fn an_override_naming_a_page_under_another_case_is_reused() {
    // A stale Override spells the page part `PAGE2.xml`; the page the
    // model adds takes `page2.xml`. The exact comparison saw no
    // declaration for the part and appended a second one, declaring one
    // part twice.
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/pages/PAGE2.xml" ContentType="application/vnd.ms-visio.page+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_added_page(&mut doc, "visio/pages/page2.xml", Some("rId2"));
    let saved = save_doc(&doc);
    assert_eq!(
        override_count(&saved, "visio/pages/page2.xml"),
        1,
        "one declaration names the page: {}",
        extract_part(&saved, "[Content_Types].xml")
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

#[test]
fn an_override_naming_a_master_under_another_case_is_reused() {
    // The masters reconcile, for the imported master's part and for the
    // index part it writes.
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/masters/MASTER1.XML" ContentType="application/vnd.ms-visio.master+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    doc.masters.push(vsdx::model::Master {
        id: 1,
        name_u: Some("Square".into()),
        attrs: vec![("ID".into(), "1".into()), ("NameU".into(), "Square".into())],
        part: "visio/masters/master1.xml".into(),
        contents_attrs: vec![
            (
                "xmlns".into(),
                "http://schemas.microsoft.com/office/visio/2012/main".into(),
            ),
            (
                "xmlns:r".into(),
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships".into(),
            ),
        ],
        ..vsdx::model::Master::default()
    });
    let saved = save_doc(&doc);
    assert_eq!(
        override_count(&saved, "visio/masters/master1.xml"),
        1,
        "one declaration names the master: {}",
        extract_part(&saved, "[Content_Types].xml")
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

// -- a rebind takes no id another entry holds -------------------------------

#[test]
fn an_id_another_entry_holds_is_not_assigned_by_a_rebind() {
    // Two pages share page1.xml through rId1 and rId2; rId9 names a
    // page9.xml that is not stored. In session the second page's part
    // becomes page9.xml, whose entry is rId9. Rebinding rId9 to that
    // page's own rId2 would have given the sidecar two entries under
    // rId2, the first still pointing at page1.xml — and the opener
    // resolves the first. Another surviving entry already holds the id
    // for a different target, so nothing is rebound and the sidecar
    // keeps its bytes — and the INDEX flips instead (#489): the page's
    // own selection moves to rId9 (no other entry of the index selects
    // it), so the page reopens from the part just written for it.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId9" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page9.xml"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES_TWO.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(
        doc.pages[1].part, "visio/pages/page1.xml",
        "the second page opens page1.xml through rId2"
    );
    doc.pages[1].part = "visio/pages/page9.xml".to_string();
    // A shape the shared part lacks, so the reopen proves the page
    // loads page9.xml's contents and not page1.xml's.
    let mut extra = doc.pages[1].shapes[0].clone();
    extra.id = 99;
    for (k, v) in extra.attrs.iter_mut() {
        if k == "ID" {
            *v = "99".to_string();
        }
    }
    doc.pages[1].shapes.push(extra);
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "visio/pages/_rels/pages.xml.rels"),
        rels,
        "no entry is rebound onto an id another entry holds"
    );
    assert!(
        extract_part(&saved, "visio/pages/page9.xml").contains("PageContents"),
        "the page's part is still materialized"
    );
    let index = extract_part(&saved, "visio/pages/pages.xml");
    assert_eq!(
        index.matches(r#"r:id="rId9""#).count(),
        1,
        "the moved page's selection is rId9: {index}"
    );
    assert!(
        !index.contains(r#"r:id="rId2""#),
        "the old selection is gone from the index: {index}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(
        reopened.pages[1].part, "visio/pages/page9.xml",
        "the moved page reopens from its own part"
    );
    assert!(
        reopened.pages[1].shapes.iter().any(|s| s.id == 99),
        "and its own contents, not page1.xml's"
    );
    assert_eq!(
        reopened.pages[0].part, "visio/pages/page1.xml",
        "the unmoved page keeps its binding"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

#[test]
fn a_moved_master_reopens_from_the_part_an_entry_names() {
    // The masters twin of the flip above (#489): two masters share
    // master1.xml through rId1 and rId2; rId9 names a master9.xml that
    // is not stored. In session the second master's part becomes
    // master9.xml. The rebind to its own rId2 is refused (rId2 is
    // still held for master1.xml), so the index selection moves to
    // rId9 instead — the master reopens from its own part, the sidecar
    // keeps its bytes.
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Master box' r:id='rId1'/>
<Master ID='8' NameU='Master box 2' r:id='rId2'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
<Relationship Id="rId9" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master9.xml"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/><Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/masters/masters.xml".into(), masters.into()),
        (
            "visio/masters/_rels/masters.xml.rels".into(),
            masters_rels.into(),
        ),
        ("visio/masters/master1.xml".into(), MASTER1_CONTENTS.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(
        doc.masters[1].part, "visio/masters/master1.xml",
        "the second master opens master1.xml through rId2"
    );
    doc.masters[1].part = "visio/masters/master9.xml".to_string();
    // A shape the shared part lacks, so the reopen proves the master
    // loads master9.xml's contents and not master1.xml's.
    let mut extra = doc.masters[1].shapes[0].clone();
    extra.id = 99;
    for (k, v) in extra.attrs.iter_mut() {
        if k == "ID" {
            *v = "99".to_string();
        }
    }
    doc.masters[1].shapes.push(extra);
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "visio/masters/_rels/masters.xml.rels"),
        masters_rels,
        "no entry is rebound onto an id another entry holds"
    );
    assert!(
        extract_part(&saved, "visio/masters/master9.xml").contains("MasterContents"),
        "the master's part is still materialized"
    );
    let index = extract_part(&saved, "visio/masters/masters.xml");
    assert_eq!(
        index.matches(r#"r:id="rId9""#).count(),
        1,
        "the moved master's selection is rId9: {index}"
    );
    assert!(
        !index.contains(r#"r:id="rId2""#),
        "the old selection is gone from the index: {index}"
    );
    let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
    assert_eq!(
        reopened.masters[1].part, "visio/masters/master9.xml",
        "the moved master reopens from its own part"
    );
    assert!(
        reopened.masters[1].shapes.iter().any(|s| s.id == 99),
        "and its own contents, not master1.xml's"
    );
    assert_eq!(
        reopened.masters[0].part, "visio/masters/master1.xml",
        "the unmoved master keeps its binding"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

#[test]
fn a_flip_leaves_unrelated_namespaced_ids_alone() {
    // The flip's rewrite targets the entry's SELECTION alone (CodeRabbit
    // round on #489): the `*:id` the reader resolves by first match.
    // An unrelated namespaced id riding beside it — `x:id` bound to a
    // custom namespace, after `r:id` — is metadata the model keeps
    // verbatim, on the entry element and on its `<Rel>` child alike.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId9" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page9.xml"/>
</Relationships>"#;
    for on_element in [true, false] {
        let second_page = if on_element {
            "<Page ID='1' NameU='Page-2' Name='Page-2' r:id='rId2' x:id='external-key'>\
             <PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>\
             <Cell N='PageWidth' V='8.5'/><Cell N='PageHeight' V='11.0'/>\
             </PageSheet></Page>"
        } else {
            "<Page ID='1' NameU='Page-2' Name='Page-2'>\
             <PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>\
             <Cell N='PageWidth' V='8.5'/><Cell N='PageHeight' V='11.0'/>\
             </PageSheet>\
             <Rel r:id='rId2' x:id='external-key'/>\
             </Page>"
        };
        let pages = format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships' xmlns:x='urn:custom'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
{second_page}
</Pages>"#
        );
        let bytes = build_pkg(vec![
            (
                "[Content_Types].xml".into(),
                content_types(false).into_bytes(),
            ),
            ("_rels/.rels".into(), ROOT_RELS.into()),
            ("visio/document.xml".into(), DOCUMENT.into()),
            ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
            ("visio/pages/pages.xml".into(), pages.into_bytes()),
            ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
            ("visio/pages/page1.xml".into(), PAGE1.into()),
        ]);
        let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
        assert_eq!(
            doc.pages[1].part, "visio/pages/page1.xml",
            "the second page opens page1.xml through rId2 (on element: {on_element})"
        );
        doc.pages[1].part = "visio/pages/page9.xml".to_string();
        let saved = save_doc(&doc);
        let index = extract_part(&saved, "visio/pages/pages.xml");
        assert_eq!(
            index.matches(r#"r:id="rId9""#).count(),
            1,
            "the moved page's selection is rId9 (on element: {on_element}): {index}"
        );
        assert!(
            index.contains(r#"x:id="external-key""#),
            "the unrelated namespaced id is preserved verbatim (on element: {on_element}): {index}"
        );
        assert_eq!(
            index.matches("external-key").count(),
            1,
            "and appears once, its value untouched: {index}"
        );
        assert_eq!(
            extract_part(&saved, "visio/pages/_rels/pages.xml.rels"),
            rels,
            "the sidecar keeps its bytes (on element: {on_element})"
        );
        let reopened = vsdx::parse::parse_bytes(&saved).unwrap();
        assert_eq!(
            reopened.pages[1].part, "visio/pages/page9.xml",
            "the moved page reopens from its own part (on element: {on_element})"
        );
        let diags = validate_bytes(&saved);
        assert!(
            diags.is_empty(),
            "the saved package is clean (on element: {on_element}): {diags:?}"
        );
    }
}

// -- a root-relative target names the part the opener opens ---------------------

#[test]
fn a_root_relative_target_is_the_part_the_opener_opens() {
    // `Target="/visio/pages/page2.xml"` is package-root-relative. The
    // writer resolved it against the index part's directory as well —
    // under `visio/pages/visio/pages/` — so the page looked changed on a
    // no-edit save and its sidecar was rewritten, and a removal deleted
    // neither the part nor its Override.
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="/visio/pages/page2.xml"/>
</Relationships>"#;
    let ct = content_types(false).replace(
        "</Types>",
        r#"<Override PartName="/visio/pages/page2.xml" ContentType="application/vnd.ms-visio.page+xml"/></Types>"#,
    );
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES_TWO.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), rels.into()),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/page2.xml".into(), PAGE1.into()),
    ]);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages[1].part, "visio/pages/page2.xml");
    // A no-edit save leaves the sidecar byte-identical.
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "visio/pages/_rels/pages.xml.rels"),
        rels,
        "an unchanged page keeps its sidecar"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the no-edit save is clean: {diags:?}");
    // Removing the page deletes the part and its Override.
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    doc.pages.remove(1);
    let saved = save_doc(&doc);
    assert!(
        !zip_names(&saved)
            .iter()
            .any(|n| n == "visio/pages/page2.xml"),
        "the removed page's part is gone: {:?}",
        zip_names(&saved)
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/pages/page2.xml").as_deref(),
        None,
        "its Override leaves with it"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

// -- the shipped blank template validates clean ---------------------------------

/// #468: the blank template every File ▸ New drawing starts from —
/// and every drawing saved from it, the writer copying the root rels
/// byte-for-byte — carries no diagnostic. The template used to hold a
/// `docProps/_rels/core.xml.rels` sidecar whose root-relative target
/// double-resolved to `docProps/docProps/core.xml`; nothing read it
/// but the `opc-dangling-rel` rule. The relationship MOVED into the
/// root rels, where real Visio puts it — and a clean report alone
/// would not tell a move from a plain deletion (both validate), so
/// the save is checked to still name the core-properties part.
#[test]
fn the_blank_template_and_its_save_validate_clean() {
    let blank = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dc-core/assets/blank.vsdx");
    let bytes = read_package_bytes(&blank).unwrap();
    let diags = validate_bytes(&bytes);
    assert!(diags.is_empty(), "the shipped blank template: {diags:?}");
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    assert_core_properties_in_the_root_rels(&pkg);

    // The round trip every new drawing takes: parse → save.
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "a save of the blank template: {diags:?}");
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_core_properties_in_the_root_rels(&pkg);
}

/// #500: the blank template types its core-properties part the way
/// real Visio does — an Override with the core-properties media type,
/// where the generic `xml` Default used to be its only coverage. A
/// Default is valid coverage, so a clean report cannot tell the two
/// apart; the effective type is asserted on the shipped asset and on
/// a save of it (the writer copies the manifest verbatim, so every
/// File ▸ New drawing carries the typing).
#[test]
fn the_blank_template_types_core_properties_like_visio() {
    let blank = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dc-core/assets/blank.vsdx");
    let bytes = read_package_bytes(&blank).unwrap();
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(
        pkg.content_type_of("docProps/core.xml").as_deref(),
        Some("application/vnd.openxmlformats-package.core-properties+xml"),
        "the shipped template carries the Override"
    );

    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("docProps/core.xml").as_deref(),
        Some("application/vnd.openxmlformats-package.core-properties+xml"),
        "a save of the template keeps the Override"
    );
}

/// The ROOT rels name the core-properties part, and no sidecar under
/// `docProps/` claims the relationship instead.
fn assert_core_properties_in_the_root_rels(pkg: &vsdx::opc::Package) {
    assert_eq!(
        pkg.rel_target("", "core-properties").as_deref(),
        Some("docProps/core.xml"),
        "the root rels carry the core-properties relationship"
    );
    assert!(
        pkg.part_names()
            .iter()
            .all(|n| !n.starts_with("docProps/_rels/")),
        "no docProps sidecar: {:?}",
        pkg.part_names()
    );
}

// -- mis-kinded manifest declarations (#484) ------------------------------------

/// The standard package parts as a flat list, for the manifest
/// variants below (the `Pkg` knobs cannot spell a rewritten
/// declaration).
fn standard_parts(ct: String) -> Vec<(String, Vec<u8>)> {
    vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]
}

/// #484: a declaration typed under the WRONG element name — the
/// rels Default written as `<Override Extension="rels" …/>` — binds
/// the OPENER as a Default (its reader has always keyed on the
/// attributes), so the validator must select the same declaration,
/// not report every sidecar it covers as uncovered. The opener's
/// agreement is asserted on the effective type, and a repair with
/// nothing real to fix leaves the package byte-identical (the
/// rebuild gate refuses a mis-kinded manifest, so no rewrite of it).
#[test]
fn a_miskinded_override_types_the_sidecars_in_both_readers() {
    let ct = content_types(false).replace(
        r#"<Default Extension="rels""#,
        r#"<Override Extension="rels""#,
    );
    let bytes = build_pkg(standard_parts(ct));
    let diags = validate_bytes(&bytes);
    assert!(diags.is_empty(), "got: {diags:?}");
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(
        pkg.content_type_of("_rels/.rels").as_deref(),
        Some("application/vnd.openxmlformats-package.relationships+xml"),
        "the opener reads the mis-kinded declaration as the rels Default"
    );
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "got: {applied:?}");
    assert_eq!(fixed, bytes);
}

/// #484, the mirror shape: the document Override written as
/// `<Default PartName="…" …/>` binds the OPENER as an Override, and
/// the validator must agree — the part it types is covered, not
/// reported, and still opens as the main document part.
#[test]
fn a_miskinded_default_types_its_part_in_both_readers() {
    let ct = content_types(false).replace(
        r#"<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>"#,
        r#"<Default PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>"#,
    );
    let bytes = build_pkg(standard_parts(ct));
    let diags = validate_bytes(&bytes);
    assert!(diags.is_empty(), "got: {diags:?}");
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/document.xml").as_deref(),
        Some("application/vnd.ms-visio.drawing.main+xml"),
        "the opener reads the mis-kinded declaration as the Override"
    );
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    assert_eq!(doc.pages.len(), 1, "the package still opens");
    let (fixed, applied) = repair_package(&bytes);
    assert!(applied.is_empty(), "got: {applied:?}");
    assert_eq!(fixed, bytes);
}

/// The NAME still gates candidacy in both readers (#484): a
/// `<Foo Extension="rels" …/>` is no declaration for the opener's
/// bare-name check, so the validator must not bind it either — the
/// sidecars are genuinely uncovered, the opener types them nothing,
/// and the coverage errors are the true diagnosis.
#[test]
fn a_foreign_named_declaration_binds_neither_reader() {
    let ct =
        content_types(false).replace(r#"<Default Extension="rels""#, r#"<Foo Extension="rels""#);
    let bytes = build_pkg(standard_parts(ct));
    let missing: Vec<_> = validate_bytes(&bytes)
        .into_iter()
        .filter(|d| d.rule_id == "opc-content-type-missing")
        .collect();
    assert_eq!(missing.len(), 3, "the three sidecars: {missing:?}");
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(
        pkg.content_type_of("_rels/.rels"),
        None,
        "the opener binds the foreign name nothing either"
    );
}

// -- an inserted picture's content-type Default (#483) ------------------------------------

/// A picture on the fixture's page, as the GUI's insert leaves the
/// model (#113): the media part, its bytes, and the relationship id the
/// shape's `ForeignData` references ride `extra_media` to the writer.
fn push_picture(doc: &mut vsdx::model::Document, n: u32, ext: &str) {
    doc.extra_media.push(vsdx::model::MediaRef {
        part: format!("visio/media/image{n}.{ext}"),
        bytes: format!("picture {n}").into_bytes(),
        page: doc.pages[0].id,
        rid: format!("rId{n}"),
        ext: ext.to_string(),
    });
}

/// The standard drawing WITH the windows part — stored, related, and
/// declared. A package without one has the save add it and rebuild the
/// manifest to declare it, so with it the media pass is the only one
/// that touches the manifest when a picture is saved.
fn settled_package(ct: impl AsRef<[u8]>) -> Vec<u8> {
    let windows = r#"<?xml version="1.0" encoding="utf-8"?>
<Windows xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Window ID='0'><Cell N='WindowWidth' V='8'/></Window>
</Windows>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/windows" Target="windows.xml"/>
</Relationships>"#;
    build_pkg(vec![
        ("[Content_Types].xml".into(), ct.as_ref().to_vec()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/windows.xml".into(), windows.into()),
    ])
}

/// The whole manifest under a default binding: every declaration the
/// fixture needs, and no `png` Default.
const SETTLED_MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<Override PartName="/visio/windows.xml" ContentType="application/vnd.ms-visio.windows+xml"/>
</Types>"#;

/// The Default the writer declares a PNG picture with.
const PNG_DEFAULT: &str = r#"<Default Extension="png" ContentType="image/png"/>"#;

/// The same manifest as a Python/ElementTree round of the package
/// writes it — every element under one prefix, the namespace bound to
/// the prefix instead of by default. The #434 spelling, met in the
/// manifest.
fn elementtree_spelling(prefix: &str) -> String {
    SETTLED_MANIFEST
        .replacen(
            r#"<Types xmlns=""#,
            &format!("<{prefix}:Types xmlns:{prefix}=\""),
            1,
        )
        .replace("<Default ", &format!("<{prefix}:Default "))
        .replace("<Override ", &format!("<{prefix}:Override "))
        .replacen("</Types>", &format!("</{prefix}:Types>"), 1)
}

/// #483: a picture inserted into a package whose manifest is PREFIXED.
/// The media pass placed its Default in front of the last literal
/// `</Types>`; a prefixed root closes as `</ct:Types>`, so no position
/// was found and the Default was silently not added — the save
/// succeeded with the picture's part uncovered. It is now spliced in
/// front of the root's closing tag, in the prefix the root binds the
/// namespace to, and every other byte of the manifest keeps its place.
#[test]
fn an_inserted_picture_is_declared_in_a_prefixed_manifest() {
    for prefix in ["ct", "ns0"] {
        let ct = elementtree_spelling(prefix);
        let bytes = settled_package(&ct);
        let before = validate_bytes(&bytes);
        assert!(
            before.is_empty(),
            "{prefix}: the fixture is clean: {before:?}"
        );
        let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
        push_picture(&mut doc, 1, "png");
        let saved = save_doc(&doc);
        assert_eq!(
            extract_part(&saved, "[Content_Types].xml"),
            ct.replacen(
                &format!("</{prefix}:Types>"),
                &format!(
                    "<{prefix}:Default Extension=\"png\" ContentType=\"image/png\"/></{prefix}:Types>"
                ),
                1,
            ),
            "{prefix}: the Default is spliced in front of the root's closing tag, in its prefix"
        );
        // #490 step 1: the OPENER reads the prefixed declaration this
        // save emits — before it, the picture came back with no content
        // type through `content_type_of`, a declaration every other
        // reader honoured invisible to the one that opens the file.
        let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
        assert_eq!(
            pkg.content_type_of("visio/media/image1.png").as_deref(),
            Some("image/png"),
            "{prefix}: the opener types the picture"
        );
        let diags = validate_bytes(&saved);
        assert!(
            diags.is_empty(),
            "{prefix}: the saved package is clean: {diags:?}"
        );
    }
}

/// The media pass runs before `ensure_visio_parts`, which rebuilds the
/// manifest from what the media pass left whenever a package without a
/// windows part is saved. The rebuild reads the manifest
/// namespace-aware, so a Default written in the root's prefix is
/// carried into the rebuilt — canonical — manifest, which the opener
/// reads as well.
#[test]
fn a_default_spliced_into_a_prefixed_manifest_survives_the_windows_rebuild() {
    // No windows part and no windows Override: the save must add the
    // part, and rebuilds the manifest to declare it.
    let windows_override = "<ct:Override PartName=\"/visio/windows.xml\" ContentType=\"application/vnd.ms-visio.windows+xml\"/>\n";
    let ct = elementtree_spelling("ct").replace(windows_override, "");
    let bytes = package_under(&ct);
    let before = validate_bytes(&bytes);
    assert!(before.is_empty(), "the fixture is clean: {before:?}");
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    // The fixture has no windows part, so the save must have taken the
    // REBUILD this test is about — otherwise the PNG assertion below
    // could pass with the windows pass merely skipped.
    assert_eq!(
        pkg.content_type_of("visio/windows.xml").as_deref(),
        Some("application/vnd.ms-visio.windows+xml"),
        "the windows Override was rebuilt in"
    );
    assert_eq!(
        pkg.rel_target("visio/document.xml", "windows").as_deref(),
        Some("visio/windows.xml"),
        "the windows relationship resolves"
    );
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "the rebuilt manifest declares the picture"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// The have-check was a substring — `Extension="png"` — so a
/// declaration XML spells any other way read as absent, and the pass
/// added a SECOND Default for the extension: whitespace around the
/// equals sign, single quotes, an extension in another case (they
/// compare case-insensitively, in the opener and the validator both).
/// The check goes through the manifest reader now, and a manifest that
/// already declares the extension is saved byte for byte.
#[test]
fn a_declared_extension_is_recognized_in_its_stored_spelling() {
    for declared in [
        PNG_DEFAULT,
        r#"<Default Extension = "png" ContentType='image/png'/>"#,
        r#"<Default Extension="PNG" ContentType="image/png"/>"#,
    ] {
        let ct = SETTLED_MANIFEST.replacen("</Types>", &format!("{declared}\n</Types>"), 1);
        let bytes = settled_package(&ct);
        let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
        push_picture(&mut doc, 1, "png");
        let saved = save_doc(&doc);
        assert_eq!(
            extract_part(&saved, "[Content_Types].xml"),
            ct,
            "{declared}: nothing to add, so nothing is rewritten"
        );
        let diags = validate_bytes(&saved);
        assert!(
            diags.is_empty(),
            "{declared}: the saved package is clean: {diags:?}"
        );
    }
}

/// The position was the LAST `</Types>` in the part. With the tag
/// spelled again in a comment or a processing instruction AFTER the
/// root, the Default landed there — inside the comment, where no
/// reader sees it — and the picture stayed uncovered. The splice sits
/// where the XML reader finds the ROOT's closing tag; the tail keeps
/// its bytes.
#[test]
fn a_tail_after_the_root_cannot_capture_the_default() {
    for tail in ["\n<!-- </Types> -->", "\n<?tool </Types> ?>"] {
        let bytes = settled_package(format!("{SETTLED_MANIFEST}{tail}"));
        let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
        push_picture(&mut doc, 1, "png");
        let saved = save_doc(&doc);
        assert_eq!(
            extract_part(&saved, "[Content_Types].xml"),
            SETTLED_MANIFEST.replacen("</Types>", &format!("{PNG_DEFAULT}</Types>"), 1) + tail,
            "{tail:?}: the Default sits in front of the root's closing tag"
        );
        let diags = validate_bytes(&saved);
        assert!(
            diags.is_empty(),
            "{tail:?}: the saved package is clean: {diags:?}"
        );
    }
}

/// The rule every other manifest pass keeps: a manifest the writer's
/// reader does not recognize is not the writer's to write into. The
/// picture's part and its relationship are the model's and are
/// written; its Default is not, and the report is what it was before
/// the save — the save adds no defect and hides none. The string
/// surgery used to splice an unprefixed `<Default>` in regardless of
/// what the root bound.
#[test]
fn an_inserted_picture_leaves_an_unrecognized_manifest_as_stored() {
    let ct = MANIFEST_WITHOUT_NAMESPACE.replace(
        "<Default Extension=\"png\" ContentType=\"image/png\"/>\n",
        "",
    );
    let bytes = package_under(&ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct,
        "every stored byte stays"
    );
    assert_eq!(
        extract_part_bytes(&saved, "visio/media/image1.png"),
        b"picture 1",
        "the picture's part is written"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.rel_target("visio/pages/page1.xml", "image").as_deref(),
        Some("visio/media/image1.png"),
        "and its relationship"
    );
    assert_eq!(
        rules(&validate_bytes(&saved)),
        rules(&validate_bytes(&bytes)),
        "the save adds no defect and hides none"
    );
}

/// A manifest that does not decode as UTF-8 is not recognized either:
/// a lossy read would have rewritten it with the undecodable bytes
/// replaced. It keeps its bytes; the picture's part and relationship
/// are written as above.
#[test]
fn an_inserted_picture_leaves_an_undecodable_manifest_as_stored() {
    // A raw 0xFF inside a comment is no character in any XML encoding
    // the writer reads.
    let mut ct = SETTLED_MANIFEST.as_bytes().to_vec();
    let end = ct.len() - "</Types>".len();
    ct.splice(end..end, *b"<!-- \xFF -->");
    let bytes = settled_package(ct.clone());
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    let out = extract_part_bytes(&saved, "[Content_Types].xml");
    assert!(
        out.windows(b"<!-- \xFF -->".len())
            .any(|w| w == b"<!-- \xFF -->"),
        "the undecodable byte is not rewritten: {}",
        String::from_utf8_lossy(&out)
    );
    assert_eq!(out, ct, "every stored byte stays, the undecodable one too");
    assert_eq!(
        extract_part_bytes(&saved, "visio/media/image1.png"),
        b"picture 1",
        "the picture's part is written"
    );
    assert_eq!(
        rules(&validate_bytes(&saved)),
        rules(&validate_bytes(&bytes)),
        "the save adds no defect and hides none"
    );
}

/// A recognized manifest with a self-closing root has no closing tag
/// to splice in front of. The pass then rebuilds it from what it read
/// — nothing — plus its own Default, as the rels append rebuilds a
/// sidecar it cannot splice into; there was nothing in it to lose.
#[test]
fn an_empty_recognized_manifest_is_rebuilt_with_the_default() {
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#;
    let mut doc = vsdx::parse::parse_bytes(&package_under(ct)).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "the pass declares the part it writes"
    );
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml")
            .matches("Extension=\"png\"")
            .count(),
        1,
        "declared once"
    );
}

/// The control: under a default binding the pass still SPLICES — one
/// declaration per extension the pictures use, in front of
/// `</Types>`, everything else byte for byte. A rebuild from the
/// parsed declarations would drop the comment the author wrote.
#[test]
fn a_default_bound_manifest_gains_one_declaration_per_extension() {
    let ct = SETTLED_MANIFEST.replacen("</Types>", "<!-- media follow --></Types>", 1);
    let bytes = settled_package(&ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    push_picture(&mut doc, 2, "jpeg");
    push_picture(&mut doc, 3, "png");
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct.replacen(
            "</Types>",
            &format!(
                "<Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>{PNG_DEFAULT}</Types>"
            ),
            1,
        ),
        "each extension is declared once, past the comment"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

// -- a save keeps a declaration's binding (#532) ------------------------------------
//
// The writer's manifest reader kinds a declaration by its ELEMENT name
// and reads that kind's attributes into Strings that start empty — so
// a mis-kinded declaration (#484's shape, read by the opener and the
// validator through the shared attribute rule) came back from a
// manifest-rebuilding save as a declaration with an EMPTY attribute,
// and the binding it carried was gone. An incomplete one was re-emitted
// the same way, synthesizing an attribute the source lacks.

/// #532: the rels Default written as an `<Override Extension="rels" …/>`
/// — mis-kinded, but one the opener and the validator bind as the rels
/// Default (#484 made the readers agree). A save that rebuilds the
/// manifest (the windows addition) used to re-emit it as
/// `<Override PartName="" …/>`: the rels Default was gone, every sidecar
/// it covered came back uncovered, and the save reported nothing. The
/// kind is the shared attribute rule now, so the rebuild carries the
/// declaration in its canonical kind and the binding survives.
#[test]
fn a_miskinded_declaration_survives_a_save_with_its_binding() {
    let ct = content_types(false).replace(
        r#"<Default Extension="rels""#,
        r#"<Override Extension="rels""#,
    );
    let bytes = package_under(&ct);
    assert!(
        validate_bytes(&bytes).is_empty(),
        "the fixture opens and validates clean — #484 made the readers agree: {:?}",
        validate_bytes(&bytes)
    );
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "[Content_Types].xml");
    assert!(
        out.contains(r#"<Default Extension="rels""#),
        "the rels Default is re-emitted in its canonical kind: {out}"
    );
    assert!(
        !out.contains(r#"PartName="""#),
        "no empty PartName is synthesized: {out}"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("_rels/.rels").as_deref(),
        Some("application/vnd.openxmlformats-package.relationships+xml"),
        "the opener types the sidecar after the save"
    );
    assert_eq!(
        pkg.content_type_of("visio/windows.xml").as_deref(),
        Some("application/vnd.ms-visio.windows+xml"),
        "the save still declares its windows part"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// #532, the mirror shape: the document Override written as a
/// `<Default PartName="/visio/document.xml" …/>`. The old reader took a
/// Default by Extension and ContentType, so the rebuild re-emitted it as
/// `<Default Extension="" …/>` and the main document's Override was
/// gone — the part fell to whatever else might cover it, and nothing
/// did. The binding survives in the canonical Override now.
#[test]
fn a_miskinded_document_override_survives_a_save_with_its_binding() {
    let ct = content_types(false).replace(
        r#"<Override PartName="/visio/document.xml""#,
        r#"<Default PartName="/visio/document.xml""#,
    );
    let bytes = package_under(&ct);
    assert!(
        validate_bytes(&bytes).is_empty(),
        "the fixture opens and validates clean: {:?}",
        validate_bytes(&bytes)
    );
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "[Content_Types].xml");
    assert!(
        out.contains(r#"<Override PartName="/visio/document.xml""#),
        "the document Override is re-emitted in its canonical kind: {out}"
    );
    assert!(
        !out.contains(r#"Extension="""#),
        "no empty Extension is synthesized: {out}"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/document.xml").as_deref(),
        Some("application/vnd.ms-visio.drawing.main+xml"),
        "the opener types the document part after the save"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// #532: a declaration whose attribute set binds NOTHING — the cases
/// the shared rule refuses — is not one to rebuild from. The old reader
/// took a Default by Extension and ContentType whatever was missing and
/// re-emitted it with a synthesized empty attribute, a declaration the
/// OPENER then bound (`Extension="png" ContentType=""`). The save now
/// declines the manifest entirely, the writer's form of the validator's
/// `ct_rebuildable` refusal: it keeps its bytes, and its windows part
/// is not added — nothing half-done — as for a manifest the reader does
/// not recognize. (The mis-kinded-but-COMPLETE
/// `<Override Extension="png" ContentType="image/png"/>` is the other
/// way round: it binds, as the png Default, so the save rebuilds and
/// keeps its binding — the two tests above.)
#[test]
fn an_incomplete_declaration_leaves_the_manifest_as_stored_through_a_save() {
    for declaration in [
        r#"<Default Extension="png"/>"#,
        r#"<Default ContentType="image/png"/>"#,
        r#"<Override PartName="/visio/media/image1.png"/>"#,
        r#"<Override ContentType="image/png"/>"#,
    ] {
        let ct = content_types(false).replace("</Types>", &format!("{declaration}</Types>"));
        let bytes = package_under(&ct);
        let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
        let saved = save_doc(&doc);
        assert_eq!(
            extract_part(&saved, "[Content_Types].xml"),
            ct,
            "{declaration}: the manifest keeps its bytes"
        );
        assert!(
            !zip_names(&saved)
                .iter()
                .any(|n| n.eq_ignore_ascii_case("visio/windows.xml")),
            "{declaration}: no windows part without the declaration the pass cannot add"
        );
        assert_eq!(
            rules(&validate_bytes(&saved)),
            rules(&validate_bytes(&bytes)),
            "{declaration}: the save adds no defect and hides none"
        );
    }
}

// -- the picture's own relationship is spliced, not rebuilt (#533) --------------------
//
// The media pass rebuilt the page's rels sidecar from its parsed
// entries whenever a page had media, so a sidecar carrying anything
// `RelEntry` cannot represent — a comment, a prefixed root (#434's
// spelling), an attribute or child element the writer does not model —
// lost it on the save that inserted a picture, where every other
// relationship append in the writer splices first and keeps those
// bytes.

/// #533: the append is surgical now, by the rule of the document rels
/// appends — the picture's entry is spliced in front of the root's
/// closing tag, in the prefix the root itself binds the OPC
/// relationships namespace to, and every other byte of the sidecar
/// keeps its place.
#[test]
fn a_picture_entry_is_spliced_into_the_stored_sidecar() {
    let page_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<!-- page rels -->
<r:Relationships xmlns:r="http://schemas.openxmlformats.org/package/2006/relationships">
<r:Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/help" TargetMode="External"/>
</r:Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/_rels/page1.xml.rels".into(), page_rels.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 2, "png"); // rId2: past the stored rId1
    push_picture(&mut doc, 3, "png"); // a second picture on the page
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "visio/pages/_rels/page1.xml.rels"),
        page_rels.replacen(
            "</r:Relationships>",
            concat!(
                r#"<r:Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/image" Target="../media/image2.png"/>"#,
                r#"<r:Relationship Id="rId3" Type="http://schemas.microsoft.com/visio/2010/relationships/image" Target="../media/image3.png"/>"#,
                "</r:Relationships>",
            ),
            1,
        ),
        "both entries are spliced in front of the root's closing tag in one pass, in the root's prefix, everything else byte for byte"
    );
    assert_eq!(
        extract_part_bytes(&saved, "visio/media/image2.png"),
        b"picture 2",
        "the first picture's part is written"
    );
    assert_eq!(
        extract_part_bytes(&saved, "visio/media/image3.png"),
        b"picture 3",
        "the second picture's part is written"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.rel_target("visio/pages/page1.xml", "image").as_deref(),
        Some("visio/media/image2.png"),
        "the opener resolves the picture"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// #533: even a picture whose relationship the stored sidecar already
/// carried rewrote it — the pass rebuilt the sidecar unconditionally.
/// Nothing to append means nothing to write: the sidecar keeps its
/// bytes, comment and all.
#[test]
fn an_already_bound_picture_leaves_the_sidecar_as_stored() {
    let page_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<!-- the picture's own entry -->
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/image" Target="../media/image1.png"/>
</Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/_rels/page1.xml.rels".into(), page_rels.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    // The picture rides under the id and part the stored entry already
    // binds — as a re-save of a saved drawing does.
    doc.extra_media.push(vsdx::model::MediaRef {
        part: "visio/media/image1.png".into(),
        bytes: b"picture 1".to_vec(),
        page: doc.pages[0].id,
        rid: "rId2".into(),
        ext: "png".into(),
    });
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "visio/pages/_rels/page1.xml.rels"),
        page_rels,
        "nothing to append, so nothing is rewritten — the comment stays"
    );
    assert_eq!(
        extract_part_bytes(&saved, "visio/media/image1.png"),
        b"picture 1",
        "the picture's part is written"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// #533, pinned for the new path: a sidecar whose root merely DECLARES
/// the OPC relationships namespace under another prefix is not a root
/// in it (the guard on the shared root finder) — the opener reads none
/// of its entries, and a splice would write the picture's entry into a
/// document no reader matches. The append falls back to the rebuild,
/// from what the opener reads plus the picture.
#[test]
fn a_foreign_root_sidecar_is_rebuilt_not_spliced_into() {
    let page_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<r:Relationships xmlns:r="http://example.invalid/foreign" xmlns:opcr="http://schemas.openxmlformats.org/package/2006/relationships">
<r:Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/help" TargetMode="External"/>
</r:Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/_rels/page1.xml.rels".into(), page_rels.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 2, "png");
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "visio/pages/_rels/page1.xml.rels");
    assert!(
        !out.contains("example.invalid/foreign"),
        "no entry is spliced into a root no reader matches: {out}"
    );
    assert!(
        out.contains(
            r#"<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/image" Target="../media/image2.png"/>"#
        ),
        "the rebuilt sidecar binds the picture: {out}"
    );
    assert_eq!(
        out.matches("<Relationship ").count(),
        1,
        "from what the opener reads (nothing) plus the picture: {out}"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.rel_target("visio/pages/page1.xml", "image").as_deref(),
        Some("visio/media/image2.png"),
        "the opener resolves the picture"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// #533, pinned for the new path: a self-closing root has no closing
/// tag to splice in front of — the append falls back to the rebuild,
/// as the document rels appends do.
#[test]
fn a_self_closing_root_sidecar_is_rebuilt_for_the_picture() {
    let page_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/_rels/page1.xml.rels".into(), page_rels.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "visio/pages/_rels/page1.xml.rels");
    assert!(
        out.contains(
            r#"<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/image" Target="../media/image1.png"/>"#
        ),
        "the rebuilt sidecar binds the picture: {out}"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.rel_target("visio/pages/page1.xml", "image").as_deref(),
        Some("visio/media/image1.png"),
        "the opener resolves the picture"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

// -- the local CodeRabbit round on the branch ------------------------------
//
// Findings from `coderabbit review` run locally over the branch after
// #533: seven fixed (each test below, or an extension of an existing
// one), one skipped — the malformed-tail-after-a-rels-root finding,
// which is the deliberate round-10 rule the document rels appends keep:
// whatever follows the root's closing tag stays as stored, chrome or
// not, so a defect that was already present stays visible instead of a
// rebuild quietly hiding it.

/// EOF at nonzero depth is a TRUNCATED manifest — the reader holds a
/// prefix of its declarations. The media pass's splice fails (no
/// closing tag) and used to fall back to the REBUILD, silently
/// replacing the truncated part with a canonical one built from the
/// prefix; the other passes rebuilt it too. The whole reader declines
/// now, as it already did for a stream that fails mid-way: the part
/// keeps its bytes and no windows part goes in. The picture's own part
/// and relationship are still the model's to write — into a package
/// whose manifest cannot declare them, so the new uncovered part is
/// REPORTED (the validator reads the prefix for diagnosis), the honest
/// outcome for a save the operator must repair, not one it hides.
#[test]
fn a_truncated_manifest_is_left_as_stored_through_a_save() {
    // A fixture with no windows part (so one being added would show),
    // its manifest truncated after the last declaration.
    let windows_override = "<Override PartName=\"/visio/windows.xml\" ContentType=\"application/vnd.ms-visio.windows+xml\"/>\n";
    let settled = SETTLED_MANIFEST.replace(windows_override, "");
    let ct = settled.strip_suffix("</Types>").unwrap();
    let bytes = package_under(ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct,
        "the truncated manifest keeps its bytes"
    );
    assert!(
        !zip_names(&saved)
            .iter()
            .any(|n| n.eq_ignore_ascii_case("visio/windows.xml")),
        "no windows part beside a manifest the writer cannot read"
    );
    assert_eq!(
        extract_part_bytes(&saved, "visio/media/image1.png"),
        b"picture 1",
        "the picture's part is still the model's to write"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.rel_target("visio/pages/page1.xml", "image").as_deref(),
        Some("visio/media/image1.png"),
        "and its relationship"
    );
    assert_eq!(
        rules(&validate_bytes(&bytes)),
        ["xml-malformed"],
        "the fixture's own defect, alone"
    );
    assert_eq!(
        rules(&validate_bytes(&saved)),
        ["opc-content-type-missing", "xml-malformed"],
        "the uncovered picture is reported beside it, not hidden"
    );
}

/// An attribute value the opener and the validator read NORMALIZED —
/// `Extension="p&#x6e;g"` is `png` to them. The writer kept the raw
/// reference: the media have-check read the extension undeclared and
/// added a second effective PNG Default, and a rebuild re-escaped the
/// entity a second time. The values are normalized on read now — a
/// settled save with the extension declared touches nothing, and a
/// rebuilding save re-emits the canonical spelling with the binding
/// intact.
#[test]
fn an_entity_spelled_extension_is_declared_and_normalizes_on_rebuild() {
    let declared = r#"<Default Extension="p&#x6e;g" ContentType="image/png"/>"#;
    // Settled: nothing to add, so nothing is rewritten.
    let ct = SETTLED_MANIFEST.replacen("</Types>", &format!("{declared}\n</Types>"), 1);
    let bytes = settled_package(&ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct,
        "the entity-spelled declaration reads as png; no second Default is added"
    );
    // Rebuilding (the windows addition): the re-emitted declaration is
    // the canonical spelling, not the entity re-escaped. The fixture
    // carries no windows Override, or the save would have nothing to
    // rebuild.
    let windows_override = "<Override PartName=\"/visio/windows.xml\" ContentType=\"application/vnd.ms-visio.windows+xml\"/>\n";
    let ct = SETTLED_MANIFEST.replace(windows_override, "").replacen(
        "</Types>",
        &format!("{declared}\n</Types>"),
        1,
    );
    let bytes = package_under(&ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "[Content_Types].xml");
    assert!(
        out.contains(r#"<Default Extension="png" ContentType="image/png"/>"#),
        "the rebuilt manifest carries the normalized spelling: {out}"
    );
    assert!(
        !out.contains("&#x6e;") && !out.contains("&amp;#x6e;"),
        "the entity is not re-emitted and not double-escaped: {out}"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "the opener types the picture after the rebuild"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// The writer's manifest reader collects declarations at ANY depth, as
/// the opener reads them; the VALIDATOR counts direct children of the
/// `Types` root only. A Default nested inside a wrapper element
/// thereby suppressed the media pass's addition — the save wrote the
/// picture and its relationship and left the part uncovered for
/// `dc validate`. The have-check counts direct children now, kinded by
/// the shared attribute rule as the validator does.
#[test]
fn a_nested_default_does_not_cover_the_picture_for_the_validator() {
    let nested = concat!(
        r#"<Wrap xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="png" ContentType="image/png"/></Wrap>"#
    );
    let ct = SETTLED_MANIFEST.replacen("</Types>", &format!("{nested}</Types>"), 1);
    let bytes = settled_package(&ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct.replacen(
            "</Types>",
            r#"<Default Extension="png" ContentType="image/png"/></Types>"#,
            1,
        ),
        "a DIRECT Default is spliced in beside the nested one: {}",
        extract_part(&saved, "[Content_Types].xml")
    );
    let diags = validate_bytes(&saved);
    assert!(
        diags.is_empty(),
        "the validator counts the direct child: {diags:?}"
    );
}

/// A stored sidecar that does not decode as UTF-8 was spliced through
/// a LOSSY read: the bytes it could not read came back as replacement
/// characters while the splice reported success — a byte-preserving
/// operation changing bytes outside its insertion. The splice requires
/// lossless text now; anything else takes the rebuild.
#[test]
fn a_sidecar_that_does_not_decode_is_rebuilt_not_lossily_spliced() {
    let page_rels: Vec<u8> = [
        &b"<!-- \xFF a note -->"[..],
        b"\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n",
        b"</Relationships>",
    ]
    .concat();
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/_rels/page1.xml.rels".into(), page_rels),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    let out = extract_part_bytes(&saved, "visio/pages/_rels/page1.xml.rels");
    assert!(
        !String::from_utf8_lossy(&out).contains('\u{FFFD}'),
        "no replacement characters in a byte-preserving splice's output: {}",
        String::from_utf8_lossy(&out)
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.rel_target("visio/pages/page1.xml", "image").as_deref(),
        Some("visio/media/image1.png"),
        "the rebuild binds the picture"
    );
}

/// #490 step 1, refined by the round: a prefixed declaration resolves
/// through the bindings active WHERE IT SITS. A wrapper that rebinds
/// the prefix to a foreign namespace takes it away from everything
/// inside — resolving through the root's declarations alone read the
/// wrapper's `<ct:Default>` as this namespace's and let a foreign
/// declaration overwrite the real one in the opener's maps.
#[test]
fn a_wrapper_rebinding_the_prefix_takes_it_away_from_the_declaration() {
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types">
<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<ct:Default Extension="png" ContentType="image/png"/>
<w:Wrap xmlns:w="urn:example:wrap" xmlns:ct="urn:example:foreign"><ct:Default Extension="png" ContentType="image/x-foreign"/></w:Wrap>
</ct:Types>"#;
    let bytes = package_under(ct);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "the wrapper's rebinding takes the prefix away; the real Default stands"
    );
}

// -- the second local CodeRabbit round on the branch -------------------------
//
// The WRITER's manifest reader resolves each declaration through the
// bindings active where it sits (the opener's gained the same rule in
// `16ae0f8`); the shared reader declines an undecodable manifest
// instead of reading it lossily; the media splice no longer waits on
// the rebuild's stricter refusal; one Default per extension survives a
// rebuild; and an entry under a foreign rels root no longer passes for
// binding a picture the opener cannot resolve through that root.

/// The writer's manifest reader resolves each declaration through the
/// bindings active WHERE IT SITS — the mirror of the opener's scope
/// rule. Resolving through the root's declarations alone collected a
/// wrapper's foreign `<ct:Default>` as this namespace's, so a save
/// that REBUILT the manifest (the windows addition) re-emitted the
/// foreign declaration over the real one.
#[test]
fn a_wrapper_rebinding_does_not_reach_a_rebuilt_manifest() {
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types">
<ct:Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<ct:Default Extension="png" ContentType="image/png"/>
<ct:Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<ct:Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<ct:Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
<w:Wrap xmlns:w="urn:example:wrap" xmlns:ct="urn:example:foreign"><ct:Default Extension="png" ContentType="image/x-foreign"/></w:Wrap>
</ct:Types>"#;
    let bytes = package_under(ct);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "the rebuild carries the real Default, not the wrapper's foreign one"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// A manifest that does not decode as UTF-8 is left as stored by every
/// pass. The media pass had the gate; the shared reader's LOSSY read
/// let the windows addition rebuild an undecodable manifest from the
/// replacement characters it decoded into.
#[test]
fn an_undecodable_manifest_is_left_as_stored_when_the_save_wants_a_windows_part() {
    let no_windows = SETTLED_MANIFEST.replace(
        "<Override PartName=\"/visio/windows.xml\" ContentType=\"application/vnd.ms-visio.windows+xml\"/>\n",
        "",
    );
    let (decl, rest) = no_windows.split_once('\n').unwrap();
    let mut ct = Vec::new();
    ct.extend_from_slice(decl.as_bytes());
    ct.extend_from_slice(b"\n<!-- \xFF a note -->");
    ct.extend_from_slice(rest.as_bytes());
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.clone()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
    ]);
    let before = rules(&validate_bytes(&bytes));
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part_bytes(&saved, "[Content_Types].xml"),
        ct,
        "the undecodable manifest is left as stored"
    );
    assert!(
        !zip_names(&saved).iter().any(|n| n.contains("windows")),
        "no windows part goes in without the declaration the pass cannot add: {:?}",
        zip_names(&saved)
    );
    assert_eq!(rules(&validate_bytes(&saved)), before);
}

/// A picture whose id a stored entry under a FOREIGN rels root carries
/// — a child declaring its own binding to the OPC relationships
/// namespace, which the writer's reader collects — passed for already
/// bound, so the no-op left the sidecar exactly as unresolvable as it
/// was: the opener reads nothing under a root it does not recognize.
/// Only a root the splice appends in front of counts as binding now;
/// everything else takes the rebuild, which re-emits the entry under
/// the canonical root.
#[test]
fn a_relationship_under_a_foreign_root_is_rewritten() {
    let page_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<r:Relationships xmlns:r="urn:example:foreign">
<opcr:Relationship xmlns:opcr="http://schemas.openxmlformats.org/package/2006/relationships" Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/image" Target="../media/image1.png"/>
</r:Relationships>"#;
    let bytes = build_pkg(vec![
        (
            "[Content_Types].xml".into(),
            content_types(false).into_bytes(),
        ),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        ("visio/pages/_rels/page1.xml.rels".into(), page_rels.into()),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "visio/pages/_rels/page1.xml.rels");
    assert!(
        out.contains(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#
        ),
        "the root is the canonical one the opener reads: {out}"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.rel_target("visio/pages/page1.xml", "image").as_deref(),
        Some("visio/media/image1.png"),
        "the rebuilt sidecar binds the picture where the opener reads it"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// A manifest with a NESTED INCOMPLETE declaration — binds nothing, so
/// #532's reader declines the whole manifest — still takes the media
/// splice: the splice rewrites nothing of what is stored, so the
/// refusal the REBUILD needs does not apply to it. Declining the
/// splice for the rebuild's sake took the Default away from a picture
/// the pass never needed to touch the offending declaration for.
#[test]
fn a_nested_incomplete_declaration_does_not_block_the_media_splice() {
    let nested = concat!(
        r#"<Wrap xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="bmp"/></Wrap>"#
    );
    let ct = SETTLED_MANIFEST.replacen("</Types>", &format!("{nested}</Types>"), 1);
    let bytes = settled_package(&ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct.replacen("</Types>", &format!("{PNG_DEFAULT}</Types>"), 1),
        "the Default is spliced; the nested declaration keeps its bytes"
    );
    let diags = validate_bytes(&saved);
    assert!(
        diags.is_empty(),
        "the validator counts the direct child: {diags:?}"
    );
}

/// One Default per extension in a rebuilt manifest: the media pass
/// splices a DIRECT png Default beside a NESTED one the manifest
/// carries, and a rebuild from both emitted them as siblings — a
/// declaration shape OPC reserves one of per extension. The direct
/// child owns the extension; the nested one gives way, whatever their
/// document order.
#[test]
fn a_nested_default_gives_way_to_the_direct_one_in_a_rebuild() {
    let nested = concat!(
        r#"<Wrap xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="png" ContentType="image/x-nested"/></Wrap>"#
    );
    let ct = SETTLED_MANIFEST
        .replace(
            "<Override PartName=\"/visio/windows.xml\" ContentType=\"application/vnd.ms-visio.windows+xml\"/>\n",
            "",
        )
        .replacen("</Types>", &format!("{nested}</Types>"), 1);
    let bytes = package_under(&ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "[Content_Types].xml");
    assert_eq!(
        out.matches(r#"Extension="png""#).count(),
        1,
        "one Default for the extension, not nested and direct as siblings: {out}"
    );
    assert!(
        out.contains(r#"<Default Extension="png" ContentType="image/png"/>"#),
        "the DIRECT child's binding is the one kept: {out}"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "the opener types the picture after the rebuild"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// A Default whose `ContentType` VALUE is empty is not usable cover:
/// the opener types the picture `Some("")` — not `image/png` — and the
/// validator counts the part covered, so the have-check's suppression
/// shipped the useless declaration unchanged with validate green. Only
/// a declaration carrying a non-empty ContentType suppresses the
/// addition (the case-insensitive complete spellings are the loop in
/// `a_declared_extension_is_recognized_in_its_stored_spelling`); the
/// empty one keeps its bytes beside the Default spliced in, both
/// readers take the last of the pair, and the next manifest rebuild
/// keeps the one that binds.
#[test]
fn an_empty_content_type_default_does_not_cover_the_picture() {
    let empty = r#"<Default Extension="png" ContentType=""/>"#;
    let ct = SETTLED_MANIFEST.replacen("</Types>", &format!("{empty}\n</Types>"), 1);
    let bytes = settled_package(&ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct.replacen("</Types>", &format!("{PNG_DEFAULT}</Types>"), 1),
        "the empty declaration does not suppress the real one"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "the opener takes the spliced Default over the empty one"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

// -- the PR review rounds on the branch --------------------------------------
//
// Six inline comments on the PR: the have-check counts what the OPENER
// binds; the opener takes a DIRECT declaration over a nested one for
// the same key; the writer's reader declines a present-but-undecodable
// attribute; one Override per part and the last nested binding per
// extension survive a rebuild; and NsScopes indexes its active
// bindings by prefix.

/// An UNPREFIXED direct Default under a FOREIGN default namespace is
/// what the OPENER binds — its bare-name lenience — so a `custom.png`
/// part it types opens typed. Counting the declaration absent (the
/// have-check required the OPC namespace) added `image/png` beside it,
/// and the later declaration retyped every png part the open before
/// the save typed differently. The opener's binding is what the pass
/// preserves now: the manifest keeps its bytes, the picture part and
/// relationship are still written, and the parts the declaration does
/// not cover stay reported.
#[test]
fn a_foreign_namespaced_default_still_declares_for_the_opener() {
    let foreign = r#"<Default xmlns="urn:example:other" Extension="png" ContentType="application/x-private-png"/>"#;
    let ct = SETTLED_MANIFEST.replacen("</Types>", &format!("{foreign}\n</Types>"), 1);
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.clone().into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        (
            "custom.png".into(),
            b"a png part the package came with".to_vec(),
        ),
    ]);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct,
        "the opener's binding is preserved; no Default is added beside it"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("custom.png").as_deref(),
        Some("application/x-private-png"),
        "the part the package came with keeps the type the opener gave it"
    );
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("application/x-private-png"),
        "one Default for the extension: the inserted picture rides the stored binding"
    );
    // #490 step 3: the validator's parse retired onto the opener's
    // scan, so it reads the bare-name binding too — the png parts are
    // COVERED for all three readers now, where this reader used to
    // count OPC-namespaced direct children only and report both as
    // missing. The divergence was the defect; the shared reading is
    // the fix, not a silent retype (the binding never changed — the
    // readers now agree on it).
    assert!(
        validate_bytes(&saved).is_empty(),
        "the package is clean under the one shared reading: {:?}",
        validate_bytes(&saved)
    );
}

/// A NESTED declaration may not retype a DIRECT one in the opener's
/// maps: the map insert is last-wins, so a wrapper's `Override` for a
/// part a direct child declares replaced it — and where the package's
/// main part is found by its type, the open failed. The direct child
/// is the spec-conformant declaration; it owns the key whatever the
/// document order. Nested ones keep their last-wins among themselves.
#[test]
fn a_nested_declaration_cannot_retype_a_direct_one_for_the_opener() {
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="png" ContentType="image/png"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Wrap xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Override PartName="/visio/document.xml" ContentType="application/xml"/>
<Default Extension="png" ContentType="image/x-foreign"/>
</Wrap>
</Types>"#
        .to_string();
    let bytes = package_under(&ct);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/document.xml").as_deref(),
        Some("application/vnd.ms-visio.drawing.main+xml"),
        "the direct Override owns the part; the nested one cannot retype it"
    );
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "the direct Default owns the extension likewise"
    );
}

/// The same direct-child precedence on the WRITE side, where it is one
/// Override per part in a rebuild: a wrapper's `Override` for a part a
/// direct child declares was collected beside it, and the rebuild
/// wrote both — a shape OPC reserves one of, with the content type on
/// reopen decided by the reader's map order.
#[test]
fn a_nested_override_gives_way_to_the_direct_one_in_a_rebuild() {
    let nested = concat!(
        r#"<Wrap xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Override PartName="/visio/pages/page1.xml" ContentType="application/xml"/></Wrap>"#
    );
    let ct = SETTLED_MANIFEST
        .replace(
            "<Override PartName=\"/visio/windows.xml\" ContentType=\"application/vnd.ms-visio.windows+xml\"/>\n",
            "",
        )
        .replacen("</Types>", &format!("{nested}</Types>"), 1);
    let bytes = package_under(&ct);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "[Content_Types].xml");
    assert_eq!(
        out.matches(r#"PartName="/visio/pages/page1.xml""#).count(),
        1,
        "one Override for the part, not nested and direct as siblings: {out}"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/pages/page1.xml").as_deref(),
        Some("application/vnd.ms-visio.page+xml"),
        "the direct child's binding is the one kept"
    );
}

/// #490 step 3: a declaration at ANY depth covers its part for the
/// VALIDATOR too — the opener's and the writer's readers always read
/// it that way, and the validator's own parse used to stop at direct
/// children, reporting a part covered only by a nested declaration as
/// uncovered. All three reads are the one scan now. The repair
/// rebuild keeps its whole-stream `ct_rebuildable` refusal: nested
/// markup is not something the canonical serializer re-emits, so the
/// coverage repair declines, the manifest keeps its bytes, and the
/// genuinely uncovered part stays an honest report.
#[test]
fn a_declaration_at_any_depth_covers_its_part_for_the_validator() {
    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Wrap><Inner>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
</Inner></Wrap>
</Types>"#;
    let bytes = build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), DOC_RELS.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into_bytes(),
        ),
        ("visio/pages/page1.xml".into(), PAGE1.into()),
        (
            "custom.dat".into(),
            b"an uncovered part the repair would want to cover".to_vec(),
        ),
    ]);
    assert!(
        !report_has_part(&bytes, "visio/pages/page1.xml"),
        "the depth-3 declaration covers page1: {:?}",
        validate_bytes(&bytes)
    );
    assert!(
        report_has_part(&bytes, "custom.dat"),
        "the genuinely uncovered part stays reported: {:?}",
        validate_bytes(&bytes)
    );
    // Opener parity on the same declaration.
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&bytes)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/pages/page1.xml").as_deref(),
        Some("application/vnd.ms-visio.page+xml"),
        "the opener binds the nested declaration, as it always has"
    );
    // The repair rebuild refuses the whole stream (nested markup) —
    // the manifest keeps its bytes and the gap stays reported.
    let (fixed, applied) = repair_package(&bytes);
    assert!(
        !applied
            .iter()
            .any(|r| r.rule_id.starts_with("opc-content-type")),
        "no manifest repair fires on a nested-declaration manifest: {applied:?}"
    );
    assert_eq!(
        extract_part(&fixed, "[Content_Types].xml"),
        ct,
        "the manifest keeps its original bytes, wrapper and all"
    );
    assert!(
        report_has_part(&fixed, "custom.dat"),
        "the coverage error stands: {:?}",
        validate_bytes(&fixed)
    );
}

/// Whether the package's diagnostics report an `opc-content-type-missing`
/// for one part.
fn report_has_part(bytes: &[u8], part: &str) -> bool {
    validate_bytes(bytes)
        .iter()
        .any(|d| d.rule_id == "opc-content-type-missing" && d.part.eq_ignore_ascii_case(part))
}

/// A PRESENT attribute that does not decode is not an absent one: the
/// writer's reader read `.ok()`, so `Extension="&unknown;"` looked
/// missing and a `<Default … PartName=… ContentType=…/>` was kinded an
/// Override — one the opener never makes — for a rebuild to write over
/// the part's real declaration. Such a manifest is declined whole now
/// and left as stored.
#[test]
fn an_undecodable_attribute_leaves_the_manifest_as_stored() {
    let broken = concat!(
        r#"<Default Extension="&unknown;" PartName="/visio/document.xml""#,
        r#" ContentType="application/xml"/>"#
    );
    let ct = SETTLED_MANIFEST
        .replace(
            "<Override PartName=\"/visio/windows.xml\" ContentType=\"application/vnd.ms-visio.windows+xml\"/>\n",
            "",
        )
        .replacen("</Types>", &format!("{broken}</Types>"), 1);
    let bytes = package_under(&ct);
    let before = rules(&validate_bytes(&bytes));
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct,
        "the manifest is left as stored; nothing is rebuilt from a declaration the bytes do not settle"
    );
    assert!(
        !zip_names(&saved).iter().any(|n| n.contains("windows")),
        "no windows part goes in without the declaration the pass cannot add"
    );
    assert_eq!(rules(&validate_bytes(&saved)), before);
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/document.xml").as_deref(),
        Some("application/vnd.ms-visio.drawing.main+xml"),
        "the part's real declaration stands for the opener"
    );
}

/// One Default per extension among NESTED declarations too: `bmp` and
/// `BMP` fold to one key, and a rebuild collected both — the guard
/// only knew direct-versus-nested. Among nested ones alone the LAST
/// binding wins, as the opener's map takes it, keeping its own
/// spelling (#481's verbatim rule; the rebuild no longer normalizes
/// the case a declaration was written in).
#[test]
fn nested_defaults_for_one_extension_rebuild_as_one() {
    let nested = concat!(
        r#"<Wrap xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="bmp" ContentType="image/x-first"/>"#,
        r#"<Default Extension="BMP" ContentType="image/x-second"/></Wrap>"#
    );
    let ct = SETTLED_MANIFEST
        .replace(
            "<Override PartName=\"/visio/windows.xml\" ContentType=\"application/vnd.ms-visio.windows+xml\"/>\n",
            "",
        )
        .replacen("</Types>", &format!("{nested}</Types>"), 1);
    let bytes = package_under(&ct);
    let doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "[Content_Types].xml");
    assert_eq!(
        out.matches("Extension=\"").count(),
        2, // rels + the extension's one Default
        "one Default for the extension, whatever the case it was spelled in: {out}"
    );
    // The survivor keeps its OWN spelling (#481's verbatim rule — the
    // rebuild no longer normalizes the case a declaration was written
    // in; CodeRabbit round): the last nested binding was `BMP`.
    assert!(
        out.contains(r#"<Default Extension="BMP" ContentType="image/x-second"/>"#),
        "the LAST nested binding is the one kept, spelling intact: {out}"
    );
}

/// CodeRabbit on #481: when the extension's DIRECT declarations
/// already carry a DIFFERENT non-empty type and the last binding is
/// empty, the pass used to splice the media Default beside it —
/// leaving the extension contested after the save. The picture's own
/// Override covers it instead, and the deliberate type keeps typing
/// the extension's other parts.
#[test]
fn a_picture_of_an_extension_deliberately_typed_foreign_gets_an_override() {
    let ct = SETTLED_MANIFEST.replacen(
        "</Types>",
        concat!(
            r#"<Default Extension="png" ContentType="application/octet-stream"/>"#,
            "\n",
            r#"<Default Extension="PNG" ContentType=""/>"#,
            "\n</Types>",
        ),
        1,
    );
    let bytes = settled_package(&ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    let out = extract_part(&saved, "[Content_Types].xml");
    assert!(
        !out.contains(PNG_DEFAULT),
        "no third Default disputing the extension's own word: {out}"
    );
    assert!(
        out.contains(r#"<Override PartName="/visio/media/image1.png" ContentType="image/png"/>"#),
        "the picture is covered by its own Override: {out}"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "the Override types the picture"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

/// The LAST direct binding for the extension decides — the opener's
/// map is last-wins, so a usable `Extension="png"` followed by an
/// empty `Extension="PNG"` leaves the extension typed `Some("")`. The
/// have-check stopped at the FIRST match, counted the extension
/// covered, and suppressed the addition — the picture shipped typed
/// `""`. The final binding is what the check reads now.
#[test]
fn a_later_empty_binding_empties_an_earlier_usable_one() {
    let ct = SETTLED_MANIFEST.replacen(
        "</Types>",
        concat!(
            r#"<Default Extension="png" ContentType="image/png"/>"#,
            "\n",
            r#"<Default Extension="PNG" ContentType=""/>"#,
            "\n</Types>",
        ),
        1,
    );
    let bytes = settled_package(&ct);
    let mut doc = vsdx::parse::parse_bytes(&bytes).unwrap();
    push_picture(&mut doc, 1, "png");
    let saved = save_doc(&doc);
    assert_eq!(
        extract_part(&saved, "[Content_Types].xml"),
        ct.replacen("</Types>", &format!("{PNG_DEFAULT}</Types>"), 1),
        "the final binding is empty, so the real Default is added"
    );
    let pkg = vsdx::opc::Package::from_reader(std::io::Cursor::new(&saved)).unwrap();
    assert_eq!(
        pkg.content_type_of("visio/media/image1.png").as_deref(),
        Some("image/png"),
        "the spliced Default is the last one; the opener takes it"
    );
    let diags = validate_bytes(&saved);
    assert!(diags.is_empty(), "the saved package is clean: {diags:?}");
}

// ---------------------------------------------------------------------------
// #497 — the reference-integrity layer: ref-formula-parse,
// ref-connects-target-missing, ref-cell-unresolved
// ---------------------------------------------------------------------------

/// A full package with one local master: `page1`/`master1` knobs on
/// top of the default wiring (the pages rels stay canonical).
fn pkg_with_master(page1: &str, master1: &str) -> Vec<u8> {
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='M' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
</Relationships>"#;
    let ct = content_types(false)
        .replace(
            "</Types>",
            r#"<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/>
<Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/></Types>"#,
        );
    build_pkg(vec![
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), ROOT_RELS.into()),
        ("visio/document.xml".into(), DOCUMENT.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), PAGES.into()),
        (
            "visio/pages/_rels/pages.xml.rels".into(),
            pages_rels(false).into(),
        ),
        ("visio/pages/page1.xml".into(), page1.into()),
        ("visio/masters/masters.xml".into(), masters.into()),
        (
            "visio/masters/_rels/masters.xml.rels".into(),
            masters_rels.into(),
        ),
        ("visio/masters/master1.xml".into(), master1.into()),
    ])
}

#[test]
fn ref_formula_parse_reports_page_shape_and_master_cells() {
    // A malformed formula in a page shape and in a master each report,
    // warning (the opener tolerates an unparseable formula by serving
    // the cached value). Healthy formulas, the `Inh` / `No Formula`
    // sentinels, and an empty F never report.
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25' F='Width*2'/>
  <Cell N='PinY' V='5.5' F='Inh'/>
  <Cell N='Width' V='2' F='No Formula'/>
  <Cell N='Height' V='1'/>
</Shape>
<Shape ID='2' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='2.25'/><Cell N='PinY' V='2.5'/>
  <Cell N='Width' V='1' F='Width*'/>
  <Cell N='Height' V='1'/>
</Shape>
</Shapes>
</PageContents>"#;
    let master1 = r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='1'/><Cell N='PinY' V='1'/>
  <Cell N='Width' V='1'/>
  <Cell N='Height' V='1' F='Height('/>
</Shape>
</Shapes>
</MasterContents>"#;
    let diags = validate_bytes(&pkg_with_master(page1, master1));
    let parse: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "ref-formula-parse")
        .collect();
    assert_eq!(parse.len(), 2, "got: {diags:?}");
    assert!(parse.iter().all(|d| d.severity == Severity::Warning));
    // The page-shape diagnostic names the page part, the shape, and
    // the cell; the master diagnostic names the master part.
    let page_diag = parse
        .iter()
        .find(|d| d.part == "visio/pages/page1.xml")
        .unwrap();
    assert!(page_diag.message.contains("shape 2"), "got: {page_diag:?}");
    assert!(
        page_diag.message.contains("cell Width"),
        "got: {page_diag:?}"
    );
    let master_diag = parse
        .iter()
        .find(|d| d.part == "visio/masters/master1.xml")
        .unwrap();
    assert!(
        master_diag.message.contains("cell Height"),
        "got: {master_diag:?}"
    );
    // The healthy formula and both sentinels stayed silent.
    assert_eq!(rules(&diags), ["ref-formula-parse", "ref-formula-parse"]);
}

#[test]
fn ref_connects_target_missing_reports_missing_shapes_and_cells() {
    // A healthy Connect row (both shapes exist, the cells resolve — a
    // 1-D connector's own BeginX and the target's Connection row)
    // stays clean; a row naming a shape the page does not carry and a
    // row naming a real shape through a cell it does not have each
    // report, warning (the connector still draws).
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='BeginX' V='0' F='PAR(PNT(Sheet.2!Connections.X1,Sheet.2!Connections.Y1))'/>
</Shape>
<Shape ID='2' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='2.25'/><Cell N='PinY' V='2.5'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Section N='Connection'>
    <Row T='Connection' IX='0'><Cell N='X' V='0.5'/><Cell N='Y' V='0'/></Row>
  </Section>
</Shape>
</Shapes>
<Connects>
<Connect FromSheet='1' FromCell='BeginX' ToSheet='2' ToCell='Connections.X1'/>
<Connect FromSheet='99' FromCell='BeginX' ToSheet='2' ToCell='Connections.X1'/>
<Connect FromSheet='1' FromCell='BeginX' ToSheet='2' ToCell='NoSuchCell'/>
</Connects>
</PageContents>"#;
    let diags = validate_bytes(&pkg_bytes(&Pkg {
        page1,
        ..Pkg::default()
    }));
    let connects: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "ref-connects-target-missing")
        .collect();
    assert_eq!(connects.len(), 2, "got: {diags:?}");
    assert!(connects.iter().all(|d| d.severity == Severity::Warning));
    assert!(
        connects.iter().any(|d| d.message.contains("FromSheet 99")),
        "got: {connects:?}"
    );
    assert!(
        connects
            .iter()
            .any(|d| d.message.contains("ToCell NoSuchCell")),
        "got: {connects:?}"
    );
    // The healthy first row named no diagnostic, and the formulas'
    // own Sheet.2!Connections.X1 references resolve.
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.rule_id != "ref-connects-target-missing")
            .count(),
        0,
        "got: {diags:?}"
    );
}

#[test]
fn the_tracked_connectors_drawing_carries_no_connects_or_reference_diagnostics() {
    // The tracked Visio-authored drawing (real Connects rows through
    // control handles and connection points, master-inherited
    // endpoints) — the healthy-connectors half of the #497 harness.
    // The fixture must LOAD AND PARSE (no io-read/zip-open/
    // parse-failed): a vacuous pass over a file the validator never
    // opened proves nothing.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/imported/connectors1.vsdx");
    let diags = validate_path(&path);
    // The fixture must load and parse CLEANLY — any error-severity
    // diagnostic (io-read, zip-open, parse-failed, xml-malformed)
    // means the reference rules never really ran, and the gate must
    // not pass vacuously.
    assert!(
        !diags.iter().any(|d| d.severity == Severity::Error),
        "the fixture did not load and parse cleanly: {diags:?}"
    );
    assert!(
        diags.iter().all(|d| {
            !matches!(
                d.rule_id,
                "ref-connects-target-missing" | "ref-formula-parse" | "ref-cell-unresolved"
            )
        }),
        "got: {diags:?}"
    );
}

#[test]
fn ref_cell_unresolved_reports_missing_sheets_and_rows() {
    // `Sheet.9!Width` names a shape no page carries; `User.Absent`
    // names a row the shape's whole inheritance chain lacks — both
    // report, warning. The inherited `User.Inherited` (the row lives
    // on the master the shape instantiates) and the sheet-qualified
    // `Sheet.2!Width` stay clean.
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' Master='7' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25' F='User.Inherited+1'/>
  <Cell N='PinY' V='5.5' F='Sheet.9!Width'/>
  <Cell N='Width' V='2' F='User.Absent'/>
  <Cell N='Height' V='1' F='Sheet.2!Width'/>
</Shape>
<Shape ID='2' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='2.25'/><Cell N='PinY' V='2.5'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
</Shape>
</Shapes>
</PageContents>"#;
    let master1 = r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='1'/><Cell N='PinY' V='1'/>
  <Cell N='Width' V='1'/><Cell N='Height' V='1'/>
  <Section N='User'>
    <Row N='Inherited'><Cell N='Value' V='5'/></Row>
  </Section>
</Shape>
</Shapes>
</MasterContents>"#;
    let diags = validate_bytes(&pkg_with_master(page1, master1));
    let unresolved: Vec<_> = diags
        .iter()
        .filter(|d| d.rule_id == "ref-cell-unresolved")
        .collect();
    assert_eq!(unresolved.len(), 2, "got: {diags:?}");
    assert!(unresolved.iter().all(|d| d.severity == Severity::Warning));
    assert!(
        unresolved
            .iter()
            .any(|d| d.message.contains("Sheet.9!Width")),
        "got: {unresolved:?}"
    );
    assert!(
        unresolved.iter().any(|d| d.message.contains("User.Absent")),
        "got: {unresolved:?}"
    );
    // The inherited row and the healthy sheet-qualified reference
    // stayed silent.
    assert_eq!(
        rules(&diags),
        ["ref-cell-unresolved", "ref-cell-unresolved"],
        "got: {diags:?}"
    );
}

#[test]
fn the_tracked_corpus_carries_no_reference_integrity_diagnostics() {
    // The #497 harness gate over the tracked corpus (the corpus.rs
    // subset's stride: the blank starter plus a deterministic stencil
    // slice, plus the tracked imported drawings — the Connects-bearing
    // witnesses among them): every shipped reference stays clean under
    // the three reference rules. Bounded runtime like the round-trip
    // subset; the full-catalog recipe stays
    // `cargo test -p vsdx --release --test validate
    // shipped_corpus -- --ignored`-style, run locally.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![root.join("../dc-core/assets/blank.vsdx")];
    let imported = root.join("../../corpus/imported");
    let mut drawings: Vec<_> = std::fs::read_dir(&imported)
        .expect("imported corpus directory")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "vsdx"))
        .collect();
    drawings.sort();
    files.extend(drawings);
    let stencils = root.join("../dc-ui/assets/stencils");
    let mut vssx: Vec<_> = std::fs::read_dir(&stencils)
        .expect("stencil catalog directory")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "vssx"))
        .collect();
    vssx.sort();
    assert!(vssx.len() > 300, "expected the full #87 catalog");
    files.extend(vssx.into_iter().step_by(19));
    let mut diags: Vec<String> = Vec::new();
    for f in &files {
        let ds = validate_path(f);
        // Every fixture must load and parse CLEANLY — any
        // error-severity diagnostic (io-read, zip-open, parse-failed,
        // xml-malformed) means the reference rules never really ran
        // for it, and the gate must not pass vacuously.
        let broken: Vec<String> = ds
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| format!("{}: {}: {}", f.display(), d.rule_id, d.message))
            .collect();
        assert!(broken.is_empty(), "fixtures failed to parse: {broken:#?}");
        diags.extend(
            ds.iter()
                .filter(|d| {
                    matches!(
                        d.rule_id,
                        "ref-formula-parse" | "ref-connects-target-missing" | "ref-cell-unresolved"
                    )
                })
                .map(|d| format!("{}: {}: {}", f.display(), d.rule_id, d.message)),
        );
    }
    assert!(
        diags.is_empty(),
        "the shipped corpus carries reference diagnostics: {diags:#?}"
    );
}

#[test]
#[ignore = "full-catalog twin (release recipe); the strided subset runs by default"]
fn full_catalog_carries_no_reference_integrity_diagnostics() {
    // The strided gate above missed whole stencils before (#670
    // review: shprec's `0FT 3.8E-13IN` compound literal), so the
    // grammar-sensitive rules get the full-catalog twin — same
    // release recipe as the round-trip twin:
    // `cargo test -p vsdx --release --test validate
    // full_catalog_carries_no_reference -- --ignored`.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![root.join("../dc-core/assets/blank.vsdx")];
    let imported = root.join("../../corpus/imported");
    let mut drawings: Vec<_> = std::fs::read_dir(&imported)
        .expect("imported corpus directory")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "vsdx"))
        .collect();
    drawings.sort();
    files.extend(drawings);
    let stencils = root.join("../dc-ui/assets/stencils");
    let mut vssx: Vec<_> = std::fs::read_dir(&stencils)
        .expect("stencil catalog directory")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "vssx"))
        .collect();
    vssx.sort();
    assert!(vssx.len() > 300, "expected the full #87 catalog");
    files.extend(vssx);
    let mut diags: Vec<String> = Vec::new();
    for f in &files {
        let ds = validate_path(f);
        let broken: Vec<String> = ds
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| format!("{}: {}: {}", f.display(), d.rule_id, d.message))
            .collect();
        assert!(broken.is_empty(), "fixtures failed to parse: {broken:#?}");
        diags.extend(
            ds.iter()
                .filter(|d| {
                    matches!(
                        d.rule_id,
                        "ref-formula-parse" | "ref-connects-target-missing" | "ref-cell-unresolved"
                    )
                })
                .map(|d| format!("{}: {}: {}", f.display(), d.rule_id, d.message)),
        );
    }
    assert!(
        diags.is_empty(),
        "the shipped corpus carries reference diagnostics: {diags:#?}"
    );
}
