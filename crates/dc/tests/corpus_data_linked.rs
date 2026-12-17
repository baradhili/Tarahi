//! #32 data-linking round-trip coverage: the corpus data-linked
//! drawing (`corpus/imported/visio_basic_flowchart_test.vsdx`,
//! owner-authored in Visio 2016 against the workbook/CSV beside it)
//! carries live Visio-authored parts under `visio/data/` —
//! `recordsets.xml`, `recordset1.xml`, `connections.xml` plus the
//! recordsets rels. W0 locked the byte-equal-unmodeled passthrough
//! stance; W2.3 is the conscious upgrade the note reserved this test
//! for: the container and its ADO cache are now MODELED — re-serialized
//! from the model and verified by canonical-XML equality — while
//! `connections.xml` (W3.3's source definitions) and the rels wiring
//! stay verbatim, unmodeled.

use std::path::Path;

#[test]
fn data_linked_corpus_round_trips_with_the_data_parts_modeled() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/imported/visio_basic_flowchart_test.vsdx");
    let doc = vsdx::parse::parse(&path).expect("the corpus drawing parses");

    // The W2.3 upgrade's precondition: the parts parsed into the
    // model at all (a reader regression here degrades them to
    // unmodeled passthrough silently otherwise).
    let data = doc
        .data_parts
        .as_ref()
        .expect("the corpus data parts are modeled");
    assert_eq!(data.part, "visio/data/recordsets.xml");
    let cache = data
        .caches
        .iter()
        .find(|c| c.part == "visio/data/recordset1.xml")
        .expect("the corpus ADO cache is modeled");

    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("roundtrip.vsdx");
    vsdx::write::save(&doc, &out).unwrap();

    // The `dc roundtrip --verify` contract: part inventory equality,
    // canonical XML of re-serialized parts, byte equality of
    // untouched parts, model and render equality.
    dc::roundtrip::verify_roundtrip(&doc, &path, &out).expect("round-trip verifies");

    let written = vsdx::Package::open(&out).unwrap();
    let modeled = vsdx::write::modeled_parts(&doc);
    let src_pkg = doc.package.as_ref().expect("source package attached");

    // The modeled pair: claimed by the modeled set, re-serialized
    // (NOT the source bytes — a copy would mean the model was
    // bypassed), and canonically equal to what Visio authored —
    // Checksum, ConnectionID, the placed-row RowKeyValue/RowMap
    // inventory and all.
    for part in [data.part.as_str(), cache.part.as_str()] {
        assert!(
            modeled.iter().any(|m| m == part),
            "{part} must be modeled (W2.3)"
        );
        let src = src_pkg
            .part(part)
            .unwrap_or_else(|| panic!("source carries {part}"));
        let dst = written
            .part(part)
            .unwrap_or_else(|| panic!("round-trip keeps {part}"));
        assert_ne!(
            src, dst,
            "{part} was copied verbatim, not re-serialized from the model"
        );
        assert_eq!(
            vsdx::canonical_form(src),
            vsdx::canonical_form(dst),
            "{part}: canonical XML differs between Visio's and the model's serialization"
        );
    }

    // What stays verbatim by design: `connections.xml` (unmodeled
    // until W3.3's source definitions) and the container's rels
    // part (no rels part is ever modeled) ride byte-equal.
    for part in [
        "visio/data/connections.xml",
        "visio/data/_rels/recordsets.xml.rels",
    ] {
        let src = src_pkg
            .part(part)
            .unwrap_or_else(|| panic!("source carries {part}"));
        let dst = written
            .part(part)
            .unwrap_or_else(|| panic!("round-trip keeps {part}"));
        assert_eq!(src, dst, "{part} rides verbatim (byte-equal)");
        assert!(!modeled.iter().any(|m| m == part), "{part} stays unmodeled");
    }

    // And the re-serialized pair still carries the witness's placed-
    // row asymmetry: six RowKeyValue entries and six RowMaps against
    // the cache's eight rows.
    let recordsets =
        String::from_utf8(written.part("visio/data/recordsets.xml").unwrap().to_vec()).unwrap();
    assert_eq!(
        recordsets.matches("<RowKeyValue").count(),
        6,
        "the six placed rows' key values survive"
    );
    assert_eq!(
        recordsets.matches("<RowMap").count(),
        6,
        "the six bindings survive"
    );
    let cache_xml =
        String::from_utf8(written.part("visio/data/recordset1.xml").unwrap().to_vec()).unwrap();
    assert_eq!(
        cache_xml.matches("<z:row").count(),
        8,
        "all eight rows stay cached, placed or not"
    );
}
