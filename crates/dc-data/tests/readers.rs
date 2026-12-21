//! Reader edge coverage: CSV quoting/BOM/ragged rows, JSON shape and
//! key order, SQLite typing and identifier guard — the failure modes
//! the corpus fixture's clean export does not exercise.

use std::io::Write;
use std::path::PathBuf;

use dc_data::{ColumnType, DataError, Value};

fn write_temp(name: &str, content: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(content).unwrap();
    (dir, path)
}

// --- CSV -----------------------------------------------------------------

#[test]
fn csv_quoting_bom_and_crlf_survive() {
    let body = concat!(
        "Name,Note,Score\r\n",
        "\"Comma, in name\",\"line one\nline two\",1.5\r\n",
        "plain,\"quote \"\"inside\"\"\",\r\n",
    );
    let (dir, path) = write_temp("edges.csv", format!("\u{feff}{body}").as_bytes());
    let rs = dc_data::from_csv(&path).unwrap();
    drop(dir);

    let names: Vec<&str> = rs.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Name", "Note", "Score"]); // BOM did not stick
    assert_eq!(rs.rows[0][0], Value::String("Comma, in name".into()));
    assert_eq!(rs.rows[0][1], Value::String("line one\nline two".into()));
    assert_eq!(rs.rows[0][2], Value::Number(1.5));
    assert_eq!(rs.rows[1][1], Value::String("quote \"inside\"".into()));
    assert!(rs.rows[1][2].is_empty());
}

#[test]
fn csv_rejects_duplicate_headers() {
    let (dir, path) = write_temp("dup.csv", b"a,b,a\n1,2,3\n");
    assert!(matches!(
        dc_data::from_csv(&path),
        Err(DataError::DuplicateColumn(_))
    ));
    drop(dir);
}

#[test]
fn csv_rejects_ragged_rows() {
    let (dir, path) = write_temp("ragged.csv", b"a,b\n1\n");
    assert!(dc_data::from_csv(&path).is_err());
    drop(dir);
}

// --- JSON ----------------------------------------------------------------

#[test]
fn json_columns_follow_first_appearance_order() {
    let (dir, path) = write_temp("order.json", b"[{\"z\":1,\"a\":\"x\"},{\"q\":true}]");
    let rs = dc_data::from_json(&path).unwrap();
    drop(dir);
    let names: Vec<&str> = rs.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["z", "a", "q"]);
    // A key a later row lacks reads Empty; a boolean is its text.
    assert!(rs.rows[1][1].is_empty());
    assert_eq!(rs.rows[1][2], Value::String("true".into()));
}

#[test]
fn json_value_kinds_map_to_the_model() {
    let (dir, path) = write_temp(
        "kinds.json",
        br#" [{"n":2.5,"s":"text","nil":null,"obj":{"k":1},"arr":[1,2],"neg":-3,"e":""}] "#,
    );
    let rs = dc_data::from_json(&path).unwrap();
    drop(dir);
    let row = &rs.rows[0];
    assert_eq!(row[0], Value::Number(2.5));
    assert_eq!(row[1], Value::String("text".into()));
    assert!(row[2].is_empty());
    assert_eq!(row[3], Value::String("{\"k\":1}".into()));
    assert_eq!(row[4], Value::String("[1,2]".into()));
    assert_eq!(row[5], Value::Number(-3.0));
    // An explicit empty string is text, not the Empty cell.
    assert_eq!(row[6], Value::String(String::new()));
}

#[test]
fn json_bom_is_stripped() {
    let (dir, path) = write_temp("bom.json", "\u{feff}[{\"a\":1}]".as_bytes());
    assert!(dc_data::from_json(&path).is_ok());
    drop(dir);
}

#[test]
fn json_must_be_an_array_of_objects() {
    // A non-array top level is a SHAPE failure (Category::Data),
    // distinct from syntax damage.
    let (dir, path) = write_temp("scalar.json", br#"{"a":1}"#);
    assert!(matches!(
        dc_data::from_json(&path),
        Err(DataError::JsonShape)
    ));
    drop(dir);

    // Truncated input is still a syntax error, not a shape one.
    let (dir, path) = write_temp("truncated.json", b"[{\"a\":1");
    assert!(matches!(dc_data::from_json(&path), Err(DataError::Json(_))));
    drop(dir);

    let (dir, path) = write_temp("elems.json", b"[1,\"two\"]");
    assert!(matches!(
        dc_data::from_json(&path),
        Err(DataError::JsonShape)
    ));
    drop(dir);

    let (dir, path) = write_temp("mixed.json", br#"[{"a":1},3]"#);
    assert!(matches!(
        dc_data::from_json(&path),
        Err(DataError::JsonShape)
    ));
    drop(dir);
}

// --- SQLite --------------------------------------------------------------

#[test]
fn sqlite_values_map_by_dynamic_type() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("kinds.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE t (i INTEGER, f REAL, s TEXT, n TEXT, zero INTEGER);
         INSERT INTO t VALUES (7, 2.5, 'x', NULL, 0);",
    )
    .unwrap();
    let rs = dc_data::from_sqlite(&db, "t").unwrap();
    drop(conn);

    assert_eq!(rs.name, "t");
    assert_eq!(rs.rows[0][0], Value::Number(7.0));
    assert_eq!(rs.rows[0][1], Value::Number(2.5));
    assert_eq!(rs.rows[0][2], Value::String("x".into()));
    assert!(rs.rows[0][3].is_empty());
    // Zero is a number, not empty.
    assert_eq!(rs.rows[0][4], Value::Number(0.0));
}

#[test]
fn sqlite_mixed_dynamic_types_degrade_to_text() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("mixed.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE t (a);
         INSERT INTO t VALUES (100);      -- integer, no declared affinity
         INSERT INTO t VALUES ('abc');    -- text in the same column
         CREATE TABLE b (x);
         INSERT INTO b VALUES (X'00');",
    )
    .unwrap();
    drop(conn);

    let rs = dc_data::from_sqlite(&db, "t").unwrap();
    assert_eq!(rs.columns[0].ty, ColumnType::String);
    assert_eq!(rs.rows[0][0], Value::String("100".into()));

    // A BLOB anywhere is an error naming the column.
    let err = dc_data::from_sqlite(&db, "b").unwrap_err();
    assert!(matches!(err, DataError::Blob { .. }), "{err}");
}

#[test]
fn sqlite_rejects_invalid_utf8_text() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("badtext.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE bad (s TEXT);
         -- SQLite stores TEXT without an encoding check: a lone 0x80
         -- is invalid UTF-8.
         INSERT INTO bad VALUES (CAST(X'80' AS TEXT));
         CREATE TABLE ok (s TEXT);
         -- C3 A9 is 'é': valid UTF-8, same storage route.
         INSERT INTO ok VALUES (CAST(X'C3A9' AS TEXT));",
    )
    .unwrap();
    drop(conn);

    // The invalid text fails the import instead of silently becoming
    // replacement characters — distinct bad bytes must not collapse.
    let err = dc_data::from_sqlite(&db, "bad").unwrap_err();
    assert!(
        matches!(err, DataError::InvalidText { ref column, offset: 0 } if column == "s"),
        "{err}"
    );

    // Valid multi-byte text through the same route imports as-is.
    let rs = dc_data::from_sqlite(&db, "ok").unwrap();
    assert_eq!(rs.rows[0][0], Value::String("é".into()));
}

#[test]
fn sqlite_non_finite_real_reads_as_text() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("inf.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE t (r REAL, neg REAL, finite REAL);
         -- 1e999 overflows to +inf, -9e999 to -inf (NaN would be NULL).
         INSERT INTO t VALUES (1e999, -9e999, 2.5);
         INSERT INTO t VALUES (1.5, 2.5, 3.5);",
    )
    .unwrap();
    drop(conn);

    let rs = dc_data::from_sqlite(&db, "t").unwrap();
    // The infinity-carrying columns degrade to text — inf as its
    // text form, the finite values coerced to theirs.
    assert_eq!(rs.columns[0].ty, ColumnType::String);
    assert_eq!(rs.rows[0][0], Value::String("inf".into()));
    assert_eq!(rs.rows[1][0], Value::String("1.5".into()));
    assert_eq!(rs.columns[1].ty, ColumnType::String);
    assert_eq!(rs.rows[0][1], Value::String("-inf".into()));
    // An all-finite column keeps its numeric type.
    assert_eq!(rs.columns[2].ty, ColumnType::Number);
    assert_eq!(rs.rows[0][2], Value::Number(2.5));
}

#[test]
fn sqlite_rejects_unquotable_identifiers() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("none.db");
    rusqlite::Connection::open(&db).unwrap();
    assert!(matches!(
        dc_data::from_sqlite(&db, "ta\"ble"),
        Err(DataError::BadTable(_))
    ));
    assert!(matches!(
        dc_data::from_sqlite(&db, ""),
        Err(DataError::BadTable(_))
    ));
}

/// The giant-ID case, across all three readers: integers an f64
/// cannot hold exactly (beyond 2^53) keep their decimal text instead
/// of rounding — distinct IDs must not merge, and the ID column must
/// stay key-detectable.
#[test]
fn giant_integer_ids_stay_distinct_across_readers() {
    // 2^53 and 2^53+1 round to the same f64; both must survive.
    let giants = ["9007199254740992", "9007199254740993"];

    // CSV: text fields through the shared classifier.
    let (dir, csv_path) = write_temp(
        "ids.csv",
        format!("id,name\n{},alpha\n{},beta\n", giants[0], giants[1]).as_bytes(),
    );
    let csv = dc_data::from_csv(&csv_path).unwrap();

    // JSON: integer-backed numbers.
    let json_path = dir.path().join("ids.json");
    std::fs::write(
        &json_path,
        format!(
            "[{{\"id\":{},\"name\":\"alpha\"}},{{\"id\":{},\"name\":\"beta\"}}]",
            giants[0], giants[1]
        ),
    )
    .unwrap();
    let json = dc_data::from_json(&json_path).unwrap();

    // SQLite: INTEGER storage.
    let db = dir.path().join("ids.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE ids (id INTEGER, name TEXT);
         INSERT INTO ids VALUES ({}, 'alpha');
         INSERT INTO ids VALUES ({}, 'beta');",
        giants[0], giants[1]
    ))
    .unwrap();
    drop(conn);
    let sql = dc_data::from_sqlite(&db, "ids").unwrap();

    for (format, rs) in [("csv", &csv), ("json", &json), ("sqlite", &sql)] {
        assert_eq!(
            rs.rows[0][0].render(),
            "9007199254740992",
            "{format}: first id exact"
        );
        assert_eq!(
            rs.rows[1][0].render(),
            "9007199254740993",
            "{format}: second id not rounded onto its neighbor"
        );
        assert_ne!(rs.rows[0][0], rs.rows[1][0], "{format}: ids distinct");
        assert_eq!(rs.detect_key(), Some(0), "{format}: id column keyable");
        assert_eq!(
            rs.columns[0].ty,
            ColumnType::String,
            "{format}: text column"
        );
    }
}

/// The crafted-JSON denial cases: fresh keys per row must hit the
/// column cap during the row traversal (before the oversized row or
/// the dense grid is ever collected), a huge row count must hit the
/// row cap, and an oversized file must be refused from metadata
/// before any read.
#[test]
fn crafted_sources_hit_the_import_caps() {
    // 64 rows × 300 fresh keys each: 19,200 distinct columns > the
    // 16,384 cap — a ~1 MB file that would otherwise try to build a
    // 64 × 19,200 grid, and scale quadratically from there.
    let mut body = String::from("[");
    for r in 0..64 {
        if r > 0 {
            body.push(',');
        }
        body.push('{');
        for k in 0..300 {
            if k > 0 {
                body.push(',');
            }
            body.push_str(&format!("\"k{r}_{k}\":1"));
        }
        body.push('}');
    }
    body.push(']');
    let (dir, path) = write_temp("fresh-keys.json", body.as_bytes());
    // Fail-fast: the error fires at the first column over the cap,
    // not after the whole grid is discovered.
    assert!(matches!(
        dc_data::from_json(&path),
        Err(DataError::TooManyColumns { count, limit: 16_384 }) if count == 16_385
    ));

    // The single oversized row: 16,385 fresh keys in row one. The
    // cap fires mid-traversal of that row — the rest of the row is
    // never collected as (key, value) pairs.
    let mut body = String::from("{");
    for k in 0..=16_384 {
        if k > 0 {
            body.push(',');
        }
        body.push_str(&format!("\"k{k}\":1"));
    }
    body.push('}');
    let (wide_dir, wide_path) = write_temp("wide-row.json", format!("[{body}]").as_bytes());
    assert!(matches!(
        dc_data::from_json(&wide_path),
        Err(DataError::TooManyColumns {
            count: 16_385,
            limit: 16_384
        })
    ));
    drop(wide_dir);

    // Row cap, JSON side: one more than the cap of empty rows.
    let path = dir.path().join("many-rows.json");
    let mut body = String::with_capacity(3 * dc_data::MAX_ROWS + 2);
    body.push('[');
    for r in 0..=dc_data::MAX_ROWS {
        if r > 0 {
            body.push(',');
        }
        body.push_str("{\"a\":1}");
    }
    body.push(']');
    std::fs::write(&path, body).unwrap();
    assert!(matches!(
        dc_data::from_json(&path),
        Err(DataError::TooManyRows {
            limit: 1_048_576,
            ..
        })
    ));

    // Row cap, CSV side: minimal one-column rows.
    let path = dir.path().join("many-rows.csv");
    let mut body = String::with_capacity(2 * dc_data::MAX_ROWS + 4);
    body.push_str("id\n");
    for _ in 0..=dc_data::MAX_ROWS {
        body.push_str("1\n");
    }
    std::fs::write(&path, body).unwrap();
    assert!(matches!(
        dc_data::from_csv(&path),
        Err(DataError::TooManyRows { .. })
    ));

    // Size cap: a sparse file set_len'd past the byte cap is
    // refused from metadata, before a single byte is read.
    let path = dir.path().join("huge.json");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(dc_data::MAX_SOURCE_BYTES + 1).unwrap();
    drop(file);
    assert!(matches!(
        dc_data::from_json(&path),
        Err(DataError::SourceTooLarge { .. })
    ));
    assert!(matches!(
        dc_data::from_csv(&path),
        Err(DataError::SourceTooLarge { .. })
    ));
}

/// The rows × columns grid cap: one axis each under its cap, the
/// product over the cell cap — refused before the dense grid is
/// materialized, in all three readers.
#[test]
fn cell_cap_bounds_the_decoded_grid() {
    // JSON: one row of 16,384 keys (at the column cap) plus 513
    // filler rows reusing one of those keys — 8,421,376 cells from
    // a ~230 KB file.
    let mut body = String::from("[{");
    for k in 0..16_384 {
        if k > 0 {
            body.push(',');
        }
        body.push_str(&format!("\"k{k}\":1"));
    }
    body.push_str("},");
    for _ in 0..513 {
        body.push_str("{\"k0\":1},");
    }
    body.pop(); // the trailing comma
    body.push(']');
    let (dir, path) = write_temp("grid-bomb.json", body.as_bytes());
    assert!(matches!(
        dc_data::from_json(&path),
        Err(DataError::TooManyCells {
            limit: 8_388_608,
            ..
        })
    ));

    // CSV: 1,000 columns × 8,389 rows of bare separators.
    let path = dir.path().join("grid-bomb.csv");
    let header: Vec<String> = (0..1_000).map(|c| format!("c{c}")).collect();
    let row = ",".repeat(999);
    let mut body = format!("{header}\n", header = header.join(","));
    for _ in 0..8_389 {
        body.push_str(&row);
        body.push('\n');
    }
    std::fs::write(&path, body).unwrap();
    assert!(matches!(
        dc_data::from_csv(&path),
        Err(DataError::TooManyCells { .. })
    ));

    // SQLite: 1,024 columns × 8,200 rows filled through a recursive
    // INSERT (tiny SQL, wide grid) — 8,396,800 cells.
    let db = dir.path().join("grid-bomb.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    let cols: Vec<String> = (0..1_024).map(|c| format!("c{c}")).collect();
    let nulls: Vec<&str> = std::iter::repeat_n("NULL", 1_024).collect();
    conn.execute_batch(&format!(
        "CREATE TABLE wide ({});\nINSERT INTO wide WITH RECURSIVE cnt(n) AS \
         (VALUES(1) UNION ALL SELECT n+1 FROM cnt LIMIT 8200) SELECT {} FROM cnt;",
        cols.join(","),
        nulls.join(",")
    ))
    .unwrap();
    drop(conn);
    assert!(matches!(
        dc_data::from_sqlite(&db, "wide"),
        Err(DataError::TooManyCells { .. })
    ));
}

/// Views are refused before anything is prepared: a view wrapping an
/// unbounded recursive CTE never yields the row the caps wait for.
#[test]
fn sqlite_rejects_views_before_preparing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("view.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE t (a);
         CREATE VIEW v AS WITH RECURSIVE r(x) AS \
         (VALUES(1) UNION ALL SELECT x FROM r) SELECT count(*) AS n FROM r;",
    )
    .unwrap();
    drop(conn);

    assert!(matches!(
        dc_data::from_sqlite(&db, "v"),
        Err(DataError::NotATable { ref name, kind }) if name == "v" && kind == "view"
    ));
    // Case-insensitive resolution, like SQLite itself.
    assert!(matches!(
        dc_data::from_sqlite(&db, "V"),
        Err(DataError::NotATable { .. })
    ));
    // The table beside it still imports.
    let rs = dc_data::from_sqlite(&db, "t").unwrap();
    assert_eq!(rs.columns[0].name, "a");
}

/// The round-two hardening: a header wider than the column cap is
/// refused before the names are collected, JSON integers beyond the
/// integer ranges keep their exact decimal text (serde_json's own
/// number parse falls back to f64 there), and virtual tables —
/// type='table' in sqlite_master like any other — are refused on
/// their stored definition.
#[test]
fn round_two_caps_and_exactness() {
    // CSV: 16,385 header names (one past the cap).
    let header: Vec<String> = (0..=16_384).map(|c| format!("c{c}")).collect();
    let (dir, path) = write_temp(
        "wide-header.csv",
        format!("{}\n", header.join(",")).as_bytes(),
    );
    assert!(matches!(
        dc_data::from_csv(&path),
        Err(DataError::TooManyColumns {
            count: 16_385,
            limit: 16_384
        })
    ));

    // JSON: integers past u64::MAX and below i64::MIN — the f64
    // fallback would round both 2^64 and 2^64+1 onto one float.
    let path = dir.path().join("giants.json");
    std::fs::write(
        &path,
        "[{\"id\":18446744073709551616},{\"id\":18446744073709551617},\
          {\"id\":-9223372036854775809}]",
    )
    .unwrap();
    let rs = dc_data::from_json(&path).unwrap();
    assert_eq!(rs.rows[0][0].render(), "18446744073709551616", "2^64 exact");
    assert_eq!(
        rs.rows[1][0].render(),
        "18446744073709551617",
        "2^64+1 not rounded onto its neighbor"
    );
    assert_eq!(
        rs.rows[2][0].render(),
        "-9223372036854775809",
        "below i64::MIN exact"
    );
    assert_ne!(rs.rows[0][0], rs.rows[1][0]);
    assert_eq!(rs.detect_key(), Some(0));

    // SQLite: a virtual table (fts5) is type='table' in
    // sqlite_master; the stored definition is what refuses it.
    let db = dir.path().join("vtab.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE plain (a);
         CREATE VIRTUAL TABLE vt USING fts5(content);",
    )
    .unwrap();
    drop(conn);
    assert!(matches!(
        dc_data::from_sqlite(&db, "vt"),
        Err(DataError::NotATable { ref name, kind }) if name == "vt" && kind == "virtual table"
    ));
    // The ordinary table beside it still imports.
    assert!(dc_data::from_sqlite(&db, "plain").is_ok());
}

/// The computed-value bomb: `SELECT *` evaluates GENERATED ALWAYS AS
/// expressions at read time, so a ~2 KB file can ask for an ~800 MB
/// TEXT that no file-size or count cap ever sees. The engine-side
/// length limit refuses the computation itself; the per-value check
/// and the running byte budget are the layers under it.
#[test]
fn sqlite_computed_value_bomb_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("boom.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE boom(id INTEGER, x TEXT GENERATED ALWAYS AS \
         (hex(zeroblob(400000000))));
         INSERT INTO boom(id) VALUES(1);",
    )
    .unwrap();
    drop(conn);

    // Refused — by the engine limit, the value cap, or the budget,
    // whichever sees it first — never a multi-GB hang.
    let start = std::time::Instant::now();
    let result = dc_data::from_sqlite(&db, "boom");
    let elapsed = start.elapsed();
    assert!(result.is_err(), "the computed monster must not import");
    assert!(
        elapsed < std::time::Duration::from_secs(30),
        "refused fast, not ground through: {elapsed:?}"
    );
}

/// The vtab guard must survive schema-text edits: sqlite_master.sql
/// is attacker-writable (PRAGMA writable_schema), and a comment
/// prefix or doubled spacing hides a vtab from any text match while
/// SQLite's parser still registers it. The NO_VTAB compile probe
/// asks the compiler, not the stored text.
#[test]
fn sqlite_vtab_guard_survives_schema_text_edits() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hidden-vtab.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE plain(a);
         CREATE VIRTUAL TABLE vt USING fts5(content);",
    )
    .unwrap();
    // The disguise: doubled spacing and a newline between tokens —
    // whitespace SQLite's parser tolerates (a leading comment, by
    // contrast, makes the schema reparse fail outright, itself a
    // refusal) and poison to any prefix match.
    conn.execute_batch(
        "PRAGMA writable_schema=ON;
         UPDATE sqlite_master
            SET sql = 'CREATE  VIRTUAL\nTABLE vt USING fts5(content)'
          WHERE name = 'vt';
         PRAGMA writable_schema=OFF;",
    )
    .unwrap();
    drop(conn);

    // The db still opens and the vtab still registers (any failure
    // here would mean the disguise broke the schema, not the guard).
    let check = rusqlite::Connection::open(&db).unwrap();
    check
        .query_row("SELECT count(*) FROM vt", [], |r| r.get::<_, i64>(0))
        .unwrap();
    drop(check);

    // And the reader still refuses it, text match or no text match.
    assert!(matches!(
        dc_data::from_sqlite(&db, "vt"),
        Err(DataError::NotATable { ref name, kind }) if name == "vt" && kind == "virtual table"
    ));
    // The ordinary table beside it still imports.
    assert!(dc_data::from_sqlite(&db, "plain").is_ok());
}

/// The printf variant of the computed-value bomb (review round
/// three): `printf('%100000000s','x')` as a generated column makes
/// ~95 MB of text per row from an 8 KB file. Already refused by the
/// same three layers as the zeroblob bomb above — the engine-side
/// length limit rejects the value at compute time, the per-value
/// check guards the copy, the running budget bounds the total. This
/// test pins the vector: printf is a distinct code path inside
/// SQLite, and it refuses in microseconds, costing the suite
/// nothing.
#[test]
fn sqlite_printf_computed_values_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("printf-boom.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE t(id INTEGER, s TEXT GENERATED ALWAYS AS \
         (printf('%100000000s','x')) VIRTUAL);
         INSERT INTO t(id) VALUES(1);
         INSERT INTO t(id) VALUES(2);",
    )
    .unwrap();
    drop(conn);

    let start = std::time::Instant::now();
    let result = dc_data::from_sqlite(&db, "t");
    let elapsed = start.elapsed();
    assert!(result.is_err(), "the printf monster must not import");
    assert!(
        elapsed < std::time::Duration::from_secs(30),
        "refused fast, not ground through: {elapsed:?}"
    );
}

/// Trailing content after the top-level array must not import with
/// the tail silently skipped (`serde_json::from_slice` checked this
/// internally; the bounded visitor needed the bare Deserializer,
/// which dropped it until `end()` was added back).
#[test]
fn json_trailing_content_after_the_array_is_an_error() {
    let (dir, path) = write_temp("trailing.json", b"[{\"a\":1}] garbage");
    assert!(matches!(dc_data::from_json(&path), Err(DataError::Json(_))));
    drop(dir);

    let (dir, path) = write_temp("two-arrays.json", b"[{\"a\":1}][{\"a\":2}]");
    assert!(matches!(dc_data::from_json(&path), Err(DataError::Json(_))));
    drop(dir);

    // Whitespace-only trailing is fine.
    let (dir, path) = write_temp("clean.json", b"[{\"a\":1}] \n");
    assert!(dc_data::from_json(&path).is_ok());
    drop(dir);
}

/// The row cap must outrank the syntax artifacts of stopping early:
/// the bounded visitor returns one row past the cap with the array
/// unclosed, and for any array longer than cap+1 elements
/// serde_json's `end_seq` then reports TrailingCharacters — a
/// syntax-classified error that masks the row-cap refusal unless
/// the overflow flag is checked BEFORE the parse result. (The
/// exactly cap+1 case alone happens to close its bracket and reach
/// the flag check as Ok; it stays covered above in
/// `crafted_sources_hit_the_import_caps`.)
#[test]
fn json_row_cap_survives_an_unclosed_array() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("over-cap.json");
    let mut body = String::with_capacity(3 * dc_data::MAX_ROWS + 16);
    body.push('[');
    for r in 0..=dc_data::MAX_ROWS + 1 {
        if r > 0 {
            body.push(',');
        }
        body.push_str("{\"a\":1}");
    }
    body.push(']');
    std::fs::write(&path, body).unwrap();
    assert!(matches!(
        dc_data::from_json(&path),
        Err(DataError::TooManyRows { .. })
    ));
}

/// The per-row byte budget: a wide table's computed value, under
/// the 64 MiB single-value cap but over the per-row share of the
/// byte budget (budget / column count), must be refused at
/// evaluation. This table's one 60 MB generated value passes the
/// single-value cap and the aggregate budget both — without the
/// tightened engine-side length limit it imports, materializing a
/// row heavier than anything a file source of the whole budget
/// could ever carry.
#[test]
fn sqlite_wide_computed_rows_are_refused_per_row() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("wide-row.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    // 5 columns → the per-value share is 256 MiB / 5 ≈ 51.2 MiB;
    // hex(zeroblob(30000000)) computes a 60 MB string — over the
    // share, under the 64 MiB single-value cap.
    conn.execute_batch(
        "CREATE TABLE t(id INTEGER, a TEXT, b TEXT, c TEXT, \
         g TEXT GENERATED ALWAYS AS (hex(zeroblob(30000000))));
         INSERT INTO t(id, a, b, c) VALUES(1, 'x', 'y', 'z');",
    )
    .unwrap();
    drop(conn);

    let start = std::time::Instant::now();
    let result = dc_data::from_sqlite(&db, "t");
    let elapsed = start.elapsed();
    assert!(result.is_err(), "the wide computed row must not import");
    assert!(
        elapsed < std::time::Duration::from_secs(30),
        "refused fast, not ground through: {elapsed:?}"
    );
}

/// The read transaction spans the object-kind lookup, the compile,
/// and the scan — one snapshot in either journal mode. The WAL case
/// keeps the writer's connection open so the import reads through a
/// live -wal file; the rollback-journal case runs the default mode.
#[test]
fn sqlite_reads_one_snapshot_in_both_journal_modes() {
    for mode in ["WAL", "delete"] {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join(format!("{mode}.db"));
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(&format!(
            "PRAGMA journal_mode={mode};
             CREATE TABLE t (a);
             INSERT INTO t VALUES ('w');",
        ))
        .unwrap();
        let rs = dc_data::from_sqlite(&db, "t").unwrap();
        assert_eq!(
            rs.rows[0][0],
            Value::String("w".into()),
            "{mode}: read inside the transaction"
        );
        drop(conn);
    }
}

// --- Excel (#605 W3.1) ----------------------------------------------------

/// A multi-sheet workbook fixture: the named sheets carry distinct
/// data so a wrong pick cannot pass as a right one.
fn workbook(name: &str) -> (tempfile::TempDir, PathBuf) {
    use rust_xlsxwriter::Workbook;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("{name}.xlsx"));
    let mut book = Workbook::new();
    let data = book.add_worksheet();
    data.set_name("Data").unwrap();
    data.write(0, 0, "id").unwrap();
    data.write(0, 1, "name").unwrap();
    data.write(1, 0, 1).unwrap();
    data.write(1, 1, "alpha").unwrap();
    let notes = book.add_worksheet();
    notes.set_name("Notes").unwrap();
    notes.write(0, 0, "note").unwrap();
    notes.write(1, 0, "scratch").unwrap();
    book.save(&path).unwrap();
    (dir, path)
}

/// A multi-sheet workbook is never silently picked: the nameless read
/// refuses naming the visible worksheets, a named pick reads that
/// sheet, and an unknown name refuses naming what is available.
#[test]
fn xlsx_multi_sheet_workbooks_name_their_worksheet() {
    let (dir, path) = workbook("multi");

    let err = dc_data::from_xlsx(&path, None).unwrap_err();
    assert!(
        matches!(&err, DataError::PickWorksheet { sheets } if sheets == &["Data".to_string(), "Notes".to_string()]),
        "{err}"
    );

    let rs = dc_data::from_xlsx(&path, Some("Notes")).unwrap();
    drop(dir);
    let names: Vec<&str> = rs.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["note"]);
    assert_eq!(rs.rows[0][0], Value::String("scratch".into()));
    // The recordset is named after the file stem, not the sheet.
    assert_eq!(rs.name, "multi");

    let (dir, path) = workbook("named");
    let err = dc_data::from_xlsx(&path, Some("nope")).unwrap_err();
    drop(dir);
    assert!(
        matches!(&err, DataError::SheetNotFound { name, sheets } if name == "nope"
            && sheets == &["Data".to_string(), "Notes".to_string()]),
        "{err}"
    );
}

/// A hidden worksheet is not a silent pick either — but the author's
/// explicit name reads it: the one visible sheet is the nameless
/// read's answer, and naming the hidden sheet imports its data.
#[test]
fn xlsx_hidden_worksheets_are_named_picks() {
    use rust_xlsxwriter::Workbook;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hidden.xlsx");
    let mut book = Workbook::new();
    let data = book.add_worksheet();
    data.set_name("Data").unwrap();
    data.write(0, 0, "id").unwrap();
    data.write(1, 0, 1).unwrap();
    let secret = book.add_worksheet();
    secret.set_name("Secret").unwrap();
    secret.set_hidden(true);
    secret.write(0, 0, "key").unwrap();
    secret.write(1, 0, "x").unwrap();
    book.save(&path).unwrap();

    // The nameless read takes the ONLY VISIBLE worksheet.
    let rs = dc_data::from_xlsx(&path, None).unwrap();
    assert_eq!(rs.columns[0].name, "id");

    // The explicit pick may name the hidden one.
    let rs = dc_data::from_xlsx(&path, Some("Secret")).unwrap();
    drop(dir);
    assert_eq!(rs.columns[0].name, "key");
    assert_eq!(rs.rows[0][0], Value::String("x".into()));
}

/// The typing the workbook itself carries: a number cell is a number,
/// and a text cell STAYS text however numeric it looks — the one
/// deliberate divergence from the text readers' shared classifier.
/// A date-formatted number imports as its serial; a boolean as its
/// display text.
#[test]
fn xlsx_cell_types_follow_the_workbook() {
    use rust_xlsxwriter::{Format, Workbook};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kinds.xlsx");
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    ws.write(0, 0, "num").unwrap();
    ws.write(0, 1, "textnum").unwrap();
    ws.write(0, 2, "date").unwrap();
    ws.write(0, 3, "flag").unwrap();
    ws.write(1, 0, 100).unwrap();
    ws.write_string(1, 1, "00123").unwrap();
    ws.write_number_with_format(1, 2, 45291.0, &Format::new().set_num_format("yyyy-mm-dd"))
        .unwrap();
    ws.write_boolean(1, 3, true).unwrap();
    book.save(&path).unwrap();

    let rs = dc_data::from_xlsx(&path, None).unwrap();
    drop(dir);
    let row = &rs.rows[0];
    assert_eq!(row[0], Value::Number(100.0));
    // Typed text is text: no re-classification, and the column stays
    // String against the numeric-looking values.
    assert_eq!(row[1], Value::String("00123".into()));
    assert_eq!(rs.columns[1].ty, ColumnType::String);
    // A date cell is its serial number — the value the file stores
    // (typed date text is #605 W3.4b's coercion boundary).
    assert_eq!(row[2], Value::Number(45291.0));
    assert_eq!(row[3], Value::String("TRUE".into()));
}

/// Trailing styled-blank rows are the sheet's padding, not data — but
/// an interior all-empty row IS a row of empty cells; and a value
/// sitting under no header cell is a refusal, never a dropped column.
#[test]
fn xlsx_padding_rows_and_values_beyond_the_header() {
    use rust_xlsxwriter::{Format, Workbook};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("padding.xlsx");
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    ws.write(0, 0, "a").unwrap();
    ws.write(0, 1, "b").unwrap();
    ws.write(1, 0, 1).unwrap();
    // An interior gap: a row of styled-but-empty cells.
    ws.write_string_with_format(2, 0, "", &Format::new().set_bold())
        .unwrap();
    ws.write(3, 1, "tail").unwrap();
    // Trailing padding: two more styled-blank rows below the data.
    ws.write_string_with_format(4, 0, "", &Format::new().set_italic())
        .unwrap();
    ws.write_string_with_format(5, 0, "", &Format::new().set_italic())
        .unwrap();
    book.save(&path).unwrap();

    let rs = dc_data::from_xlsx(&path, None).unwrap();
    assert_eq!(rs.rows.len(), 3, "the two trailing pad rows are not data");
    assert!(rs.rows[1][0].is_empty(), "the interior gap is empty cells");
    assert_eq!(rs.rows[2][1], Value::String("tail".into()));

    // A value in a column the header never named.
    let path = dir.path().join("beyond.xlsx");
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    ws.write(0, 0, "a").unwrap();
    // B1 left empty: the header names one column.
    ws.write(1, 1, "under no header").unwrap();
    book.save(&path).unwrap();
    assert!(matches!(
        dc_data::from_xlsx(&path, None),
        Err(DataError::RowWidth {
            row: 1,
            got: 2,
            want: 1
        })
    ));
}

/// The sparse-extent bomb (CodeRabbit round 1 on W3.1): two cells at
/// A1 and CV1000000 would ask a dense range for a ~100-million-cell
/// rectangle — GiBs before any cap could speak. The STREAMING read
/// refuses it (the far cell sits under no header) at bounded cost:
/// the gap rows the stream steps over materialize under the caps,
/// never as one dense allocation.
#[test]
fn xlsx_sparse_extent_bomb_is_refused_not_allocated() {
    use rust_xlsxwriter::Workbook;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sparse-bomb.xlsx");
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    ws.write(0, 0, "a").unwrap();
    // Row 1,000,000, column CV (100) — a ~250 KB file whose dense
    // rectangle is 100M cells.
    ws.write(999_999, 99, "far").unwrap();
    book.save(&path).unwrap();

    let start = std::time::Instant::now();
    let result = dc_data::from_xlsx(&path, None);
    let elapsed = start.elapsed();
    assert!(result.is_err(), "the sparse bomb must not import");
    assert!(
        elapsed < std::time::Duration::from_secs(30),
        "refused at bounded cost, not ground through: {elapsed:?}"
    );
}

/// The zip-bomb door (CodeRabbit round 1 on W3.1): a few hundred KiB
/// of compressed XML expanding past the byte cap must be refused
/// BEFORE `Xlsx::new` eagerly materializes the shared strings — the
/// pre-pass streams every entry's decompressed bytes past a counting
/// sink, so the refusal is a budget trip, not an OOM.
#[test]
fn xlsx_expanding_container_is_refused_before_the_workbook_loads() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("zip-bomb.xlsx");
    let file = std::fs::File::create(&path).unwrap();
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let options: zip::write::SimpleFileOptions = Default::default();
    zip.start_file("xl/sharedStrings.xml", options).unwrap();
    // 256 MiB + 1 of perfectly compressible XML: a ~quarter-MiB file
    // whose expansion is over the cap.
    let zero_kb = [b'x'; 1024];
    for _ in 0..(dc_data::MAX_SOURCE_BYTES / 1024 + 1) {
        zip.write_all(&zero_kb).unwrap();
    }
    zip.finish().unwrap();

    let start = std::time::Instant::now();
    let err = dc_data::from_xlsx(&path, None).unwrap_err();
    let elapsed = start.elapsed();
    assert!(
        matches!(err, DataError::WorkbookExpandsTooLarge { limit, .. } if limit == dc_data::MAX_SOURCE_BYTES),
        "{err}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(30),
        "refused at bounded cost: {elapsed:?}"
    );
}

/// The used range's own top-left is the table's corner (CodeRabbit
/// round 2): a table at B5 is a two-column recordset — no phantom
/// nameless column A — and a value LEFT of the header's start is
/// under no header, refused like one past its end.
#[test]
fn xlsx_the_used_ranges_left_boundary_is_the_tables_corner() {
    use rust_xlsxwriter::Workbook;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b5.xlsx");
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    ws.write(4, 1, "x").unwrap();
    ws.write(4, 2, "y").unwrap();
    ws.write(5, 1, 1).unwrap();
    ws.write(5, 2, "beta").unwrap();
    ws.write(6, 1, 2).unwrap();
    // C7 left EMPTY on purpose: trailing empties are not columns.
    book.save(&path).unwrap();

    let rs = dc_data::from_xlsx(&path, None).unwrap();
    let names: Vec<&str> = rs.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["x", "y"], "the table starts where its header does");
    assert_eq!(rs.rows.len(), 2);
    assert_eq!(rs.rows[0][0], Value::Number(1.0));
    assert_eq!(rs.rows[0][1], Value::String("beta".into()));
    assert!(rs.rows[1][1].is_empty(), "C7 was never written");

    // A value left of the header's start.
    let path = dir.path().join("left.xlsx");
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    ws.write(4, 1, "x").unwrap();
    ws.write(5, 0, "left of the table").unwrap();
    book.save(&path).unwrap();
    assert!(matches!(
        dc_data::from_xlsx(&path, None),
        Err(DataError::RowWidth {
            row: 5,
            want: 1,
            ..
        })
    ));
}

/// A header-only worksheet keeps its declared columns (CodeRabbit
/// round 2): no data row ever arrives to finalize the header, so the
/// EOF path must — zero rows, both columns.
#[test]
fn xlsx_a_header_only_sheet_keeps_its_columns() {
    use rust_xlsxwriter::Workbook;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("header-only.xlsx");
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    ws.write(0, 0, "id").unwrap();
    ws.write(0, 1, "name").unwrap();
    book.save(&path).unwrap();

    let rs = dc_data::from_xlsx(&path, None).unwrap();
    drop(dir);
    let names: Vec<&str> = rs.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["id", "name"]);
    assert!(rs.rows.is_empty());
}

/// The shared-string multiplier (CodeRabbit round 2): the workbook's
/// XML stores one string, the cells REFERENCE it, and the snapshot
/// copies per cell — a file under every byte cap can still materialize
/// many times its size. The materialized-byte budget counts each copy
/// as it is made and refuses. (Excel caps a cell's own text at 32,767
/// characters, so the multiplier rides REFERENCES, not one giant
/// cell: one 32 KB shared string × 8,400 cells.)
#[test]
fn xlsx_shared_string_references_cannot_multiply_past_the_budget() {
    use rust_xlsxwriter::Workbook;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("multiplied.xlsx");
    let big = "x".repeat(32_000);
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    ws.write(0, 0, "a").unwrap();
    for r in 1..=8_400 {
        ws.write_string(r, 0, &big).unwrap();
    }
    book.save(&path).unwrap();
    drop(book);
    let file_bytes = std::fs::metadata(&path).unwrap().len();
    assert!(
        file_bytes < 8 * 1024 * 1024,
        "the fixture stays small: {file_bytes}"
    );

    let start = std::time::Instant::now();
    let err = dc_data::from_xlsx(&path, None).unwrap_err();
    let elapsed = start.elapsed();
    assert!(matches!(err, DataError::ValuesTooLarge { .. }), "{err}");
    assert!(
        elapsed < std::time::Duration::from_secs(30),
        "refused at bounded cost: {elapsed:?}"
    );
}

/// The styles part's font MULTIPLICATION is refused before the
/// workbook loads (PR #620 review): `Xlsx::new` keeps one owned font
/// clone per `cellXfs` `<xf>`, so one font with a huge name
/// referenced by many cell formats retains far past what the
/// decoded-parts budget ever sees — the audit charges each xf its
/// referenced font's name bytes and refuses past the same cap.
#[test]
fn xlsx_styles_font_multiplication_is_refused_before_the_workbook_loads() {
    use std::io::Write as _;
    let (dir, path) = workbook("styled");
    // Surgery: replace xl/styles.xml with one huge-named font under
    // three hundred cell formats — a part that DECODES to about a
    // megabyte and a half but asks the parse to RETAIN ~300 MiB of
    // font-name copies.
    let bomb = dir.path().join("font-bomb.xlsx");
    let mut src = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let mut out = zip::ZipWriter::new(std::io::BufWriter::new(
        std::fs::File::create(&bomb).unwrap(),
    ));
    let big_name = "x".repeat(1024 * 1024);
    let mut styles = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
         <fonts count=\"2\">\
         <font><sz val=\"11\"/><name val=\"",
    );
    styles.push_str(&big_name);
    styles.push_str(
        "\"/></font>\
         <font><sz val=\"11\"/><name val=\"Calibri\"/></font>\
         </fonts>\
         <fills count=\"1\"><fill><patternFill patternType=\"none\"/></fill></fills>\
         <borders count=\"1\"><border/></borders>\
         <cellStyleXfs count=\"1\">\
         <xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\"/>\
         </cellStyleXfs>",
    );
    // cellStyleXfs names the SMALL font on purpose: the audit leaves
    // that section alone, exactly as calamine's own parse does — only
    // the cellXfs copies are charged.
    styles.push_str("<cellXfs count=\"300\">");
    for _ in 0..300 {
        styles.push_str("<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>");
    }
    styles.push_str("</cellXfs></styleSheet>");

    for i in 0..src.len() {
        let mut entry = src.by_index(i).unwrap();
        let name = entry.name().map(|n| n.into_owned()).unwrap();
        let options: zip::write::SimpleFileOptions = Default::default();
        if name == "xl/styles.xml" {
            out.start_file(name, options).unwrap();
            out.write_all(styles.as_bytes()).unwrap();
        } else {
            out.start_file(name, options).unwrap();
            std::io::copy(&mut entry, &mut out).unwrap();
        }
    }
    out.finish().unwrap();

    let start = std::time::Instant::now();
    let err = dc_data::from_xlsx(&bomb, Some("Data")).unwrap_err();
    let elapsed = start.elapsed();
    assert!(
        matches!(err, DataError::StylesAmplifyTooLarge { bytes, limit }
            if bytes == 300 * 1024 * 1024 && limit == dc_data::MAX_SOURCE_BYTES),
        "{err}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(30),
        "refused at bounded cost: {elapsed:?}"
    );
    // The untouched original still reads — the audit charges nothing
    // a normal workbook writes.
    let rs = dc_data::from_xlsx(&path, Some("Data")).unwrap();
    drop(dir);
    assert_eq!(rs.rows.len(), 1);
}

/// The stream is XML DOCUMENT order, not sorted (calamine says so in
/// so many words), and a crafted sheet can walk coordinates backwards
/// — every offset in the reader assumes the walk only moves forward.
/// The order guard refuses the step back (CodeRabbit round 3): the
/// underflow arithmetic is never reached, duplicates included.
#[test]
fn xlsx_cells_that_step_backwards_are_refused() {
    use rust_xlsxwriter::Workbook;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ordered.xlsx");
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    ws.write(0, 0, "a").unwrap();
    ws.write(1, 0, "second").unwrap();
    ws.write(2, 0, "third").unwrap();
    book.save(&path).unwrap();

    // The surgery: swap the two data ROW BLOCKS in the sheet XML, so
    // the stream reads row 3's cell before row 2's. Same entries,
    // same names — only the order walks backwards.
    let patched = dir.path().join("backwards.xlsx");
    let mut src = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let mut out = zip::ZipWriter::new(std::io::BufWriter::new(
        std::fs::File::create(&patched).unwrap(),
    ));
    for i in 0..src.len() {
        let mut entry = src.by_index(i).unwrap();
        let name = entry.name().map(|n| n.into_owned()).unwrap();
        let options: zip::write::SimpleFileOptions = Default::default();
        if name == "xl/worksheets/sheet1.xml" {
            let mut xml = String::new();
            std::io::Read::read_to_string(&mut entry, &mut xml).unwrap();
            // One full row BLOCK: its opening tag through the next
            // `</row>` after it.
            let block = |tag: &str| -> String {
                let s = xml.find(tag).unwrap();
                let e = xml[s..].find("</row>").unwrap() + s + "</row>".len();
                xml[s..e].to_string()
            };
            let second = block("<row r=\"2\"");
            let third = block("<row r=\"3\"");
            let swapped = xml
                .replacen(&second, "\u{0}", 1)
                .replacen(&third, &second, 1)
                .replacen("\u{0}", &third, 1);
            assert_ne!(swapped, xml, "the surgery must swap something");
            out.start_file(name, options).unwrap();
            std::io::Write::write_all(&mut out, swapped.as_bytes()).unwrap();
        } else {
            out.start_file(name, options).unwrap();
            std::io::copy(&mut entry, &mut out).unwrap();
        }
    }
    out.finish().unwrap();

    let err = dc_data::from_xlsx(&patched, None).unwrap_err();
    assert!(
        matches!(err, DataError::CellsOutOfOrder { row: 1, col: 0 }),
        "{err}"
    );
    // The untouched original still reads.
    let rs = dc_data::from_xlsx(&path, None).unwrap();
    drop(dir);
    assert_eq!(rs.rows.len(), 2);
    assert_eq!(rs.rows[1][0], Value::String("third".into()));
}

/// The header's own copies pay the caps as they are made (CodeRabbit
/// round 3): a header row of shared-string names multiplies like the
/// data cells do, and without a per-copy budget it would run to the
/// column cap — 8,400 names × 32 KB — before any count fired.
#[test]
fn xlsx_header_names_cannot_multiply_past_the_budget() {
    use rust_xlsxwriter::Workbook;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fat-header.xlsx");
    let big = "h".repeat(32_000);
    let mut book = Workbook::new();
    let ws = book.add_worksheet();
    for c in 0..8_400 {
        ws.write_string(0, c, &big).unwrap();
    }
    book.save(&path).unwrap();
    drop(book);
    let file_bytes = std::fs::metadata(&path).unwrap().len();
    assert!(
        file_bytes < 8 * 1024 * 1024,
        "the fixture stays small: {file_bytes}"
    );

    let start = std::time::Instant::now();
    let err = dc_data::from_xlsx(&path, None).unwrap_err();
    let elapsed = start.elapsed();
    assert!(matches!(err, DataError::ValuesTooLarge { .. }), "{err}");
    assert!(
        elapsed < std::time::Duration::from_secs(30),
        "refused at bounded cost: {elapsed:?}"
    );
}
