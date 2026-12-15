//! #32 W0 round-trip coverage: the corpus data-linked drawing
//! (`corpus/imported/visio_basic_flowchart_test.vsdx`, owner-authored
//! in Visio 2016 against the workbook/CSV beside it) carries live
//! Visio-authored parts under `visio/data/` — `recordsets.xml`,
//! `recordset1.xml`, `connections.xml` plus the recordsets rels. W0
//! pins the part schema (the `Analysis/data-linking-parts.md` note)
//! and locks today's behavior into the harness: the parts ride as
//! unmodeled, byte-equal passthrough parts through parse → write →
//! parse. When W2's authoring work models them, this test is where
//! that stance gets consciously upgraded, not silently dropped.

use std::path::Path;

#[test]
fn data_linked_corpus_round_trips_with_data_parts_verbatim() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/imported/visio_basic_flowchart_test.vsdx");
    let doc = vsdx::parse::parse(&path).expect("the corpus drawing parses");

    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("roundtrip.vsdx");
    vsdx::write::save(&doc, &out).unwrap();

    // The `dc roundtrip --verify` contract: part inventory equality,
    // canonical XML of re-serialized parts, byte equality of
    // untouched parts, model and render equality.
    dc::roundtrip::verify_roundtrip(&doc, &path, &out).expect("round-trip verifies");

    // The data parts by exact name: present after the round-trip and
    // byte-equal to the source (verbatim passthrough, W0's stance),
    // and not claimed by the modeled set — a write-path change that
    // drops, mangles, or half-models them fails here.
    let written = vsdx::Package::open(&out).unwrap();
    let modeled = vsdx::write::modeled_parts(&doc);
    for part in [
        "visio/data/recordsets.xml",
        "visio/data/recordset1.xml",
        "visio/data/connections.xml",
        "visio/data/_rels/recordsets.xml.rels",
    ] {
        let src = doc
            .package
            .as_ref()
            .unwrap_or_else(|| panic!("source package attached"))
            .part(part)
            .unwrap_or_else(|| panic!("source carries {part}"));
        let dst = written
            .part(part)
            .unwrap_or_else(|| panic!("round-trip keeps {part}"));
        assert_eq!(src, dst, "{part} rides verbatim (byte-equal)");
        assert!(
            !modeled.iter().any(|m| m == part),
            "{part} is unmodeled in W0; modeling it is W2 work"
        );
    }
}
