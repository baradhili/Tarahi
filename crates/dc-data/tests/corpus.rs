//! #32 W1 corpus gate: the tracked CSV fixture — the flat export of
//! the workbook the owner data-linked in Visio 2016 — imports as the
//! recordset the W0 part-schema note witnessed in the drawing's own
//! data parts (`Analysis/data-linking-parts.md`, outer repo): six
//! columns in source order, the two numerics inferred, eight rows,
//! and `Step_ID` — the author-chosen `PrimaryKey` — as the detected
//! key. The two rows Visio left unplaced (RowID 5 and 8) are rows of
//! the snapshot here too: the cache holds all rows, placed or not.

use std::path::Path;

use dc_data::{ColumnType, Value};

fn corpus_csv() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/imported/visio_basic_flowchart_test.csv")
}

#[test]
fn corpus_csv_imports_as_the_witnessed_recordset() {
    let rs = dc_data::from_csv(&corpus_csv()).expect("the corpus CSV parses");
    assert_eq!(rs.name, "visio_basic_flowchart_test");

    let names: Vec<&str> = rs.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Step_ID",
            "Shape_Name",
            "Label",
            "Department",
            "Owner",
            "SLA_Hours"
        ],
    );
    let types: Vec<ColumnType> = rs.columns.iter().map(|c| c.ty).collect();
    assert_eq!(
        types,
        [
            ColumnType::Number, // Step_ID
            ColumnType::String, // Shape_Name
            ColumnType::String, // Label
            ColumnType::String, // Department
            ColumnType::String, // Owner
            ColumnType::Number, // SLA_Hours
        ],
    );

    assert_eq!(rs.rows.len(), 8);
    // Row 1 — Visio's RowID 1, linked to ShapeID 31.
    assert_eq!(
        rs.rows[0],
        vec![
            Value::Number(100.0),
            Value::String("Start/End".into()),
            Value::String("Start Order Process".into()),
            Value::String("Sales".into()),
            Value::String("Alex Morgan".into()),
            Value::Number(1.0),
        ],
    );
    // Row 8 — unplaced in the drawing, still a snapshot row.
    assert_eq!(
        rs.rows[7],
        vec![
            Value::Number(800.0),
            Value::String("Start/End".into()),
            Value::String("Order Complete".into()),
            Value::String("Logistics".into()),
            Value::String("Jordan Taylor".into()),
            Value::Number(1.0),
        ],
    );

    // The author-chosen PrimaryKey, recovered by detection.
    assert_eq!(rs.detect_key(), Some(0));
    assert_eq!(rs.column_index("Step_ID"), Some(0));
}

/// The parity statement the tier-1 readers owe: the same source data,
/// whatever its format, yields the same recordset (columns, types,
/// rows — the name is the source's own: stem vs table). The Excel
/// half is #605 W3.1's acceptance gate verbatim: the corpus Excel
/// sibling imports as the same recordset as its CSV.
#[test]
fn corpus_rows_round_trip_through_sqlite_json_and_xlsx_readers() {
    let csv = dc_data::from_csv(&corpus_csv()).unwrap();

    // The corpus's own Excel sibling — same stem, one visible
    // worksheet, so the nameless read takes it.
    let xlsx = dc_data::from_xlsx(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/imported/visio_basic_flowchart_test.xlsx"),
        None,
    )
    .unwrap();

    // The same eight rows in a SQLite table.
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("flowchart.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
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
    let sql = dc_data::from_sqlite(&db, "visio_basic_flowchart_test").unwrap();

    // And as a JSON array of row objects.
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
                    Value::Number(n) => format!("\"{}\":{}", c.name, n),
                    _ => format!("\"{}\":{}", c.name, serde_json::json!(v.render())),
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{rows}}}", rows = fields)
        })
        .collect();
    std::fs::write(&json_path, format!("[{}]", rows_json.join(","))).unwrap();
    let json = dc_data::from_json(&json_path).unwrap();

    for (format, rs) in [("sqlite", &sql), ("json", &json), ("xlsx", &xlsx)] {
        assert_eq!(rs.columns, csv.columns, "{format}: same columns and types");
        assert_eq!(rs.rows, csv.rows, "{format}: same rows");
        assert_eq!(rs.detect_key(), Some(0), "{format}: same key suggestion");
    }
    // Names are each source's own: stem for files, table for SQLite.
    assert_eq!(sql.name, "visio_basic_flowchart_test");
    assert_eq!(json.name, "visio_basic_flowchart_test");
    // The workbook names the recordset after its FILE stem, the W0
    // witness — not the worksheet.
    assert_eq!(xlsx.name, "visio_basic_flowchart_test");
}
