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
/// field, the ADO null's own text, and CRLF record terminators the
/// RFC itself specifies (PR #620 review). Quoting is the `csv`
/// crate's, the same dialect [`crate::from_csv`] reads — it takes
/// either line ending back — so an export re-imports as the
/// recordset it came from (the wave's acceptance gate).
///
/// A row not aligned with the columns is a refusal, never a
/// truncated or padded line — the same stance the readers take on
/// ragged rows.
pub fn to_csv(
    columns: &[String],
    rows: &[Vec<Option<String>>],
    out: impl Write,
) -> Result<(), DataError> {
    let mut writer = csv::WriterBuilder::new()
        .flexible(false)
        .terminator(csv::Terminator::CRLF)
        .from_writer(out);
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
/// number — or parses to a value the f64 cannot stand back up as
/// (`9007199254740993` rounds, `1e-400` underflows to `0`) — is a
/// REFUSAL, never a silent re-type: writing it changed would degrade
/// the column on re-import, and the coercion boundary is W3.4b's
/// question, not the writer's guess.
///
/// A row that is entirely the null is invisible in a worksheet
/// unless a stored cell anchors it, so an interior one carries a
/// blank anchor cell (which the reader materializes as its row of
/// empty cells). A TRAILING one cannot survive — the reader trims
/// trailing empty rows as the sheet's own padding — and refuses
/// rather than silently drop the record.
pub fn to_xlsx(
    sheet: &str,
    columns: &[(String, bool)],
    rows: &[Vec<Option<String>>],
    mut out: impl Write,
) -> Result<(), DataError> {
    // The last row carrying anything: everything after it would be a
    // trailing empty row the reader trims away.
    let last_content = rows.iter().rposition(|row| {
        row.iter()
            .any(|cell| !cell.as_deref().unwrap_or("").is_empty())
    });
    if last_content.map_or(0, |at| at + 1) < rows.len() {
        return Err(DataError::TrailingEmptyRow {
            row: last_content.map_or(0, |at| at + 1),
        });
    }
    let mut book = rust_xlsxwriter::Workbook::new();
    let ws = book.add_worksheet();
    ws.set_name(sanitize_sheet_name(sheet))?;
    // The anchor an interior all-null row carries so the worksheet
    // keeps a stored cell for it: a blank cell in General format —
    // inert to look at, but rust_xlsxwriter only serializes a blank
    // cell that has a format.
    let anchor = rust_xlsxwriter::Format::new().set_num_format("General");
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
        if row
            .iter()
            .all(|cell| cell.as_deref().unwrap_or("").is_empty())
        {
            ws.write_blank(r as u32 + 1, 0, &anchor)?;
            continue;
        }
        for (c, (cell, (_, numeric))) in row.iter().zip(columns).enumerate() {
            let text = cell.as_deref().unwrap_or("");
            if text.is_empty() {
                continue; // the empty cell is the null
            }
            let at = (r as u32 + 1, c as u16);
            if *numeric {
                // `parse` takes "NaN"/"inf"/"1e999" as non-finite f64s,
                // which rust_xlsxwriter stores as the TEXT "NAN"/"INF",
                // and takes decimals the f64 cannot stand back up as
                // (`9007199254740993` rounds to `…992`, `1e-400`
                // underflows to `0`) — every one the silent re-type
                // this refusal exists to prevent.
                let n: f64 = text
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && decimal_key(text) == decimal_key(&n.to_string()))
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

/// The canonical decimal form both sides of a numeric write must
/// agree on: the sign, the digits with no leading or trailing zeros
/// (the single digit `0` for zero, sign collapsed), and the decimal
/// exponent they carry — so `100`, `+1e2` and `100.0` are one
/// number, while `9007199254740993` and its rounded f64's `…992`
/// never are. Comparing the cached text's form with the f64's own
/// shortest display is how the writer knows the number would come
/// back changed. `None` for anything `f64::from_str` itself refuses.
fn decimal_key(text: &str) -> Option<(bool, Vec<u8>, i32)> {
    // from_str takes surrounding whitespace; the key does too.
    let text = text.trim();
    let (negative, rest) = match text.as_bytes().first() {
        Some(b'+') => (false, &text[1..]),
        Some(b'-') => (true, &text[1..]),
        _ => (false, text),
    };
    let (mantissa, exponent) = match rest.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e)),
        None => (rest, None),
    };
    let (int_part, frac_part) = match mantissa.split_once('.') {
        Some((i, f)) => (i, f),
        None => (mantissa, ""),
    };
    if !int_part.bytes().all(|b| b.is_ascii_digit())
        || !frac_part.bytes().all(|b| b.is_ascii_digit())
        || int_part.is_empty() && frac_part.is_empty()
    {
        return None; // ".", "1.2.3", "1e" — from_str refuses them all
    }
    let mut digits: Vec<u8> = int_part.bytes().chain(frac_part.bytes()).collect();
    // Zero collapses to one key whatever its spelling or sign —
    // before the exponent parses, so "0e99999999999" (which parses
    // to `0`) is the zero it denotes, not a refusal.
    if digits.iter().all(|d| *d == b'0') {
        return Some((false, vec![b'0'], 0));
    }
    let exponent = match exponent {
        Some(e) => e.parse::<i32>().ok()?,
        None => 0,
    };
    let mut exponent = exponent.saturating_sub(frac_part.len().min(i32::MAX as usize) as i32);
    let leading = digits.iter().take_while(|d| **d == b'0').count();
    digits.drain(..leading);
    while digits.last() == Some(&b'0') {
        digits.pop();
        exponent = exponent.saturating_add(1);
    }
    Some((negative, digits, exponent))
}

/// A recordset name as a worksheet name: at most 31 UTF-16 code
/// units (Excel's own count — sixteen emoji are thirty-two units and
/// over) and none of Excel's forbidden `: \ / ? * [ ]` — the
/// offending characters become `_`, an over-long name truncates, a
/// leading or trailing apostrophe becomes `_` (interior ones stay —
/// `O'Brien` is legal; the edges are what `set_name` refuses), and a
/// name that sanitizes to nothing (or was empty), or is `History`
/// in any case — which Excel reserves — becomes `Data`. The reader
/// takes any single visible worksheet, so the sanitized name never
/// gates the re-import.
fn sanitize_sheet_name(name: &str) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for c in name.chars() {
        let c = match c {
            ':' | '\\' | '/' | '?' | '*' | '[' | ']' => '_',
            c => c,
        };
        let len = c.len_utf16();
        if units + len > 31 {
            break; // Excel's 31 is UTF-16 code units, not chars
        }
        units += len;
        out.push(c);
    }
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
    /// it, null cells as empty fields, CRLF record terminators the
    /// reader takes back — and a ragged row is refused, not padded.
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
        // RFC 4180's own dialect: CRLF record terminators, quoting
        // only where a field needs it, and an embedded newline stays
        // the LF it was — the reader takes either line ending back.
        assert_eq!(
            text,
            "Name,Note\r\n\"Comma, in name\",\"line one\nline two\"\r\nplain,\r\n"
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

        // A numeric-LOOKING identifier ("00123", a text cell the
        // workbook reader keeps as text) rides the CSV as the text
        // it is — and the CSV READER's shared inference types it on
        // re-import, the same thing importing a CSV carrying
        // "00123" directly does (`Value::from_raw_field`): the
        // writer wrote the cached text verbatim; the typing is the
        // reader's, pinned here as the answered review question.
        let ids = vec![vec![Some("00123".to_string()), None]];
        let mut buf: Vec<u8> = Vec::new();
        to_csv(&columns, &ids, &mut buf).unwrap();
        assert!(std::str::from_utf8(&buf).unwrap().contains("00123"));
        let (dir, path) = {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("ids.csv");
            std::fs::write(&path, &buf).unwrap();
            (dir, path)
        };
        let rs = crate::from_csv(&path).unwrap();
        drop(dir);
        assert_eq!(rs.rows[0][0].render(), "123");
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
    /// texts that PARSE but to a value the f64 cannot stand back up
    /// as refuse the same way: "NaN"/"inf"/"1e999" are non-finite
    /// (rust_xlsxwriter stores them as the TEXT "NAN"/"INF"),
    /// "9007199254740993" rounds to `…992` past binary64's 53-bit
    /// mantissa, and "1e-400" underflows to `0` — every one would
    /// come back a changed number. The spellings of a representable
    /// value ("1e2" is 100) still export.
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
        for text in [
            "NaN",
            "inf",
            "-infinity",
            "1e999",
            "9007199254740993",
            "1e-400",
        ] {
            let mut buf: Vec<u8> = Vec::new();
            let err =
                to_xlsx("t", &columns, &[vec![Some(text.to_string())]], &mut buf).unwrap_err();
            assert!(
                matches!(err, DataError::NumericColumnText { ref value, .. } if value == text),
                "{text} should refuse, got {err}"
            );
        }
        // A representable value under any of its spellings exports.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("spellings.xlsx");
        let rows: Vec<Vec<Option<String>>> = ["1e2", "2.50", "+0", "-0", "0.1", "9007199254740994"]
            .iter()
            .map(|t| vec![Some(t.to_string())])
            .collect();
        let file = std::fs::File::create(&path).unwrap();
        to_xlsx("t", &columns, &rows, file).unwrap();
        let rs = crate::from_xlsx(&path, None).unwrap();
        drop(dir);
        let texts: Vec<String> = rs.rows.iter().map(|r| r[0].render().to_string()).collect();
        assert_eq!(
            texts,
            ["100", "2.5", "0", "-0", "0.1", "9007199254740994"]
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
    }

    /// The null-only record's fidelity (#605 W4.5a): an INTERIOR
    /// all-null row carries a blank anchor cell so the worksheet
    /// keeps a stored cell for it — the reader materializes that as
    /// the row of empty cells it was — while a TRAILING all-null row
    /// refuses outright: the reader trims trailing empty rows as the
    /// sheet's own padding, so no representation could bring it back.
    #[test]
    fn xlsx_null_rows_anchor_or_refuse() {
        let columns = vec![("a".to_string(), false), ("b".to_string(), false)];
        let rows = vec![
            vec![Some("x".to_string()), None],
            vec![None, None],
            vec![None, Some("y".to_string())],
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("anchored.xlsx");
        let file = std::fs::File::create(&path).unwrap();
        to_xlsx("t", &columns, &rows, file).unwrap();
        let rs = crate::from_xlsx(&path, None).unwrap();
        drop(dir);
        assert_eq!(rs.rows.len(), 3);
        assert_eq!(rs.rows[0][0].render(), "x");
        assert!(rs.rows[1][0].is_empty() && rs.rows[1][1].is_empty());
        assert_eq!(rs.rows[2][1].render(), "y");

        let trailing = vec![vec![Some("A".to_string()), None], vec![None, None]];
        let mut buf: Vec<u8> = Vec::new();
        let err = to_xlsx("t", &columns, &trailing, &mut buf).unwrap_err();
        assert!(
            matches!(err, DataError::TrailingEmptyRow { row: 1 }),
            "{err}"
        );
        // All-null everything refuses at the first row; an empty row
        // list under a header is not a trailing record and exports.
        let all_null = vec![vec![None, None]];
        let mut buf: Vec<u8> = Vec::new();
        assert!(matches!(
            to_xlsx("t", &columns, &all_null, &mut buf),
            Err(DataError::TrailingEmptyRow { row: 0 })
        ));
        let mut buf: Vec<u8> = Vec::new();
        assert!(to_xlsx("t", &columns, &[], &mut buf).is_ok());
    }

    /// The decimal key behind the lossy-parse refusal: spellings of
    /// one number collapse to one key, changed numbers never do.
    #[test]
    fn decimal_keys_collapse_spellings_not_values() {
        let hundred = Some((false, vec![b'1'], 2));
        assert_eq!(decimal_key("100"), hundred);
        assert_eq!(decimal_key("+1e2"), hundred);
        assert_eq!(decimal_key("100.0"), hundred);
        assert_eq!(decimal_key(" 0100.000 "), hundred);
        assert_eq!(decimal_key(".5"), Some((false, vec![b'5'], -1)));
        assert_eq!(decimal_key("0.500"), Some((false, vec![b'5'], -1)));
        assert_eq!(decimal_key("2.50"), decimal_key("2.5"));
        assert_eq!(decimal_key("-0.0"), decimal_key("0"));
        assert_eq!(decimal_key("0e99999999999"), decimal_key("0"));
        assert_ne!(
            decimal_key("9007199254740993"),
            decimal_key("9007199254740992")
        );
        assert_ne!(decimal_key("1e-400"), decimal_key("0"));
        assert_eq!(decimal_key("junk"), None);
        assert_eq!(decimal_key("1.2.3"), None);
        assert_eq!(decimal_key(""), None);
    }

    /// The sheet-name sanitizer: Excel's forbidden characters become
    /// `_`, 31 UTF-16 code units is the ceiling (sixteen emoji are
    /// thirty-two units and over; an ASCII name is its own length),
    /// edge apostrophes become `_` (after truncation, so the 31st
    /// unit counts; interior ones stay), `History` in any case and a
    /// name that sanitizes to nothing become `Data` (all-underscore
    /// is a legal sheet name and stays) — the names a recordset can
    /// carry are the file stems and table names of the world, and any
    /// of them must export.
    #[test]
    fn sheet_names_sanitize_to_what_excel_allows() {
        assert_eq!(sanitize_sheet_name("Q1/Data"), "Q1_Data");
        assert_eq!(sanitize_sheet_name("a:b\\c?d*e[f]g"), "a_b_c_d_e_f_g");
        assert_eq!(sanitize_sheet_name("x").len(), 1);
        assert_eq!(
            sanitize_sheet_name("0123456789012345678901234567890123456").len(),
            31
        );
        // Excel's 31 counts UTF-16 code units, not chars: a name of
        // sixteen emoji is 32 units and truncates to fifteen, and an
        // astral character sitting exactly at the unit boundary keeps
        // the ASCII character after it.
        let emoji_16: String = "😀".repeat(16);
        let emoji_15: String = "😀".repeat(15);
        assert_eq!(sanitize_sheet_name(&emoji_16), emoji_15);
        assert_eq!(
            sanitize_sheet_name(&format!("{}X", "😀".repeat(15))),
            format!("{}X", "😀".repeat(15))
        );
        assert_eq!(
            sanitize_sheet_name(&"😀".repeat(16)).encode_utf16().count(),
            30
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
