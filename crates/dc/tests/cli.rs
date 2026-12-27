//! CLI contract tests (#97 §6 items 1–3): the `dc` binary's observable
//! behavior — exit codes, stdout/stderr split, files written, and the
//! flag wiring between clap and dc-core — which no other layer can see
//! (the audit found this crate had zero tests of any kind). Fixtures
//! are built in code through dc-core and saved as real packages, so no
//! Microsoft content is involved.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dc_bin() -> PathBuf {
    std::env::var_os("CARGO_BIN_EXE_dc").unwrap().into()
}

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(dc_bin())
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("spawn dc")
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

fn fails(out: &Output) -> &str {
    assert!(
        !out.status.success(),
        "dc unexpectedly succeeded: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    std::str::from_utf8(&out.stderr).unwrap()
}

/// The blank starter document (one Letter page, starter masters) — the
/// same base every surface opens.
fn blank_doc(dir: &Path, name: &str) -> PathBuf {
    let ed = dc_core::Editor::new_blank();
    let path = dir.join(name);
    ed.save_as(&path).unwrap();
    path
}

/// Blank + a second page (distinct name) + one shape with text on
/// page 1 — exercises the multi-page and edit surfaces.
fn shape_doc(dir: &Path, name: &str) -> PathBuf {
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let shape_id = dc_core::commands::next_shape_id(&ed.doc, page);
    let mut shape = vsdx::model::Shape {
        id: shape_id,
        type_: Some("Shape".into()),
        ..vsdx::model::Shape::default()
    };
    shape.sheet.set_cell("PinX", vsdx::model::Cell::value("2"));
    shape.sheet.set_cell("PinY", vsdx::model::Cell::value("3"));
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape,
    })
    .unwrap();
    ed.apply(dc_core::commands::SetText::new(
        dc_core::Scope::Shape {
            page,
            shape: shape_id,
        },
        "hello cli",
    ))
    .unwrap();
    ed.apply(dc_core::commands::AddPage::new("Second")).unwrap();
    let path = dir.join(name);
    ed.save_as(&path).unwrap();
    path
}

fn arg(p: &Path) -> &str {
    p.to_str().unwrap()
}

// ---------------------------------------------------------------------------
// render (item 1): the multi-page contract the help text always
// promised ("page N appends -N for multi-page docs") and the code
// silently violated by rendering only page 1.
// ---------------------------------------------------------------------------

#[test]
fn render_single_page_document_writes_the_plain_out_path() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = blank_doc(tmp.path(), "blank.vsdx");
    let out = run(tmp.path(), &["render", arg(&doc), "-o", "out.svg"]);
    let stdout = ok(&out);
    assert!(stdout.contains("wrote out.svg"), "stdout: {stdout}");
    let svg = std::fs::read_to_string(tmp.path().join("out.svg")).unwrap();
    assert!(
        svg.starts_with("<svg"),
        "not an SVG: {}",
        &svg[..40.min(svg.len())]
    );
}

#[test]
fn render_multi_page_document_writes_every_page_with_numbered_suffixes() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = shape_doc(tmp.path(), "two.vsdx");
    let out = run(tmp.path(), &["render", arg(&doc), "-o", "out.svg"]);
    let stdout = ok(&out);
    let p1 = std::fs::read_to_string(tmp.path().join("out-1.svg")).unwrap();
    let p2 = std::fs::read_to_string(tmp.path().join("out-2.svg")).unwrap();
    assert!(
        stdout.contains("out-1.svg") && stdout.contains("out-2.svg"),
        "stdout: {stdout}"
    );
    assert!(
        !tmp.path().join("out.svg").exists(),
        "the un-numbered path must not be written"
    );
    assert!(p1.contains("hello cli"), "page 1 carries the shape text");
    assert!(!p2.contains("hello cli"), "page 2 is the other page");
}

#[test]
fn render_page_flag_selects_one_page_and_rejects_out_of_range() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = shape_doc(tmp.path(), "two.vsdx");
    let out = run(
        tmp.path(),
        &["render", arg(&doc), "-o", "only.svg", "--page", "2"],
    );
    ok(&out);
    assert!(tmp.path().join("only.svg").exists());
    assert!(
        !tmp.path().join("only-2.svg").exists(),
        "--page keeps the plain path"
    );
    let out = run(tmp.path(), &["render", arg(&doc), "--page", "9"]);
    let stderr = fails(&out);
    assert!(stderr.contains("out of range"), "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// #435: Visio page numbering — foreground pages first, backgrounds
// after, whatever the <Page> order in pages.xml; a foreground page
// renders over its BackPage.
// ---------------------------------------------------------------------------

/// The pageorder.vsdx shape: a background page stored FIRST in the
/// file, the foreground naming it as `BackPage` — Visio's own file
/// order when a stencil background created the page ahead of the
/// drawing.
fn background_doc(dir: &Path, name: &str) -> PathBuf {
    let mut ed = dc_core::Editor::new_blank();
    let fg_page = ed.doc.pages[0].id;
    let text_rect = |ed: &mut dc_core::Editor, page: i64, text: &str| {
        let shape_id = dc_core::commands::next_shape_id(&ed.doc, page);
        let mut shape = vsdx::model::Shape {
            id: shape_id,
            type_: Some("Shape".into()),
            ..vsdx::model::Shape::default()
        };
        shape.sheet.set_cell("PinX", vsdx::model::Cell::value("4"));
        shape.sheet.set_cell("PinY", vsdx::model::Cell::value("8"));
        // A width/height the wrap fits both words on one line — the
        // export asserts the contiguous text.
        shape.sheet.set_cell("Width", vsdx::model::Cell::value("6"));
        shape
            .sheet
            .set_cell("Height", vsdx::model::Cell::value("1"));
        shape
            .sheet
            .set_cell("LocPinX", vsdx::model::Cell::value("3"));
        shape
            .sheet
            .set_cell("LocPinY", vsdx::model::Cell::value("0.5"));
        ed.apply(dc_core::AddShape {
            page,
            parent: None,
            shape,
        })
        .unwrap();
        ed.apply(dc_core::commands::SetText::new(
            dc_core::Scope::Shape {
                page,
                shape: shape_id,
            },
            text,
        ))
        .unwrap();
    };
    text_rect(&mut ed, fg_page, "CONTROL");
    ed.apply(dc_core::commands::AddPage::new("VBackground-1"))
        .unwrap();
    let bg_page = ed.doc.pages.last().unwrap().id;
    text_rect(&mut ed, bg_page, "BACKGROUND PAGE");
    // Background='1' on the background, BackPage on the foreground,
    // and the background stored FIRST — the file order Visio writes.
    let mut bg = ed.doc.pages.pop().unwrap();
    bg.attrs.push(("Background".into(), "1".into()));
    let fg = &mut ed.doc.pages[0];
    fg.attrs.push(("BackPage".into(), bg.id.to_string()));
    ed.doc.pages.insert(0, bg);
    let path = dir.join(name);
    ed.save_as(&path).unwrap();
    path
}

#[test]
fn inspect_numbers_pages_like_visio() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = background_doc(tmp.path(), "pageorder.vsdx");
    let out = run(tmp.path(), &["inspect", arg(&doc)]);
    let stdout = ok(&out);
    assert!(
        stdout.contains("page 1 (Page-1)") && stdout.contains("foreground"),
        "Visio page 1 is the drawing: {stdout}"
    );
    assert!(
        stdout.contains("page 2 (VBackground-1)") && stdout.contains("background"),
        "the background follows, whatever the file order: {stdout}"
    );
}

#[test]
fn export_page_1_is_the_foreground_over_its_background() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = background_doc(tmp.path(), "pageorder.vsdx");
    let out = run(
        tmp.path(),
        &["export", arg(&doc), "-o", "p1.svg", "--pages", "1"],
    );
    let stdout = ok(&out);
    assert!(stdout.contains("wrote p1.svg"), "stdout: {stdout}");
    let svg = std::fs::read_to_string(tmp.path().join("p1.svg")).unwrap();
    let fg = svg.find("CONTROL").expect("the drawing's text");
    let bg = svg
        .find("BACKGROUND PAGE")
        .expect("the BackPage ink under the drawing");
    assert!(bg < fg, "background beneath foreground ink: {svg}");
    // Page 2 is the background alone: its own text, no CONTROL.
    run(
        tmp.path(),
        &["export", arg(&doc), "-o", "p2.svg", "--pages", "2"],
    );
    let svg = std::fs::read_to_string(tmp.path().join("p2.svg")).unwrap();
    assert!(svg.contains("BACKGROUND PAGE"));
    assert!(!svg.contains("CONTROL"), "page 2 carries no foreground ink");
}

// ---------------------------------------------------------------------------
// roundtrip --verify (item 3): the PASS path runs end-to-end through
// the binary and its output re-opens. (The verify-FAILURE legs compare
// writer output against its own input; without a fault-injection seam
// there is no deterministic way to make a correct writer fail, so the
// failure-reporting contract is covered by the error paths below.)
// ---------------------------------------------------------------------------

#[test]
fn roundtrip_verify_passes_and_the_output_reopens() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = shape_doc(tmp.path(), "two.vsdx");
    let out = run(
        tmp.path(),
        &["roundtrip", arg(&doc), "-o", "rt.vsdx", "--verify"],
    );
    let stdout = ok(&out);
    assert!(stdout.contains("wrote rt.vsdx"), "stdout: {stdout}");
    let reopened = vsdx::parse::parse(&tmp.path().join("rt.vsdx")).unwrap();
    assert_eq!(reopened.pages.len(), 2, "both pages survive");
}

// ---------------------------------------------------------------------------
// edit wiring (item 2): each mutation family round-trips through the
// flags → dc-core → package, and malformed input exits non-zero with a
// stderr message (never a silent drop).
// ---------------------------------------------------------------------------

#[test]
fn edit_flags_roundtrip_every_mutation_family() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = shape_doc(tmp.path(), "in.vsdx");
    let shape = "page:1/shape:1";

    // cell
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "cell.vsdx",
            "--cell",
            shape,
            "PinX",
            "4.5",
        ],
    );
    ok(&out);
    let d = vsdx::parse::parse(&tmp.path().join("cell.vsdx")).unwrap();
    assert_eq!(
        d.pages[0].shapes[0]
            .sheet
            .cell("PinX")
            .and_then(|c| c.numeric()),
        Some(4.5)
    );

    // formula (the ShapeSheet-edit escape hatch)
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "formula.vsdx",
            "--formula",
            shape,
            "Width",
            "GUARD(2 in)",
        ],
    );
    ok(&out);
    let d = vsdx::parse::parse(&tmp.path().join("formula.vsdx")).unwrap();
    assert_eq!(
        d.pages[0].shapes[0]
            .sheet
            .cell("Width")
            .and_then(|c| c.f.clone()),
        Some("GUARD(2 in)".into())
    );

    // text
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "text.vsdx",
            "--text",
            shape,
            "replaced text",
        ],
    );
    ok(&out);
    let d = vsdx::parse::parse(&tmp.path().join("text.vsdx")).unwrap();
    assert!(format!("{:?}", d.pages[0].shapes[0].sheet.text_raw).contains("replaced text"));

    // pages: add + rename (rename proves the add's ID round-trips)
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "pages.vsdx",
            "--add-page",
            "Third",
            "--rename-page",
            "1",
            "Front",
        ],
    );
    ok(&out);
    let d = vsdx::parse::parse(&tmp.path().join("pages.vsdx")).unwrap();
    assert_eq!(d.pages.len(), 3);
    assert_eq!(d.pages[0].name, "Front");

    // layers
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "layers.vsdx",
            "--add-layer",
            "1",
            "Annotations",
        ],
    );
    ok(&out);
    let d = vsdx::parse::parse(&tmp.path().join("layers.vsdx")).unwrap();
    assert!(dc_core::layers::layer_rows(&d, d.pages[0].id)
        .unwrap()
        .iter()
        .any(|r| dc_core::layers::layer_name(r) == Some("Annotations")));

    // connect (page owner, glue shape 1 Begin → shape 2 End; shape 2 is
    // the placeholder added in the same invocation — shape_doc's page 1
    // carries shape 1, so the placeholder takes the next id. The old
    // ToSheet 3 never existed and #619's door now refuses it.)
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "conn.vsdx",
            "--add-shape",
            "1",
            "--connect",
            "page:1",
            "1",
            "Begin",
            "3",
            "2",
            "End",
            "3",
        ],
    );
    ok(&out);
    let d = vsdx::parse::parse(&tmp.path().join("conn.vsdx")).unwrap();
    let conns = dc_core::connects::ConnectsOwner::Page(d.pages[0].id)
        .read_connects(&d)
        .unwrap();
    assert_eq!(conns.list.len(), 1, "the connect round-tripped");
    assert_eq!(conns.list[0].to_sheet, 2, "glued to the placeholder");

    // undo: two edits, one --undo → only the first survives
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "undone.vsdx",
            "--cell",
            shape,
            "PinX",
            "4.5",
            "--cell",
            shape,
            "PinY",
            "6.5",
            "--undo",
        ],
    );
    ok(&out);
    let d = vsdx::parse::parse(&tmp.path().join("undone.vsdx")).unwrap();
    assert_eq!(
        d.pages[0].shapes[0]
            .sheet
            .cell("PinX")
            .and_then(|c| c.numeric()),
        Some(4.5),
        "the earlier edit survives the undo"
    );
    assert_eq!(
        d.pages[0].shapes[0]
            .sheet
            .cell("PinY")
            .and_then(|c| c.numeric()),
        Some(3.0),
        "the undone edit reverts to the authored value"
    );

    // history prints and succeeds without mutating
    let out = run(
        tmp.path(),
        &["edit", arg(&doc), "-o", "hist.vsdx", "--history"],
    );
    let stdout = ok(&out);
    assert!(!stdout.trim().is_empty(), "history lists: {stdout}");
}

#[test]
fn edit_rejects_malformed_input_on_stderr_with_a_nonzero_exit() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = shape_doc(tmp.path(), "in.vsdx");
    // Non-numeric page ID in --rename-page.
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "bad.vsdx",
            "--rename-page",
            "page:notanumber",
            "X",
        ],
    );
    let stderr = fails(&out);
    assert!(!stderr.is_empty(), "an explanation belongs on stderr");
    // Missing input file.
    let out = run(tmp.path(), &["edit", "missing.vsdx"]);
    let stderr = fails(&out);
    assert!(stderr.contains("missing.vsdx"), "stderr: {stderr}");
    // Output into a nonexistent directory fails rather than pretending.
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "no/such/dir/out.vsdx",
            "--cell",
            "page:1/shape:1",
            "PinX",
            "1",
        ],
    );
    let stderr = fails(&out);
    assert!(!stderr.is_empty());
}

// #619: --connect refuses endpoints that resolve to no shape on the
// owner — the edit layer never saves a dangling <Connect> row (the
// refusal rides AddConnect::apply, so every authoring surface gets
// it, the CLI included).
#[test]
fn edit_connect_refuses_missing_endpoints() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = shape_doc(tmp.path(), "in.vsdx");
    // The doc's page 1 carries exactly one shape (id 1); 999 and 888
    // resolve to nothing. Each missing endpoint is refused BY NAME.
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "bad-from.vsdx",
            "--connect",
            "page:1",
            "999",
            "BeginX",
            "9",
            "1",
            "PinX",
            "0",
        ],
    );
    let stderr = fails(&out);
    assert!(
        stderr.contains("FromSheet 999 not found on page:1"),
        "stderr: {stderr}"
    );
    assert!(
        !tmp.path().join("bad-from.vsdx").exists(),
        "the refused edit writes no output"
    );
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "bad-to.vsdx",
            "--connect",
            "page:1",
            "1",
            "BeginX",
            "9",
            "888",
            "PinX",
            "0",
        ],
    );
    let stderr = fails(&out);
    assert!(
        stderr.contains("ToSheet 888 not found on page:1"),
        "stderr: {stderr}"
    );
    assert!(
        !tmp.path().join("bad-to.vsdx").exists(),
        "the refused edit writes no output"
    );
}

// #618: --remove-page refuses the document's last page — the GUI
// contract ("delete (never the last page)", #54's page-tab menu)
// enforced at the command door, so the CLI can no longer save a
// zero-page package.
#[test]
fn edit_remove_page_refuses_the_last_page() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = blank_doc(tmp.path(), "blank.vsdx");
    // The blank starter is a one-page document; its single page's ID
    // is whatever the package carries (1 in the embedded template).
    let page_id = dc_core::Editor::open(&doc).unwrap().doc.pages[0].id;
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "no-pages.vsdx",
            "--remove-page",
            &page_id.to_string(),
        ],
    );
    let stderr = fails(&out);
    assert!(
        stderr.contains("a document keeps at least one page"),
        "stderr: {stderr}"
    );
    assert!(
        !tmp.path().join("no-pages.vsdx").exists(),
        "the refused edit writes no output"
    );
}

// ---------------------------------------------------------------------------
// info/inspect: the read-only subcommands succeed on a real package
// and report missing files on stderr.
// ---------------------------------------------------------------------------

#[test]
fn info_and_inspect_read_packages_and_report_missing_files() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = blank_doc(tmp.path(), "blank.vsdx");
    let out = run(tmp.path(), &["info", arg(&doc)]);
    let stdout = ok(&out);
    assert!(
        stdout.contains("visio/document.xml"),
        "part inventory: {stdout}"
    );
    let out = run(tmp.path(), &["inspect", arg(&doc)]);
    let stdout = ok(&out);
    assert!(!stdout.trim().is_empty(), "inspect prints the model");
    let out = run(tmp.path(), &["info", "nope.vsdx"]);
    let stderr = fails(&out);
    assert!(stderr.contains("nope.vsdx"), "stderr: {stderr}");
}

// ---------------------------------------------------------------------------
// validate (#361): the Open-and-Repair diagnosis — text and JSON
// reports, the exit code, and --repair writing a clean package.
// ---------------------------------------------------------------------------

/// `blank_doc` plus one part no content type covers — the
/// missing content-type corruption, synthesized by adding an
/// unreferenced binary part to a healthy package (the parse itself
/// still succeeds; the validator is what names the defect).
fn uncovered_part_package(dir: &Path, name: &str) -> PathBuf {
    let src = blank_doc(dir, "src.vsdx");
    let bytes = std::fs::read(&src).unwrap();
    let mut r = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let path = dir.join(name);
    let mut w = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..r.len() {
        let mut entry = r.by_index(i).unwrap();
        let name = entry.name().map(|n| n.into_owned()).unwrap_or_default();
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut data).unwrap();
        let method = entry.compression();
        drop(entry);
        w.start_file(name.as_str(), opts.compression_method(method))
            .unwrap();
        std::io::Write::write_all(&mut w, &data).unwrap();
    }
    // `.bin` is covered by no Default and no Override in a written
    // package (the writer emits Default rels/xml only) — exactly the
    // uncovered-part corruption.
    w.start_file("visio/media/blob.bin", opts).unwrap();
    std::io::Write::write_all(&mut w, b"\x00binary\x00").unwrap();
    w.finish().unwrap();
    path
}

#[test]
fn validate_reports_text_and_json_and_exits_one_on_errors() {
    let tmp = tempfile::tempdir().unwrap();
    // A healthy package — a File ▸ New drawing, saved (the blank
    // template validates clean since #468): clean report, exit 0.
    let doc = blank_doc(tmp.path(), "blank.vsdx");
    let out = run(tmp.path(), &["validate", arg(&doc)]);
    let stdout = ok(&out);
    assert!(stdout.contains("clean"), "stdout: {stdout}");
    // The corrupted one: the rule names the uncovered part, exit 1.
    let broken = uncovered_part_package(tmp.path(), "broken.vsdx");
    let out = run(tmp.path(), &["validate", arg(&broken)]);
    assert_eq!(out.status.code(), Some(1), "an error package exits 1");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("opc-content-type-missing") && stdout.contains("visio/media/blob.bin"),
        "stdout: {stdout}"
    );
    // --json emits ONE document — the same findings, one record
    // each. PARSED (CodeRabbit round 4): bracket/substring asserts
    // would pass two concatenated arrays; a client expecting one
    // JSON document rejects those.
    let out = run(tmp.path(), &["validate", "--json", arg(&broken)]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let json = stdout.trim();
    let records: serde_json::Value =
        serde_json::from_str(json).unwrap_or_else(|e| panic!("one JSON document: {e}: {json}"));
    let records = records.as_array().expect("the document is an array");
    let hit = records
        .iter()
        .find(|v| v["rule_id"] == "opc-content-type-missing")
        .unwrap_or_else(|| panic!("the finding is a record: {json}"));
    assert_eq!(hit["severity"], "error");
    assert_eq!(hit["part"], "visio/media/blob.bin");
    assert!(
        hit["message"].as_str().is_some_and(|m| !m.is_empty()),
        "the record carries a message: {json}"
    );
}

#[test]
fn validate_repair_writes_a_clean_reopening_package() {
    let tmp = tempfile::tempdir().unwrap();
    let broken = uncovered_part_package(tmp.path(), "broken.vsdx");
    let out = tmp.path().join("repaired.vsdx");
    let result = run(
        tmp.path(),
        &["validate", arg(&broken), "--repair", arg(&out)],
    );
    let stdout = ok(&result);
    assert!(
        stdout.contains("repairs applied") && stdout.contains("opc-content-type-missing"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("remaining after repair: 0 error"),
        "stdout: {stdout}"
    );
    // The repaired package validates clean on its own and reopens.
    let check = run(tmp.path(), &["validate", arg(&out)]);
    let stdout = ok(&check);
    assert!(stdout.contains("clean"), "stdout: {stdout}");
    let inspect = run(tmp.path(), &["inspect", arg(&out)]);
    let stdout = ok(&inspect);
    assert!(stdout.contains("document:"), "reopens: {stdout}");
}

#[test]
#[cfg(unix)]
fn validate_repair_publishes_owner_bits_only() {
    // Round 9 on #361: the staging file keeps OUT's OWNER bits only —
    // group/other (and any directory-inherited POSIX ACL entries a
    // chmod would re-arm) are never carried onto a file the repair
    // created. A restrictive OUT (0600) and a permissive OUT (0666)
    // both publish exactly their owner bits.
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    for (mode, published) in [(0o600u32, 0o600), (0o666, 0o600)] {
        let broken = uncovered_part_package(tmp.path(), &format!("b{mode:o}.vsdx"));
        let out = tmp.path().join(format!("r{mode:o}.vsdx"));
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o600)).ok();
        std::fs::write(&out, b"").unwrap(); // the destination exists
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode)).unwrap();
        let result = run(
            tmp.path(),
            &["validate", arg(&broken), "--repair", arg(&out)],
        );
        ok(&result);
        let got = std::fs::metadata(&out).unwrap().permissions().mode() & 0o777;
        assert_eq!(got, published, "mode {mode:o} publishes {published:o}");
    }
}

#[test]
#[cfg(windows)]
fn validate_repair_publishes_the_restricted_dacl_and_stages_private() {
    // #492, the Windows twin of the owner-bits test above: a repair
    // used to publish whatever the staging directory granted — an
    // explicit restriction on an existing OUT was lost across the
    // rename, and the staging file itself was readable while the bytes
    // landed. A restricted OUT (current user only) publishes exactly
    // that restriction, and a fresh OUT (no predecessor) publishes the
    // private default — also current user only.
    let tmp = tempfile::tempdir().unwrap();
    let broken = uncovered_part_package(tmp.path(), "windows-broken.vsdx");
    use windows::Win32::Foundation::{GENERIC_ALL, GENERIC_READ};
    // Case 1: an existing OUT keeps its own (explicit, restricted)
    // access rules across the repair.
    let restricted = tmp.path().join("restricted-out.vsdx");
    std::fs::write(&restricted, b"previous drawing bytes").unwrap();
    restrict_dacl(&restricted, GENERIC_ALL.0);
    ok(&run(
        tmp.path(),
        &["validate", arg(&broken), "--repair", arg(&restricted)],
    ));
    assert_dacl_is_current_user_only("restricted OUT", &restricted);
    // Case 2: a fresh OUT publishes the private default — nothing the
    // staging directory inherited survives the rename.
    let fresh = tmp.path().join("fresh-out.vsdx");
    ok(&run(
        tmp.path(),
        &["validate", arg(&broken), "--repair", arg(&fresh)],
    ));
    assert_dacl_is_current_user_only("fresh OUT", &fresh);
    // Case 3 (CodeRabbit round on #662): a destination whose rules
    // exclude DELETE. The copied rules strip DELETE from the staging
    // file, so the rename — and any path-based removal — is refused;
    // the publication fails with output-write, OUT is untouched, and
    // no staging file survives: the cleanup deletes through the
    // retained DELETE handle.
    let undeletable = tmp.path().join("undeletable-out.vsdx");
    std::fs::write(&undeletable, b"previous drawing bytes").unwrap();
    restrict_dacl(&undeletable, GENERIC_READ.0);
    let result = run(
        tmp.path(),
        &["validate", arg(&broken), "--repair", arg(&undeletable)],
    );
    assert!(!result.status.success(), "the repair refuses to publish");
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        stdout.contains("output-write"),
        "the publication failure is reported: {stdout}"
    );
    assert_eq!(
        std::fs::read(&undeletable).unwrap(),
        b"previous drawing bytes",
        "OUT is untouched by the failed publication"
    );
    let strays: Vec<String> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(".dc-repair"))
        .collect();
    assert!(
        strays.is_empty(),
        "no staging file survives the failed publication: {strays:?}"
    );
}

/// The test's own restriction (the shipped helper lives in the
/// binary): a protected, current-user-only DACL granting exactly
/// `access`, applied through SetNamedSecurityInfoW — deterministic,
/// no external tool (icacls's exit code hides partial failures).
#[cfg(windows)]
fn restrict_dacl(path: &Path, access: u32) {
    use std::os::windows::ffi::OsStrExt as _;

    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::Security::Authorization::{SetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows::Win32::Security::{
        AddAccessAllowedAce, GetLengthSid, InitializeAcl, ACCESS_ALLOWED_ACE, ACL, ACL_REVISION,
        DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    };

    let (_, sid) = current_user_sid();
    // SAFE: GetLengthSid only reads the SID that current_user_sid
    // copied into its buffer.
    let ace_size = unsafe { GetLengthSid(sid) };
    let ace_size = std::mem::size_of::<ACCESS_ALLOWED_ACE>() as u32
        - std::mem::size_of::<u32>() as u32
        + ace_size;
    let acl_size = std::mem::size_of::<ACL>() as u32 + ace_size;
    let mut acl = vec![0u32; acl_size.div_ceil(4) as usize];
    let acl_ptr = acl.as_mut_ptr().cast::<ACL>();
    unsafe {
        InitializeAcl(acl_ptr, acl_size, ACL_REVISION).expect("InitializeAcl");
        AddAccessAllowedAce(acl_ptr, ACL_REVISION, access, sid).expect("AddAccessAllowedAce");
    }
    let name: Vec<u16> = std::path::absolute(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let status = unsafe {
        SetNamedSecurityInfoW(
            windows::core::PCWSTR(name.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(acl.as_ptr().cast()),
            None,
        )
    };
    assert_eq!(status, ERROR_SUCCESS, "the restriction applies");
}

/// The current user's SID and its backing buffer — the SID points
/// into the buffer; keep both alive together.
#[cfg(windows)]
fn current_user_sid() -> (Vec<u64>, windows::Win32::Security::PSID) {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TokenUser, PSID, TOKEN_QUERY, TOKEN_USER};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .expect("OpenProcessToken");
    // The u64 backing keeps the 8-byte alignment TOKEN_USER's pointer
    // member requires.
    let mut buffer: Vec<u64> = Vec::new();
    let sid = unsafe {
        let mut len = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        buffer.resize(len.div_ceil(8) as usize, 0);
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            len,
            &mut len,
        )
        .expect("GetTokenInformation");
        (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid
    };
    unsafe { CloseHandle(token).expect("CloseHandle") };
    (buffer, sid)
}

/// The published file carries exactly one access rule — an allow for
/// the current user that grants reading — whatever the staging
/// directory inherited is gone. Both SID pointers stay backed by live
/// buffers through the comparison: the token SID by `buffer` (held to
/// the end of the function), the ACE SID by the security descriptor,
/// freed only by `DescriptorGuard`'s Drop — after the assertions,
/// panics included. A mismatch dumps the file's icacls view so the
/// runner's actual rules are visible in the failure.
#[cfg(windows)]
fn assert_dacl_is_current_user_only(label: &str, path: &Path) {
    use std::os::windows::ffi::OsStrExt as _;

    use windows::Win32::Foundation::{LocalFree, ERROR_SUCCESS, GENERIC_READ, HLOCAL};
    use windows::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows::Win32::Security::{
        EqualSid, GetAce, ACL, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    };

    struct DescriptorGuard(PSECURITY_DESCRIPTOR);
    impl Drop for DescriptorGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                let _ = unsafe { LocalFree(Some(HLOCAL(self.0 .0))) };
            }
        }
    }

    let (_buffer, sid) = current_user_sid();

    let name: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor = DescriptorGuard(PSECURITY_DESCRIPTOR::default());
    let status = unsafe {
        GetNamedSecurityInfoW(
            windows::core::PCWSTR(name.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut dacl),
            None,
            &mut descriptor.0,
        )
    };
    assert_eq!(
        status, ERROR_SUCCESS,
        "GetNamedSecurityInfoW reads the published file"
    );
    let (ace_count, ace_type, ace_mask, ace_sid) = unsafe {
        let acl = dacl.read();
        let mut ace: *mut core::ffi::c_void = std::ptr::null_mut();
        GetAce(dacl, 0, &mut ace).expect("GetAce");
        // ACCESS_ALLOWED_ACE layout: the 4-byte header (its first byte
        // is the ACE type), then the 4-byte access mask, then the
        // SID's own bytes.
        let base = ace as *const u8;
        let ace_type = base.read();
        let ace_mask = (base.add(4) as *const u32).read();
        let ace_sid = PSID(base.add(8) as *mut core::ffi::c_void);
        (acl.AceCount, ace_type, ace_mask, ace_sid)
    };
    // The descriptor is still alive here — `ace_sid` points into it.
    if ace_count != 1 {
        let dump = Command::new("icacls")
            .arg(path)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        panic!(
            "{label}: exactly one access rule survives the repair, got {ace_count}; \
             the published file reports:\n{dump}"
        );
    }
    // The one rule is an ALLOW (a deny or audit ACE carries the same
    // SID offset), and it grants reading — the two grant styles are
    // generic rights (the shipped private default's GENERIC_ALL) and
    // specific rights.
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    const FILE_READ_DATA: u32 = 0x0001;
    assert_eq!(
        ace_type, ACCESS_ALLOWED_ACE_TYPE,
        "the one rule is an allow ACE"
    );
    assert!(
        ace_mask & GENERIC_READ.0 != 0 || ace_mask & FILE_READ_DATA != 0,
        "the rule grants reading (mask {ace_mask:#010x})"
    );
    unsafe { EqualSid(ace_sid, sid).expect("the one rule is the current user's") };
    drop(descriptor);
    // Behavioral backstop: the current user can actually read the
    // published bytes through the restricted DACL.
    std::fs::read(path).expect("the published file reads through its DACL");
}

// ---------------------------------------------------------------------------
// perf (#221): the wall-clock harness's observable contract — the
// scenario report, baseline recording, the one-document JSON mode,
// and the --strict exit semantics. Medians are machine-dependent, so
// strict verdicts are driven by margins (an unloseable margin must
// pass, an unmeetable one must fail), never by actual timing.
// ---------------------------------------------------------------------------

#[test]
fn perf_reports_scenarios_and_records_a_baseline() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = blank_doc(tmp.path(), "blank.vsdx");
    let out = run(
        tmp.path(),
        &[
            "perf",
            arg(&doc),
            "--runs",
            "2",
            "--save-baseline",
            "b.json",
        ],
    );
    let stdout = ok(&out);
    for scenario in ["open", "render-svg", "export-png", "export-pdf", "save"] {
        assert!(
            stdout.contains(scenario),
            "scenario {scenario} reported: {stdout}"
        );
    }
    let baseline: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(tmp.path().join("b.json")).unwrap()).unwrap();
    assert_eq!(baseline["schema"], "tarahi-perf-baseline/1");
    for scenario in ["open", "render-svg", "export-png", "export-pdf", "save"] {
        assert!(
            baseline["scenarios"][scenario].is_number(),
            "baseline records {scenario}: {baseline}"
        );
    }
}

#[test]
fn perf_strict_passes_a_loose_margin_and_fails_a_tight_one() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = blank_doc(tmp.path(), "blank.vsdx");
    let base = tmp.path().join("b.json");
    ok(&run(
        tmp.path(),
        &[
            "perf",
            arg(&doc),
            "--runs",
            "2",
            "--save-baseline",
            arg(&base),
        ],
    ));
    // Noise detection cannot fire at that threshold and no run loses
    // that margin: strict passes regardless of machine speed.
    ok(&run(
        tmp.path(),
        &[
            "perf",
            arg(&doc),
            "--runs",
            "2",
            "--baseline",
            arg(&base),
            "--strict",
            "--margin",
            "1000000",
            "--load-threshold",
            "1000000",
        ],
    ));
    // The unmeetable budget fails every scenario — exit 1 without
    // depending on how fast this machine is.
    let out = run(
        tmp.path(),
        &[
            "perf",
            arg(&doc),
            "--runs",
            "2",
            "--baseline",
            arg(&base),
            "--strict",
            "--margin",
            "0.0001",
            "--load-threshold",
            "1000000",
        ],
    );
    assert_eq!(out.status.code(), Some(1), "over-budget strict exits 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("strict budgets FAILED") && stderr.contains("exceeds the budget"),
        "stderr: {stderr}"
    );
}

#[test]
fn perf_strict_requires_a_baseline() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = blank_doc(tmp.path(), "blank.vsdx");
    let out = run(tmp.path(), &["perf", arg(&doc), "--strict"]);
    assert!(
        !out.status.success(),
        "--strict without --baseline is a usage error"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("--baseline"),
        "stderr names the requirement: {stderr}"
    );
}

#[test]
fn perf_json_is_one_parseable_document() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = blank_doc(tmp.path(), "blank.vsdx");
    let out = run(tmp.path(), &["perf", arg(&doc), "--runs", "2", "--json"]);
    let stdout = ok(&out);
    let report: serde_json::Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("one JSON document: {e}: {stdout}"));
    let scenarios = report["scenarios"].as_array().expect("scenarios array");
    assert_eq!(
        scenarios.len(),
        5,
        "the pipeline's five scenarios: {report}"
    );
    assert_eq!(report["strict"], false);
    for s in scenarios {
        assert!(
            s["name"].is_string() && s["median_ms"].is_number() && s["noisy"].is_boolean(),
            "scenario record shape: {s}"
        );
    }
}

// #616: user text an XML 1.0 document cannot encode is refused at the
// command door — the CLI exits non-zero, writes nothing, and the
// stderr names the offending U+XXXX.

#[test]
fn edit_refuses_text_carrying_an_xml_illegal_character() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = shape_doc(tmp.path(), "in.vsdx");

    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "bad.vsdx",
            "--text",
            "page:1/shape:1",
            "bad \u{1}char",
        ],
    );
    let stderr = fails(&out);
    assert!(
        stderr.contains("U+0001"),
        "the refusal names the character: {stderr}"
    );
    assert!(
        !tmp.path().join("bad.vsdx").exists(),
        "the refused edit wrote nothing"
    );

    // The noncharacter class refuses the same way.
    let out = run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "bad2.vsdx",
            "--cell",
            "page:1/shape:1",
            "Comment",
            "ce\u{FFFE}ll",
        ],
    );
    let stderr = fails(&out);
    assert!(
        stderr.contains("U+FFFE"),
        "the refusal names the character: {stderr}"
    );
    assert!(!tmp.path().join("bad2.vsdx").exists());

    // Legal control characters keep applying.
    ok(&run(
        tmp.path(),
        &[
            "edit",
            arg(&doc),
            "-o",
            "good.vsdx",
            "--text",
            "page:1/shape:1",
            "tab\tand\nnewline",
        ],
    ));
    assert!(tmp.path().join("good.vsdx").exists());
}
