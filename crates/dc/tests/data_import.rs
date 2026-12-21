//! `dc data import` CLI contract (#32 W2.1): the subcommand the
//! issue calls "the stable test driver for W2–W4". The acceptance
//! gate — CSV/JSON/SQLite/Excel import reports the W0-witnessed
//! recordset (6 columns, 8 rows, key = Step_ID) — runs the BINARY,
//! not the library: what these tests pin is what every later wave's
//! CLI tests will grep. The CSV is the tracked corpus fixture (the
//! flat export of the workbook the owner data-linked in Visio 2016)
//! and the `.xlsx` beside it is that workbook itself (#605 W3.1);
//! the JSON and SQLite siblings are authored beside it in a tempdir
//! from the SAME rows through dc-data's own model, so the four
//! reports come out byte-identical (each source names its
//! recordset `visio_basic_flowchart_test`: file stem three times,
//! table name once).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dc_bin() -> PathBuf {
    std::env::var_os("CARGO_BIN_EXE_dc").unwrap().into()
}

fn run(args: &[&str]) -> Output {
    Command::new(dc_bin())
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

/// The full report every tier-1 source of the corpus rows must print
/// — columns padded to the widest name ("Shape_Name"/"Department",
/// 10), two spaces, then the inferred type; the key line closes.
const WITNESSED_REPORT: &str = "\
recordset: visio_basic_flowchart_test
rows: 8
columns: 6
  Step_ID     number
  Shape_Name  string
  Label       string
  Department  string
  Owner       string
  SLA_Hours   number
key: Step_ID
";

/// The corpus CSV — the W0-witnessed recordset, reported whole
/// (W2.1's acceptance gate, CSV third).
#[test]
fn csv_import_reports_the_witnessed_recordset() {
    let out = run(&["data", "import", &corpus_csv().display().to_string()]);
    assert_eq!(ok(&out), WITNESSED_REPORT);
}

/// JSON and SQLite carrying the same rows report the same
/// recordset, byte-identical down to the name (the remaining
/// thirds of the acceptance gate).
#[test]
fn json_and_sqlite_imports_report_the_same_recordset() {
    let tmp = tempfile::tempdir().unwrap();
    let csv = dc_data::from_csv(&corpus_csv()).unwrap();

    // The JSON sibling: the same rows as an array of row objects.
    let json_path = tmp.path().join("visio_basic_flowchart_test.json");
    let rows_json: Vec<String> = csv
        .rows
        .iter()
        .map(|row| {
            let fields = csv
                .columns
                .iter()
                .zip(row)
                .map(|(c, v)| match v {
                    dc_data::Value::Number(n) => format!("\"{}\":{}", c.name, n),
                    _ => format!("\"{}\":{}", c.name, serde_json::json!(v.render())),
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{fields}}}")
        })
        .collect();
    std::fs::write(&json_path, format!("[{}]", rows_json.join(","))).unwrap();

    // The SQLite sibling: the same rows in the like-named table.
    let db_path = tmp.path().join("visio_basic_flowchart_test.db");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "CREATE TABLE visio_basic_flowchart_test (
             Step_ID REAL, Shape_Name TEXT, Label TEXT,
             Department TEXT, Owner TEXT, SLA_Hours REAL);
         INSERT INTO visio_basic_flowchart_test VALUES
             (100,'Start/End','Start Order Process','Sales','Alex Morgan',1),
             (200,'Process','Receive Customer Order','Sales','Alex Morgan',2),
             (300,'Decision','Inventory Available?','Warehouse','Samira Patel',4),
             (400,'Process','Pick and Pack Items','Warehouse','Samira Patel',8),
             (500,'Subprocess','Backorder Fulfillment','Procurement','Liam Chen',48),
             (600,'Document','Generate Shipping Label','Logistics','Jordan Taylor',1),
             (700,'Data','Update CRM Tracking','IT / Ops','System Automated',0),
             (800,'Start/End','Order Complete','Logistics','Jordan Taylor',1);",
    )
    .unwrap();
    drop(conn);

    let json = run(&["data", "import", &json_path.display().to_string()]);
    assert_eq!(ok(&json), WITNESSED_REPORT, "the JSON source");

    let sql = run(&[
        "data",
        "import",
        &db_path.display().to_string(),
        "--table",
        "visio_basic_flowchart_test",
    ]);
    assert_eq!(ok(&sql), WITNESSED_REPORT, "the SQLite source");
}

/// A recordset with no unique non-empty column says so on the key
/// line — the author must pick or forgo the key (Visio's model),
/// and the report must not pretend otherwise.
#[test]
fn import_without_a_keyable_column_reports_none() {
    let tmp = tempfile::tempdir().unwrap();
    let csv = tmp.path().join("dupes.csv");
    std::fs::write(&csv, "id,ref\n1,a\n1,a\n").unwrap();
    let out = run(&["data", "import", &csv.display().to_string()]);
    let stdout = ok(&out);
    assert!(stdout.contains("key: (none"), "stdout: {stdout}");
}

/// Control characters are legal in names — a quoted CSV header
/// field may carry an embedded newline (RFC 4180) — but the report
/// is line-oriented and grepped by W2–W4's tests: every name stays
/// on ONE line, escaped, and can never forge a `key:` (or any
/// other) report line. (The recordset-name half of the coverage
/// lives in the Unix-only test below — Win32 filenames cannot carry
/// control characters at all.)
#[test]
fn control_characters_in_names_stay_on_one_report_line() {
    let tmp = tempfile::tempdir().unwrap();
    // The first header field carries a newline, and the second's
    // name would FORGE a key line if printed raw (data values never
    // print — names are the vector). Plain filename: the multiline
    // names ride INSIDE the file, which every host filesystem takes.
    let csv = tmp.path().join("multiline.csv");
    std::fs::write(&csv, "\"Order\nID\",\"plain\nkey: forged\"\n1,a\n").unwrap();
    let out = run(&["data", "import", &csv.display().to_string()]);
    let stdout = ok(&out);

    // Both multiline names render escaped, each on ONE line, and the
    // report carries exactly one key line: the real one, naming the
    // escaped column — never a line forged from the second name's
    // embedded text.
    assert!(stdout.contains("Order\\nID"), "stdout: {stdout}");
    assert_eq!(
        stdout.lines().filter(|l| l.starts_with("key:")).count(),
        1,
        "stdout: {stdout}"
    );
    assert!(stdout.contains("key: Order\\nID"), "stdout: {stdout}");
    assert!(
        !stdout.lines().any(|l| l == "key: forged"),
        "stdout: {stdout}"
    );
}

/// The recordset name itself — the file stem — can carry a newline
/// on the platforms whose filesystem allows it. Win32 rejects
/// control characters in filenames outright (os error 123, the CI
/// failure that split this out), so this half of the escape
/// coverage is Unix-gated; the escaping is the one shared
/// `escape_name` either way.
#[cfg(unix)]
#[test]
fn a_newline_file_stem_reports_escaped_on_one_line() {
    let tmp = tempfile::tempdir().unwrap();
    let csv = tmp.path().join("bad\nname.csv");
    std::fs::write(&csv, "v\n1\n").unwrap();
    let out = run(&["data", "import", &csv.display().to_string()]);
    let stdout = ok(&out);
    assert!(stdout.contains("recordset: bad\\nname"), "stdout: {stdout}");
    assert_eq!(
        stdout
            .lines()
            .filter(|l| l.starts_with("recordset:"))
            .count(),
        1,
        "stdout: {stdout}"
    );
}

// ---------------------------------------------------------------------------
// The refusal contracts: extension dispatch and --table hygiene are
// flag surface, checked before any source is read (the fixtureless
// paths prove that ordering too — no file needs to exist).
// ---------------------------------------------------------------------------

#[test]
fn an_unknown_extension_is_refused_with_the_supported_set() {
    let out = run(&["data", "import", "notes.txt"]);
    let stderr = fails(&out);
    assert!(
        stderr.contains("cannot infer a source format") && stderr.contains(".csv"),
        "stderr: {stderr}"
    );
}

#[test]
fn a_sqlite_source_without_table_is_refused() {
    let out = run(&["data", "import", "flowchart.db"]);
    let stderr = fails(&out);
    assert!(stderr.contains("needs --table"), "stderr: {stderr}");
}

#[test]
fn table_against_a_file_source_is_refused() {
    let out = run(&["data", "import", "flowchart.csv", "--table", "whatever"]);
    let stderr = fails(&out);
    assert!(stderr.contains("does not apply"), "stderr: {stderr}");
}

/// The corpus Excel sibling (#605 W3.1's gate, CLI half): the
/// workbook reports the same recordset as its CSV, and `--table`
/// naming its single worksheet reads the same data — the flag is the
/// multi-recordset picker for workbooks exactly as for databases.
#[test]
fn xlsx_import_reports_the_witnessed_recordset() {
    let xlsx = corpus_csv().with_extension("xlsx");
    let out = run(&["data", "import", &xlsx.display().to_string()]);
    assert_eq!(ok(&out), WITNESSED_REPORT);

    let out = run(&[
        "data",
        "import",
        &xlsx.display().to_string(),
        "--table",
        "visio_basic_flowchart_test",
    ]);
    assert_eq!(ok(&out), WITNESSED_REPORT);

    // An unknown worksheet is refused naming the workbook's sheets.
    let out = run(&[
        "data",
        "import",
        &xlsx.display().to_string(),
        "--table",
        "nope",
    ]);
    let stderr = fails(&out);
    assert!(
        stderr.contains("is not among the workbook's worksheets")
            && stderr.contains("visio_basic_flowchart_test"),
        "stderr: {stderr}"
    );
}
