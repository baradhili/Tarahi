//! `dc data export` CLI contract (#605 W4.4): the export direction —
//! a recordset's cached snapshot written back out as CSV. The
//! acceptance gate is the wave's own round trip: import → link →
//! edit the source → refresh (the cache takes the change) → export
//! reproduces the source rows, read back through dc-data's own CSV
//! reader as the recordset the edited source imports as.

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

fn corpus_csv() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/imported/visio_basic_flowchart_test.csv")
}

/// The W4.4 acceptance gate, end to end through the binaries: embed
/// the corpus rows, link them onto shapes, EDIT the source and
/// refresh (the cache takes the change — including a row the
/// original never carried), and export: the exported CSV re-imports
/// as the recordset the edited source imports as, byte-identical to
/// it down to the fields.
#[test]
fn export_round_trips_the_refreshed_source_rows() {
    let tmp = tempfile::tempdir().unwrap();
    let csv = corpus_csv();
    let linked = tmp.path().join("linked.vsdx");

    // import → link (a bound shape is what makes the cache live).
    ok(&run(&[
        "data".into(),
        "import".into(),
        s(&csv),
        "-o".into(),
        s(&linked),
    ]));
    ok(&run(&[
        "data".into(),
        "link".into(),
        s(&linked),
        "-o".into(),
        s(linked.with_extension("l2.vsdx")),
        "--match".into(),
        "Step_ID".into(),
    ]));
    let linked = linked.with_extension("l2.vsdx");

    // The edited source: one changed value, one row the original
    // never carried.
    let edited = tmp.path().join("edited.csv");
    std::fs::write(
        &edited,
        concat!(
            "Step_ID,Shape_Name,Label,Department,Owner,SLA_Hours\n",
            "100,Start/End,Start Order Process,Sales,Reviewed,1\n",
            "200,Process,Receive Customer Order,Sales,Alex Morgan,2\n",
            "300,Decision,Inventory Available?,Warehouse,Samira Patel,4\n",
            "400,Process,Pick and Pack Items,Warehouse,Samira Patel,8\n",
            "500,Subprocess,Backorder Fulfillment,Procurement,Liam Chen,48\n",
            "600,Document,Generate Shipping Label,Logistics,Jordan Taylor,1\n",
            "700,Data,Update CRM Tracking,IT / Ops,System Automated,0\n",
            "800,Start/End,Order Complete,Logistics,Jordan Taylor,1\n",
            "900,Process,Follow-up Call,Sales,Alex Morgan,2\n",
        ),
    )
    .unwrap();
    let refreshed = tmp.path().join("refreshed.vsdx");
    ok(&run(&[
        "data".into(),
        "refresh".into(),
        s(&linked),
        "--source".into(),
        s(&edited),
        "-o".into(),
        s(&refreshed),
    ]));

    // Export the refreshed cache.
    let exported = tmp.path().join("exported.csv");
    let export_out = run(&[
        "data".into(),
        "export".into(),
        s(&refreshed),
        "-o".into(),
        s(&exported),
    ]);
    let report = ok(&export_out);
    assert!(
        report.contains("recordset: 1")
            && report.contains("name: visio_basic_flowchart_test")
            && report.contains("rows: 9")
            && report.contains("columns: 6")
            && report.contains(&format!("wrote: {}", exported.display())),
        "the report tells the export's story:\n{report}"
    );

    // The gate: the export re-imports as the recordset the EDITED
    // source imports as (columns, types, rows — the name is each
    // file's own stem).
    let out_rs = dc_data::from_csv(&exported).unwrap();
    let edited_rs = dc_data::from_csv(&edited).unwrap();
    assert_eq!(out_rs.columns, edited_rs.columns);
    assert_eq!(out_rs.rows, edited_rs.rows);
    assert_eq!(out_rs.detect_key(), edited_rs.detect_key());
    // The refreshed values really rode along.
    assert_eq!(out_rs.rows[0][4].render(), "Reviewed");
    assert_eq!(out_rs.rows[8][0].render(), "900");

    // And the export never touched the package it read.
    assert!(refreshed.exists());
}

/// The export's copy contract and refusals: `-o` may not name the
/// input (or an alias), a package without data parts says so naming
/// the import step, and an extension the writer does not carry is
/// refused naming what does.
#[test]
fn export_refuses_the_copy_contract_and_names_its_formats() {
    let tmp = tempfile::tempdir().unwrap();
    let csv = corpus_csv();
    let pkg = tmp.path().join("pkg.vsdx");
    ok(&run(&[
        "data".into(),
        "import".into(),
        s(&csv),
        "-o".into(),
        s(&pkg),
    ]));

    // -o naming the input itself.
    let stderr = fails(&run(&[
        "data".into(),
        "export".into(),
        s(&pkg),
        "-o".into(),
        s(&pkg),
    ]));
    assert!(stderr.contains("names the input file itself"), "{stderr}");

    // An unknown extension.
    let stderr = fails(&run(&[
        "data".into(),
        "export".into(),
        s(&pkg),
        "-o".into(),
        s(tmp.path().join("out.txt")),
    ]));
    assert!(
        stderr.contains("cannot infer an export format") && stderr.contains(".csv"),
        "{stderr}"
    );

    // A package without data parts.
    let stderr = fails(&run(&[
        "data".into(),
        "export".into(),
        s(corpus("connectors1.vsdx")),
        "-o".into(),
        s(tmp.path().join("out.csv")),
    ]));
    assert!(stderr.contains("no data-linking parts"), "{stderr}");
}

fn corpus(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/imported")
        .join(relative)
}

/// The W4.5a gate through the binaries: the refreshed package's
/// recordset exported as a WORKBOOK re-imports through the W3.1
/// reader as the recordset the edited source imports as — the
/// workbook's own typing (numeric columns as numbers) is what makes
/// the equality hold.
#[test]
fn exported_workbooks_re_import_through_the_excel_reader() {
    let tmp = tempfile::tempdir().unwrap();
    let csv = corpus_csv();
    let embedded = tmp.path().join("embedded.vsdx");
    ok(&run(&[
        "data".into(),
        "import".into(),
        s(&csv),
        "-o".into(),
        s(&embedded),
    ]));

    let exported = tmp.path().join("exported.xlsx");
    let out = run(&[
        "data".into(),
        "export".into(),
        s(&embedded),
        "-o".into(),
        s(&exported),
    ]);
    let report = ok(&out);
    assert!(
        report.contains("recordset: 1")
            && report.contains("rows: 8")
            && report.contains(&format!("wrote: {}", exported.display())),
        "the report tells the export's story:\n{report}"
    );

    let out_rs = dc_data::from_xlsx(&exported, None).unwrap();
    let src_rs = dc_data::from_csv(&csv).unwrap();
    assert_eq!(out_rs.columns, src_rs.columns, "same columns and types");
    assert_eq!(out_rs.rows, src_rs.rows, "same rows");
    assert_eq!(out_rs.detect_key(), src_rs.detect_key());
}
