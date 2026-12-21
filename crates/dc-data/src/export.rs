//! The export writers (#605 W4.4/W4.5a) — a snapshot written back out
//! as the source shape it imported as: CSV and the Excel workbook.
//! The input is columns and pre-rendered cells (the package's cached
//! snapshot, read through dc-core's `snapshot` seam — names and
//! `Option<String>` cells, `None` the ADO null), so the writers stay
//! dc-core-free like the readers do (the wasm-graph rule: dc-data's
//! dependency weight never reaches the browser build).

use std::io::Write;

use crate::error::DataError;

/// Write one snapshot as RFC 4180 CSV (#605 W4.4): the header record
/// (the column names), then every row — a `None` cell as an empty
/// field, the ADO null's own text. Quoting is the `csv` crate's, the
/// same dialect [`crate::from_csv`] reads, so an export re-imports as
/// the recordset it came from (the wave's acceptance gate).
///
/// A row not aligned with the columns is a refusal, never a
/// truncated or padded line — the same stance the readers take on
/// ragged rows.
pub fn to_csv(
    columns: &[String],
    rows: &[Vec<Option<String>>],
    out: impl Write,
) -> Result<(), DataError> {
    let mut writer = csv::WriterBuilder::new().flexible(false).from_writer(out);
    writer.write_record(columns)?;
    for (r, row) in rows.iter().enumerate() {
        if row.len() != columns.len() {
            return Err(DataError::RowWidth {
                row: r,
                got: row.len(),
                want: columns.len(),
            });
        }
        writer.write_record(row.iter().map(|cell| cell.as_deref().unwrap_or("")))?;
    }
    writer.flush()?;
    Ok(())
}

/// Write one snapshot as an `.xlsx` workbook (#605 W4.5a): one
/// worksheet — named for the recordset, sanitized to what a sheet
/// name may carry — carrying the header row and every row. The
/// workbook's own typing is the point: a NUMERIC column's cells are
/// written as numbers (so the export re-imports through
/// [`crate::from_xlsx`] as the recordset it came from — the leaf's
/// acceptance gate), string columns as text, the ADO null (and an
/// empty cached text, the grid's own empty) as an empty cell.
///
/// A numeric column carrying a cached text that does not parse as a
/// number is a REFUSAL, never a silent re-type — writing it as text
/// would degrade the column on re-import, and the coercion boundary
/// is W3.4b's question, not the writer's guess.
pub fn to_xlsx(
    sheet: &str,
    columns: &[(String, bool)],
    rows: &[Vec<Option<String>>],
    mut out: impl Write,
) -> Result<(), DataError> {
    let mut book = rust_xlsxwriter::Workbook::new();
    let ws = book.add_worksheet();
    ws.set_name(sanitize_sheet_name(sheet))?;
    for (c, (name, _)) in columns.iter().enumerate() {
        ws.write_string(0, c as u16, name)?;
    }
    for (r, row) in rows.iter().enumerate() {
        if row.len() != columns.len() {
            return Err(DataError::RowWidth {
                row: r,
                got: row.len(),
                want: columns.len(),
            });
        }
        for (c, (cell, (_, numeric))) in row.iter().zip(columns).enumerate() {
            let text = cell.as_deref().unwrap_or("");
            if text.is_empty() {
                continue; // the empty cell is the null
            }
            let at = (r as u32 + 1, c as u16);
            if *numeric {
                // `parse` takes "NaN"/"inf"/"1e999" as non-finite f64s,
                // which rust_xlsxwriter stores as the TEXT "NAN"/"INF" —
                // the silent re-type this refusal exists to prevent.
                let n: f64 = text
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| DataError::NumericColumnText {
                        column: columns[c].0.clone(),
                        value: text.to_string(),
                        row: r,
                    })?;
                ws.write_number(at.0, at.1, n)?;
            } else {
                ws.write_string(at.0, at.1, text)?;
            }
        }
    }
    let bytes = book.save_to_buffer()?;
    out.write_all(&bytes)?;
    Ok(())
}

/// A recordset name as a worksheet name: at most 31 characters and
/// none of Excel's forbidden `: \ / ? * [ ]` — the offending
/// characters become `_`, an over-long name truncates, a leading or
/// trailing apostrophe becomes `_` (interior ones stay — `O'Brien`
/// is legal; the edges are what `set_name` refuses), and a name that
/// sanitizes to nothing (or was empty), or is `History` in any
/// case — which Excel reserves — becomes `Data`. The reader takes
/// any single visible worksheet, so the sanitized name never gates
/// the re-import.
fn sanitize_sheet_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            ':' | '\\' | '/' | '?' | '*' | '[' | ']' => '_',
            c => c,
        })
        .take(31)
        .collect();
    // After truncation, so a 31st-character apostrophe is caught too.
    if out.starts_with('\'') {
        out.replace_range(0..1, "_");
    }
    if out.ends_with('\'') {
        let last = out.len() - 1;
        out.replace_range(last.., "_");
    }
    if out.trim().is_empty() || out.eq_ignore_ascii_case("history") {
        out = "Data".to_string();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The export's own dialect: quoting only where RFC 4180 needs
    /// it, null cells as empty fields, CRLF-free lines the reader
    /// takes back — and a ragged row is refused, not padded.
    #[test]
    fn csv_export_quotes_minimally_and_reads_back() {
        let columns = vec!["Name".to_string(), "Note".to_string()];
        let rows = vec![
            vec![
                Some("Comma, in name".to_string()),
                Some("line one\nline two".to_string()),
            ],
            vec![Some("plain".to_string()), None],
        ];
        let mut buf: Vec<u8> = Vec::new();
        to_csv(&columns, &rows, &mut buf).unwrap();
        let text = String::from_utf8(buf).unwrap();
        // The csv crate's writer dialect: `\n` terminators, quoting
        // only where a field needs it — the reader takes both line
        // endings back.
        assert_eq!(
            text,
            "Name,Note\n\"Comma, in name\",\"line one\nline two\"\nplain,\n"
        );

        // And the round trip through the crate's own reader.
        let (dir, path) = {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("round.csv");
            std::fs::write(&path, &text).unwrap();
            (dir, path)
        };
        let rs = crate::from_csv(&path).unwrap();
        drop(dir);
        let names: Vec<&str> = rs.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Name", "Note"]);
        assert_eq!(rs.rows[0][0].render(), "Comma, in name");
        assert_eq!(rs.rows[0][1].render(), "line one\nline two");
        assert!(rs.rows[1][1].is_empty());

        // Ragged rows refuse.
        let ragged = vec![vec![Some("x".to_string())]];
        let mut buf: Vec<u8> = Vec::new();
        assert!(matches!(
            to_csv(&columns, &ragged, &mut buf),
            Err(DataError::RowWidth {
                row: 0,
                got: 1,
                want: 2
            })
        ));
    }

    /// The workbook gate (#605 W4.5a's acceptance, writer half): an
    /// exported workbook re-imports through the W3.1 reader as the
    /// recordset it came from — numbers as numbers, text as text, the
    /// null as the empty cell, the numeric column's type intact.
    #[test]
    fn xlsx_export_re_imports_as_the_same_recordset() {
        let columns = vec![("Step_ID".to_string(), true), ("Name".to_string(), false)];
        let rows = vec![
            vec![Some("100".to_string()), Some("Draft".to_string())],
            vec![Some("2.5".to_string()), None],
            vec![None, Some("gap".to_string())],
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("exported.xlsx");
        let file = std::fs::File::create(&path).unwrap();
        to_xlsx("steps", &columns, &rows, file).unwrap();

        let rs = crate::from_xlsx(&path, None).unwrap();
        drop(dir);
        let names: Vec<&str> = rs.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Step_ID", "Name"]);
        assert_eq!(rs.columns[0].ty, crate::ColumnType::Number);
        assert_eq!(rs.columns[1].ty, crate::ColumnType::String);
        assert_eq!(rs.rows[0][0].render(), "100");
        assert_eq!(rs.rows[0][1].render(), "Draft");
        assert_eq!(rs.rows[1][0].render(), "2.5");
        assert!(rs.rows[1][1].is_empty());
        assert!(rs.rows[2][0].is_empty());
        assert_eq!(rs.rows[2][1].render(), "gap");
    }

    /// A numeric column's non-numeric text refuses the export — never
    /// a silent re-type that would degrade the column on re-import
    /// (the coercion boundary is W3.4b's, not the writer's). The
    /// texts that PARSE but to a non-finite f64 ("NaN", "inf", the
    /// overflowing "1e999") refuse the same way: rust_xlsxwriter
    /// stores those as the strings "NAN"/"INF", which would re-import
    /// as text in the numeric column.
    #[test]
    fn xlsx_numeric_column_text_refuses() {
        let columns = vec![("n".to_string(), true)];
        let mut buf: Vec<u8> = Vec::new();
        let err = to_xlsx(
            "t",
            &columns,
            &[vec![Some("not a number".to_string())]],
            &mut buf,
        )
        .unwrap_err();
        assert!(
            matches!(err, DataError::NumericColumnText { ref column, ref value, row: 0 }
                if column == "n" && value == "not a number"),
            "{err}"
        );
        for text in ["NaN", "inf", "-infinity", "1e999"] {
            let mut buf: Vec<u8> = Vec::new();
            let err =
                to_xlsx("t", &columns, &[vec![Some(text.to_string())]], &mut buf).unwrap_err();
            assert!(
                matches!(err, DataError::NumericColumnText { ref value, .. } if value == text),
                "{text} should refuse, got {err}"
            );
        }
    }

    /// The sheet-name sanitizer: Excel's forbidden characters become
    /// `_`, 31 characters is the ceiling, edge apostrophes become `_`
    /// (after truncation, so the 31st character counts; interior ones
    /// stay), `History` in any case and a name that sanitizes to
    /// nothing become `Data` (all-underscore is a legal sheet name
    /// and stays) — the names a recordset can carry are the file
    /// stems and table names of the world, and any of them must
    /// export.
    #[test]
    fn sheet_names_sanitize_to_what_excel_allows() {
        assert_eq!(sanitize_sheet_name("Q1/Data"), "Q1_Data");
        assert_eq!(sanitize_sheet_name("a:b\\c?d*e[f]g"), "a_b_c_d_e_f_g");
        assert_eq!(sanitize_sheet_name("x").len(), 1);
        assert_eq!(
            sanitize_sheet_name("0123456789012345678901234567890123456").len(),
            31
        );
        assert_eq!(sanitize_sheet_name(""), "Data");
        assert_eq!(sanitize_sheet_name("   "), "Data");
        assert_eq!(sanitize_sheet_name("///"), "___");
        assert_eq!(sanitize_sheet_name("'quoted'"), "_quoted_");
        assert_eq!(sanitize_sheet_name("'"), "_");
        assert_eq!(sanitize_sheet_name("O'Brien Sheet"), "O'Brien Sheet");
        let apostrophe_31st = format!("{}'", "a".repeat(30));
        assert_eq!(
            sanitize_sheet_name(&apostrophe_31st),
            format!("{}_", "a".repeat(30))
        );
        assert_eq!(sanitize_sheet_name("history"), "Data");
        assert_eq!(sanitize_sheet_name("History"), "Data");
        assert_eq!(sanitize_sheet_name("HISTORY"), "Data");
        assert_eq!(sanitize_sheet_name("History of X"), "History of X");
    }
}
