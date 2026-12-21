//! The export writers (#605 W4.4/W4.5a) — a snapshot written back out
//! as the source shape it imported as: CSV here, the Excel workbook
//! at W4.5a. The input is columns and pre-rendered cells (the
//! package's cached snapshot, read through dc-core's
//! [`crate::export`]-shaped seam — names and `Option<String>` cells,
//! `None` the ADO null), so the writers stay dc-core-free like the
//! readers do (the wasm-graph rule: dc-data's dependency weight never
//! reaches the browser build).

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
}
