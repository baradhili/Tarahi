//! `dc data import -o` CLI contract (#32 W2.2): the write path —
//! a dc-authored linked package carries the data parts in the
//! W0-pinned schema (`Analysis/data-linking-parts.md`, outer repo),
//! with content types and the two-level rel wiring. These tests run
//! the BINARY (the wave's stable driver): the fresh-package embed,
//! the `--base` embed into an existing drawing, the `--key`
//! override, and the refusal contracts. The round-trip half asserts
//! the W2.3 stance — from the first re-parse the authored parts are
//! MODELED: re-serialized from the model and canonically equal to
//! the dc-data-authored bytes, with the rels wiring staying verbatim.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dc_bin() -> PathBuf {
    std::env::var_os("CARGO_BIN_EXE_dc").unwrap().into()
}

/// `dc data import <source> <flags…>` — flags pre-built so the args
/// own their strings (path displays are temporaries otherwise).
fn import(source: &Path, flags: &[String]) -> Output {
    let mut args: Vec<String> = vec!["data".into(), "import".into(), source.display().to_string()];
    args.extend(flags.iter().cloned());
    Command::new(dc_bin())
        .args(&args)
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

/// The report lines before the `embedded:` line are exactly the
/// W2.1 witnessed report — `-o` appends, it does not change the
/// report surface later waves grep.
#[test]
fn embed_appends_to_the_witnessed_report() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("linked.vsdx");
    let proc = import(
        &corpus("visio_basic_flowchart_test.csv"),
        &["-o".into(), s(&out)],
    );
    let stdout = ok(&proc);
    assert!(stdout.contains("recordset: visio_basic_flowchart_test\n"));
    assert!(stdout.contains("key: Step_ID\n"));
    let embedded_line = format!("embedded: {}", out.display());
    assert_eq!(
        stdout.lines().last().expect("an embedded line"),
        embedded_line,
        "the embed lands on its own closing line"
    );
}

/// The acceptance gate: the fresh package carries the two data parts
/// in the pinned schema, their content-type overrides, and the
/// two-level rel wiring — document rels → `recordsets.xml`, the
/// container's OWN rels → the cache part. The payload equals what
/// dc-data authors for the corpus recordset under the fixed
/// timestamp (the one wall-clock value, `TimeRefreshed`, is
/// normalized out for the comparison).
#[test]
fn fresh_embed_carries_the_pinned_parts_and_wiring() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("linked.vsdx");
    ok(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &["-o".into(), s(&out)],
    ));

    let pkg = vsdx::Package::open(&out).unwrap();
    // The parts, by exact name.
    let recordsets =
        String::from_utf8(pkg.part("visio/data/recordsets.xml").unwrap().to_vec()).unwrap();
    let cache = String::from_utf8(pkg.part("visio/data/recordset1.xml").unwrap().to_vec()).unwrap();
    // The payloads: what dc-data authors for this recordset, with
    // the timestamp swapped for a fixed one (the wall clock is the
    // one nondeterminism).
    let rs = dc_data::from_csv(&corpus("visio_basic_flowchart_test.csv")).unwrap();
    let authored = dc_data::author(&rs, None, "1970-01-01T00:00:00").unwrap();
    let now = recordsets
        .split("TimeRefreshed=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("a TimeRefreshed value")
        .to_string();
    assert_eq!(
        recordsets.replace(&now, "1970-01-01T00:00:00"),
        authored.recordsets_xml
    );
    assert_eq!(cache, authored.cache_xml);

    // Content types: both parts declared as the witnessed types, and
    // the new sidecar typed too — a manifest that Overrides its
    // `.rels` parts one by one carries no Default for ours to ride.
    let ct = String::from_utf8(pkg.part("[Content_Types].xml").unwrap().to_vec()).unwrap();
    assert!(ct.contains(
        "<Override PartName=\"/visio/data/recordsets.xml\" \
         ContentType=\"application/vnd.ms-visio.recordsets+xml\"/>"
    ));
    assert!(ct.contains(
        "<Override PartName=\"/visio/data/recordset1.xml\" \
         ContentType=\"application/vnd.ms-visio.recordset+xml\"/>"
    ));
    assert!(ct.contains(
        "<Override PartName=\"/visio/data/_rels/recordsets.xml.rels\" \
         ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>"
    ));

    // The wiring's first level: the document's relationship to the
    // container, under the next free id past the pages entry.
    let doc_rels =
        String::from_utf8(pkg.part("visio/_rels/document.xml.rels").unwrap().to_vec()).unwrap();
    assert!(doc_rels.contains(
        "<Relationship Id=\"rId2\" \
         Type=\"http://schemas.microsoft.com/visio/2010/relationships/recordsets\" \
         Target=\"data/recordsets.xml\"/>"
    ));
    // The second level: the container's OWN rels part — rId1 → the
    // cache, matching the `Rel r:id='rId1'` the payload carries.
    let data_rels = String::from_utf8(
        pkg.part("visio/data/_rels/recordsets.xml.rels")
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(data_rels.contains(
        "<Relationship Id=\"rId1\" \
         Type=\"http://schemas.microsoft.com/visio/2010/relationships/recordset\" \
         Target=\"recordset1.xml\"/>"
    ));
}

/// `--key` overrides the detected suggestion end to end — the
/// `PrimaryKey` and `SortColumn` the package carries are the
/// author's, not the detector's.
#[test]
fn key_flag_overrides_the_suggestion_in_the_package() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("linked.vsdx");
    ok(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &["--key".into(), "SLA_Hours".into(), "-o".into(), s(&out)],
    ));
    let pkg = vsdx::Package::open(&out).unwrap();
    let recordsets =
        String::from_utf8(pkg.part("visio/data/recordsets.xml").unwrap().to_vec()).unwrap();
    assert!(recordsets.contains("<DataColumns SortColumn=\"SLA_Hours\">"));
    assert!(recordsets.contains("<PrimaryKey ColumnNameID=\"SLA_Hours\"/>"));

    // An unknown --key is refused naming the columns there are.
    let err = fails(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &["--key".into(), "bogus".into(), "-o".into(), s(&out)],
    ));
    assert!(err.contains("--key"), "{err}");
    // And the refusal left no output behind.
    let stale = import(
        &corpus("visio_basic_flowchart_test.csv"),
        &[
            "--key".into(),
            "bogus".into(),
            "-o".into(),
            s(tmp.path().join("absent.vsdx")),
        ],
    );
    assert!(!stale.status.success());
    assert!(!tmp.path().join("absent.vsdx").exists());
}

/// `--base` embeds into a COPY of an existing drawing: every base
/// part survives beside the new data parts, and the base file
/// itself is untouched.
#[test]
fn base_embed_preserves_the_drawing() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("linked.vsdx");
    let before = std::fs::read(corpus("connectors1.vsdx")).unwrap();
    ok(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &[
            "--base".into(),
            s(corpus("connectors1.vsdx")),
            "-o".into(),
            s(&out),
        ],
    ));
    let base = vsdx::Package::open(&corpus("connectors1.vsdx")).unwrap();
    let linked = vsdx::Package::open(&out).unwrap();
    for name in base.part_names() {
        assert!(linked.part(name).is_some(), "{name} survives the embed");
    }
    // The base FILE is untouched — the embed wrote a copy. The
    // before bytes are read ahead of the import, so a writer that
    // touched the base in any way fails here.
    assert_eq!(
        before,
        std::fs::read(corpus("connectors1.vsdx")).unwrap(),
        "the base file's bytes are untouched"
    );
}

/// The refusal contract: a package already carrying data parts is
/// not merged into — and `--base` without `-o` is a flag error, not
/// a silent report.
#[test]
fn already_linked_bases_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("nope.vsdx");
    let err = fails(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &[
            "--base".into(),
            s(corpus("visio_basic_flowchart_test.vsdx")),
            "-o".into(),
            s(&out),
        ],
    ));
    assert!(err.contains("already carries data-linking parts"), "{err}");
    assert!(!out.exists(), "the refusal writes nothing");
}

#[test]
fn base_without_out_is_a_flag_error() {
    let err = fails(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &["--base".into(), s(corpus("connectors1.vsdx"))],
    ));
    assert!(err.contains("--base only applies with -o"), "{err}");
}

/// The W2.3 round-trip stance: the dc-authored linked file's data
/// parts are MODELED from the first re-parse — the round-trip
/// verifies under the standard contract with the container and cache
/// re-serialized from the model (canonical-XML equality against the
/// dc-data-authored bytes), while the container's rels part stays a
/// verbatim, unmodeled copy (no rels part is ever modeled).
#[test]
fn authored_file_round_trips_with_data_parts_modeled() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("linked.vsdx");
    ok(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &[
            "--base".into(),
            s(corpus("connectors1.vsdx")),
            "-o".into(),
            s(&out),
        ],
    ));
    let doc = vsdx::parse::parse(&out).unwrap();
    let data = doc
        .data_parts
        .as_ref()
        .expect("the authored parts are modeled");
    let rt = tmp.path().join("roundtrip.vsdx");
    vsdx::write::save(&doc, &rt).unwrap();
    dc::roundtrip::verify_roundtrip(&doc, &out, &rt).expect("round-trip verifies");

    let written = vsdx::Package::open(&rt).unwrap();
    let modeled = vsdx::write::modeled_parts(&doc);
    let src_pkg = doc.package.as_ref().expect("source package attached");
    for part in ["visio/data/recordsets.xml", "visio/data/recordset1.xml"] {
        assert!(
            modeled.iter().any(|m| m == part),
            "{part} must be modeled (W2.3)"
        );
        let src = src_pkg
            .part(part)
            .unwrap_or_else(|| panic!("authored file carries {part}"));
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
            "{part}: the model's serialization differs canonically from the authored bytes"
        );
    }
    // The wiring stays verbatim: the container's rels part is byte-
    // equal and unclaimed by the modeled set.
    let part = "visio/data/_rels/recordsets.xml.rels";
    assert_eq!(
        src_pkg.part(part).unwrap(),
        written.part(part).unwrap(),
        "{part} rides verbatim"
    );
    assert!(!modeled.iter().any(|m| m == part), "{part} stays unmodeled");
    // The model's cache is the one the container's Rel points at.
    assert_eq!(
        data.recordsets[0].cache_part.as_deref(),
        Some("visio/data/recordset1.xml")
    );
}

/// `-o` may not name the base (or a hardlink to it): the embed
/// writes a copy, and `save` truncates its target — the alias check
/// keeps the "base untouched" contract from destroying the original.
#[test]
fn out_aliasing_the_base_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let base = corpus("connectors1.vsdx");
    // The same path.
    let err = fails(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &["--base".into(), s(&base), "-o".into(), s(&base)],
    ));
    assert!(err.contains("names the base itself"), "{err}");
    // A hardlink to the base — a different path, the same file.
    // Both paths live in the tempdir: the tracked corpus file grows
    // no second directory entry, and the identity check (dev/ino,
    // the Windows file index) still has real aliases to catch.
    #[cfg(unix)]
    {
        let copy = tmp.path().join("base-copy.vsdx");
        std::fs::copy(&base, &copy).unwrap();
        let link = tmp.path().join("link.vsdx");
        std::fs::hard_link(&copy, &link).unwrap();
        let err = fails(&import(
            &corpus("visio_basic_flowchart_test.csv"),
            &["--base".into(), s(&copy), "-o".into(), s(&link)],
        ));
        assert!(err.contains("names the base itself"), "{err}");
    }
    // And the base still opens afterwards — nothing was truncated.
    vsdx::Package::open(&base).unwrap();
}

/// `--key` without `-o` is a flag the report would silently drop —
/// refused like `--base`, per the crate's contract that the report
/// reflects the flags the author typed.
#[test]
fn key_without_out_is_a_flag_error() {
    let err = fails(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &["--key".into(), "Step_ID".into()],
    ));
    assert!(err.contains("--key only applies with -o"), "{err}");
}

/// The `-o` write is staged and RENAMED onto its target: a symlink
/// planted at the output path is replaced, not written through — the
/// file it pointed at keeps its bytes (the swapped-symlink window the
/// identity check cannot close by itself).
#[test]
fn out_as_a_symlink_is_replaced_not_followed() {
    let tmp = tempfile::tempdir().unwrap();
    // The victim a planted symlink would redirect the write into.
    let victim = tmp.path().join("victim.txt");
    std::fs::write(&victim, "do not clobber").unwrap();
    let out = tmp.path().join("linked.vsdx");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&victim, &out).unwrap();

    let base = corpus("connectors1.vsdx");
    let before = std::fs::read(&base).unwrap();
    ok(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &["--base".into(), s(&base), "-o".into(), s(&out)],
    ));
    // The package landed at the output path (a regular file now, on
    // unix — the rename replaced the symlink)…
    #[cfg(unix)]
    assert!(out.is_file(), "the rename replaced the symlink itself");
    assert!(vsdx::Package::open(&out).is_ok());
    // …the victim behind the symlink and the base both keep their
    // exact bytes.
    assert_eq!(std::fs::read(&victim).unwrap(), b"do not clobber");
    assert_eq!(std::fs::read(&base).unwrap(), before);
}

/// The manifest additions land surgically: a comment and a custom
/// attribute a normal manifest carries survive the embed beside the
/// three new declarations.
#[test]
fn embed_preserves_unrelated_manifest_markup() {
    let tmp = tempfile::tempdir().unwrap();
    // connectors1 with a commented, attribute-carrying manifest.
    let odd_base = tmp.path().join("annotated-base.vsdx");
    {
        let mut src =
            zip::ZipArchive::new(std::fs::File::open(corpus("connectors1.vsdx")).unwrap()).unwrap();
        let mut out = zip::ZipWriter::new(std::fs::File::create(&odd_base).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for i in 0..src.len() {
            let mut entry = src.by_index(i).unwrap();
            let stored = entry.name().map(|n| n.into_owned()).unwrap_or_default();
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut data).unwrap();
            drop(entry);
            if stored == "[Content_Types].xml" {
                // A comment BEFORE the root and a custom attribute ON
                // it — ordinary markup a canonical rebuild drops and
                // a surgical splice keeps.
                let annotated = String::from_utf8(data.clone()).unwrap().replacen(
                    "<Types ",
                    "<!-- declarations follow --><Types Custom=\"kept-by-the-embed\" ",
                    1,
                );
                data = annotated.into_bytes();
            }
            out.start_file(stored, opts).unwrap();
            std::io::Write::write_all(&mut out, &data).unwrap();
        }
        out.finish().unwrap();
    }
    let out2 = tmp.path().join("linked.vsdx");
    ok(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &["--base".into(), s(&odd_base), "-o".into(), s(&out2)],
    ));
    let linked = vsdx::Package::open(&out2).unwrap();
    let ct = String::from_utf8(linked.part("[Content_Types].xml").unwrap().to_vec()).unwrap();
    assert!(ct.contains("Custom=\"kept-by-the-embed\""), "{ct}");
    assert!(ct.contains("<!-- declarations follow -->"), "{ct}");
    assert!(ct.contains("/visio/data/recordsets.xml"));
    assert!(ct.contains("/visio/data/_rels/recordsets.xml.rels"));
}

/// A data part pre-declared at a FOREIGN type — alone or as a
/// case-variant twin beside a right-typed one — is refused, not
/// corrected: the base came pre-declaring parts it does not carry,
/// and rewriting such a manifest in place is the surgery the
/// folded-duplicate case cannot do safely.
#[test]
fn foreign_typed_data_declarations_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    // The plain foreign-typed declaration…
    let foreign = rewrite_manifest(corpus("connectors1.vsdx"), |ct| {
        ct.replacen(
            "</Types>",
            "<Override PartName=\"/visio/data/recordsets.xml\" \
             ContentType=\"application/xml\"/></Types>",
            1,
        )
    });
    let err = fails(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &[
            "--base".into(),
            s(&foreign),
            "-o".into(),
            s(tmp.path().join("a.vsdx")),
        ],
    ));
    assert!(err.contains("foreign content type"), "{err}");

    // …and the folded twin: the right type under a case-variant
    // spelling BESIDE the exact name at the wrong one — the
    // exact-name binding is what the opener resolves first.
    let twin = rewrite_manifest(corpus("connectors1.vsdx"), |ct| {
        ct.replacen(
            "</Types>",
            "<Override PartName=\"/VISIO/DATA/RECORDSETS.XML\" \
             ContentType=\"application/vnd.ms-visio.recordsets+xml\"/>\
             <Override PartName=\"/visio/data/recordsets.xml\" \
             ContentType=\"application/xml\"/></Types>",
            1,
        )
    });
    let err = fails(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &[
            "--base".into(),
            s(&twin),
            "-o".into(),
            s(tmp.path().join("b.vsdx")),
        ],
    ));
    assert!(err.contains("foreign content type"), "{err}");
}

/// An EMPTY manifest (a self-closing `Types` root) has nothing to
/// splice into and nothing to lose — the one case the canonical
/// rebuild is for; the embed succeeds and declares all three parts.
#[test]
fn empty_self_closing_manifest_is_rebuilt_with_the_declarations() {
    let tmp = tempfile::tempdir().unwrap();
    let empty = rewrite_manifest(corpus("connectors1.vsdx"), |_| {
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>"
            .to_string()
    });
    let out = tmp.path().join("linked.vsdx");
    ok(&import(
        &corpus("visio_basic_flowchart_test.csv"),
        &["--base".into(), s(&empty), "-o".into(), s(&out)],
    ));
    let linked = vsdx::Package::open(&out).unwrap();
    let ct = String::from_utf8(linked.part("[Content_Types].xml").unwrap().to_vec()).unwrap();
    assert!(ct.contains("/visio/data/recordsets.xml"), "{ct}");
    assert!(ct.contains("/visio/data/recordset1.xml"), "{ct}");
    assert!(ct.contains("/visio/data/_rels/recordsets.xml.rels"), "{ct}");
}

/// Rewrite one package's `[Content_Types].xml` through `edit` and
/// hand back the path of the rewritten copy in `tmp`.
fn rewrite_manifest(base: impl AsRef<Path>, edit: impl Fn(String) -> String) -> PathBuf {
    let tmp = tempfile::tempdir().expect("tempdir");
    let out = tmp.keep().join("base.vsdx");
    let mut src = zip::ZipArchive::new(std::fs::File::open(base).unwrap()).unwrap();
    let mut w = zip::ZipWriter::new(std::fs::File::create(&out).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..src.len() {
        let mut entry = src.by_index(i).unwrap();
        let stored = entry.name().map(|n| n.into_owned()).unwrap_or_default();
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut data).unwrap();
        drop(entry);
        if stored == "[Content_Types].xml" {
            let edited = edit(String::from_utf8(data).unwrap());
            w.start_file(stored, opts).unwrap();
            std::io::Write::write_all(&mut w, edited.as_bytes()).unwrap();
        } else {
            w.start_file(stored, opts).unwrap();
            std::io::Write::write_all(&mut w, &data).unwrap();
        }
    }
    w.finish().unwrap();
    out
}
