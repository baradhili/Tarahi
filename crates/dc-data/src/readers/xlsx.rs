//! Excel workbook source reader (#605 W3.1) — one worksheet as one
//! snapshot recordset through `calamine` (pure Rust; no system
//! library, the same CI-legs rule as rusqlite's `bundled`).
//!
//! A workbook is multi-recordset the way a SQLite database is: the
//! author names the worksheet, or a single-worksheet workbook is its
//! own answer. Unlike SQLite's always-required `--table`, the
//! one-visible-workbook-sheet case is common enough that the reader
//! takes it — Quick Import's page is a single question, and a
//! workbook carrying exactly one visible worksheet answers it.

use std::fs::File;
use std::io::{BufReader, Cursor, Read as _};
use std::path::Path;

use crate::error::DataError;
use crate::model::{self, Recordset, Row, Value};
use crate::readers::check_source_size;
use calamine::{DataRef, DataType as _, Reader, SheetType, SheetVisible, Xlsx};

/// Import one worksheet of an `.xlsx` workbook as one snapshot
/// recordset: the sheet's first row WITH CELLS is the header (column
/// names — a sheet may start anywhere; its used range's first row is
/// its header), every following row a row, the recordset's name the
/// FILE stem (the W0 witness: Visio names `DataRecordSet@Name` after
/// the workbook stem, not the sheet).
///
/// `sheet` names the worksheet to read; `None` takes the workbook's
/// only VISIBLE worksheet and refuses a multi-sheet workbook naming
/// its worksheets (an anti-silent-pick stance — the author chooses,
/// as Visio's Data Selector does). An explicitly named sheet may be
/// hidden (the author's choice outranks the tab bar); chartsheets and
/// VBA modules are never worksheets and never listed.
///
/// Cell typing follows what the workbook itself carries, not text
/// re-classification: a number cell is a number, and a TEXT cell
/// stays text even when it looks numeric — Excel keeps `"00123"` as
/// typed text and so does the snapshot (the one deliberate divergence
/// from [`Value::from_raw_field`], which the text-ish readers share).
/// A date-typed cell imports as its Excel serial number, the value
/// the file itself stores; rendering dates as text is the exchange
/// layer's coercion boundary (#605 W3.4b), not the reader's guess.
/// Booleans and formula errors import as their display text.
///
/// The import caps treat a crafted workbook as a refusal like every
/// other source, and the workbook's two COMPRESSION-adjacent doors
/// are bounded before either can allocate: the byte cap from metadata
/// before the file opens, then [`check_expanded_size`] streaming the
/// zip's entries past a counting sink so a few MiB of compressed XML
/// cannot expand to GiBs inside `Xlsx::new`'s eager shared-strings
/// load. The cells themselves stream
/// ([`Xlsx::worksheet_cells_reader`], never the dense
/// `worksheet_range`): a two-cell sheet at `A1` and `CV1000000`
/// would ask the dense range for a hundred-million-cell rectangle
/// before any row or cell cap could speak — the stream enforces the
/// column cap before the header is collected and the row and cell
/// caps during collection, so a sparse bomb is a refusal, not an
/// allocation. A row carrying a value under no header cell is an
/// error, not a silent column drop — the header names every column a
/// keyable recordset relies on.
pub fn from_xlsx(path: &Path, sheet: Option<&str>) -> Result<Recordset, DataError> {
    // One read, into bytes the checks and the parse SHARE: opening
    // the path twice would let a concurrent replacement slip an
    // unchecked workbook past the expansion budget between the
    // pre-pass and `Xlsx::new` (round 3 on W3.1). The buffer is
    // bounded by the byte cap the metadata check already enforced —
    // re-checked on the bytes actually read, so even a concurrent
    // append cannot grow it past the cap — and it is the same budget
    // the materialized-value cap already spends.
    let bytes = read_bounded(path)?;
    check_expanded_size(&bytes)?;
    let mut book: Xlsx<BufReader<Cursor<Vec<u8>>>> = Xlsx::new(BufReader::new(Cursor::new(bytes)))?;

    // The worksheets (never chartsheets or VBA modules), in workbook
    // order — both the named pick's lookup and the refusal's listing.
    let worksheets: Vec<String> = book
        .sheets_metadata()
        .iter()
        .filter(|s| s.typ == SheetType::WorkSheet)
        .map(|s| s.name.clone())
        .collect();
    let sheet = match sheet {
        Some(named) => worksheets
            .iter()
            .find(|s| s.as_str() == named)
            .cloned()
            .ok_or_else(|| DataError::SheetNotFound {
                name: named.to_string(),
                sheets: worksheets.clone(),
            })?,
        None => {
            let visible: Vec<String> = book
                .sheets_metadata()
                .iter()
                .filter(|s| s.typ == SheetType::WorkSheet && s.visible == SheetVisible::Visible)
                .map(|s| s.name.clone())
                .collect();
            match visible.as_slice() {
                [one] => one.clone(),
                [] => return Err(DataError::NoWorksheets),
                many => {
                    return Err(DataError::PickWorksheet {
                        sheets: many.to_vec(),
                    })
                }
            }
        }
    };
    let mut cells = book.worksheet_cells_reader(&sheet)?;

    // The first cell decides the header row AND the used range's left
    // boundary (a sheet whose table starts anywhere heads and lefts
    // there — B5:C6 is a two-column recordset, not one with a phantom
    // nameless A). The header is the header row's cells; the header
    // is FINISHED the moment a cell from a later row arrives — that
    // cell is data, processed in the same pass (the stream yields
    // each cell once, and its borrowed value cannot be held past the
    // read). A sheet that never leaves the header row finalizes at
    // EOF instead: its columns stand, with no rows under them.
    //
    // The stream is XML DOCUMENT order, not sorted — calamine spells
    // that out — and every offset below (`row - header_row`,
    // `col - header_col`) assumes the walk only moves forward. A
    // crafted sheet CAN step backwards, so the guard refuses the step
    // (Excel itself always writes cells in row order): the arithmetic
    // never sees an underflow, and a duplicate position is a step
    // back too.
    let first = cells.next_cell()?;
    let (header_row, header_col) = first.as_ref().map_or((0, 0), |c| c.get_position());
    let mut last = (header_row, header_col);
    // The header's own copies pay the caps as they are made: a header
    // row of many shared-string names can multiply past every byte
    // cap before the finalize ever counts columns (CodeRabbit
    // round 3), and a single far-out column index would expand a gap
    // to billions of empty names.
    let mut header: Vec<(u32, String)> = Vec::new();
    let mut header_bytes = 0usize;
    let push_header = |header: &mut Vec<(u32, String)>,
                       header_bytes: &mut usize,
                       col: u32,
                       cell: &DataRef|
     -> Result<(), DataError> {
        let name = header_name(cell);
        *header_bytes += name.len();
        if *header_bytes > model::MAX_SOURCE_BYTES as usize {
            return Err(DataError::ValuesTooLarge {
                bytes: *header_bytes,
                limit: model::MAX_SOURCE_BYTES as usize,
            });
        }
        if header.len() + 1 > model::MAX_COLUMNS {
            return Err(DataError::TooManyColumns {
                count: header.len() + 1,
                limit: model::MAX_COLUMNS,
            });
        }
        header.push((col, name));
        Ok(())
    };
    if let Some(cell) = &first {
        push_header(
            &mut header,
            &mut header_bytes,
            cell.get_position().1,
            cell.get_value(),
        )?;
    }
    drop(first);
    let mut names: Vec<String> = Vec::new();
    let mut width = 0usize;
    let mut header_done = false;
    let finalize = |header: &[(u32, String)]| -> Result<Vec<String>, DataError> {
        let mut names: Vec<String> = Vec::new();
        for (col, name) in header {
            // Column GAPS INSIDE the table read as empty names — an
            // interior one is refused by the builder, exactly as a
            // CSV source's empty header name is. Trailing empty
            // header cells are the dimension's padding, not columns.
            let at = (col - header_col) as usize;
            if at > model::MAX_COLUMNS {
                return Err(DataError::TooManyColumns {
                    count: at,
                    limit: model::MAX_COLUMNS,
                });
            }
            while names.len() < at {
                names.push(String::new());
            }
            names.push(name.clone());
        }
        while names.last().is_some_and(String::is_empty) {
            names.pop();
        }
        if names.len() > model::MAX_COLUMNS {
            return Err(DataError::TooManyColumns {
                count: names.len(),
                limit: model::MAX_COLUMNS,
            });
        }
        Ok(names)
    };
    let mut rows: Vec<Row> = Vec::new();
    let mut cells_seen = 0usize;
    // Shared strings are the one place a workbook's values MULTIPLY:
    // the XML stores one string, the CELLS reference it many times,
    // and the snapshot copies per cell. The materialized-byte budget
    // (the builder's own) counts every copy as it is made, so one
    // giant string referenced from many cells is a refusal, not a
    // many-times-the-file allocation (CodeRabbit round 2).
    let mut value_bytes = 0usize;
    while let Some(cell) = cells.next_cell()? {
        let (row, col) = cell.get_position();
        if (row, col) <= last {
            return Err(DataError::CellsOutOfOrder { row, col });
        }
        last = (row, col);
        if row == header_row {
            push_header(&mut header, &mut header_bytes, col, cell.get_value())?;
            continue;
        }
        debug_assert!(row > header_row, "the order guard walked forward");
        if !header_done {
            names = finalize(&header)?;
            width = names.len();
            header_done = true;
        }
        // Every materialized row pays the caps the moment it exists —
        // gaps materialize as rows of empty cells, so a sparse sheet
        // cannot out-run the caps by spreading.
        //
        // This cell's 1-based offset past the header. When a row's
        // FIRST cell arrives, every earlier data row exists and this
        // one does not.
        let target = (row - header_row) as usize;
        // Rows the stream stepped over are interior gaps — rows of
        // empty cells, not skipped.
        while rows.len() + 1 < target {
            budget_row(&mut rows, &mut cells_seen, width)?;
        }
        // This cell's column offset from the table's left boundary.
        let off = col as i64 - header_col as i64;
        // A value under no header cell — left of the table's start or
        // past its last named column — is data the model would have
        // to drop to import: refuse it instead (`got` is the row's
        // width through this cell, the last the stream yields in its
        // row; a LEFT overflow reports one past the width, the value
        // being outside the named span). An EMPTY cell out there is
        // stored padding, ignored as the trailing-header trim ignores
        // its own.
        if (off < 0 || off as usize >= width) && !cell.get_value().is_empty() {
            return Err(DataError::RowWidth {
                row: row as usize,
                got: usize::try_from(off).map_or(width + 1, |o| o + 1),
                want: width,
            });
        }
        // Open the row on its first cell.
        if rows.len() + 1 == target {
            budget_row(&mut rows, &mut cells_seen, width)?;
        }
        if let Ok(at) = usize::try_from(off) {
            if let Some(slot) = rows[target - 1].get_mut(at) {
                *slot = cell_value(cell.get_value());
                if let Value::String(s) = slot {
                    value_bytes += s.len();
                    if value_bytes > model::MAX_SOURCE_BYTES as usize {
                        return Err(DataError::ValuesTooLarge {
                            bytes: value_bytes,
                            limit: model::MAX_SOURCE_BYTES as usize,
                        });
                    }
                }
            }
        }
    }
    // The header-only sheet: no data cell ever finalized it — its
    // columns stand, with no rows under them.
    if !header_done {
        names = finalize(&header)?;
    }
    // Trailing fully-empty rows are not data: a styled blank row is a
    // stored cell (a `<c>` with a style and no value) and arrives as
    // a row of empty values — the sheet's own padding, not a row of
    // data. Interior all-empty rows ARE rows of empty cells.
    while rows
        .last()
        .is_some_and(|row| row.iter().all(Value::is_empty))
    {
        rows.pop();
    }

    let name = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    Recordset::build(name, names, rows)
}

/// Materialize one row of `width` cells under the row and cell caps
/// — every row a sparse sheet's gaps or data ask for pays the caps
/// the moment it exists, never in a dense batch afterwards.
fn budget_row(rows: &mut Vec<Row>, cells_seen: &mut usize, width: usize) -> Result<(), DataError> {
    rows.push(vec![Value::Empty; width]);
    *cells_seen += width;
    if rows.len() > model::MAX_ROWS {
        return Err(DataError::TooManyRows {
            count: rows.len(),
            limit: model::MAX_ROWS,
        });
    }
    if *cells_seen > model::MAX_CELLS {
        return Err(DataError::TooManyCells {
            count: *cells_seen,
            limit: model::MAX_CELLS,
        });
    }
    Ok(())
}

/// Read the source once, refusing anything past the byte cap ON THE
/// BYTES ACTUALLY READ (round 3 on W3.1): the metadata check bounds
/// the open, and the bound re-asserted here is what a concurrent
/// append cannot slip past — the returned bytes are the immutable
/// input every later check and the parse itself work on.
fn read_bounded(path: &Path) -> Result<Vec<u8>, DataError> {
    let mut file = File::open(path)?;
    check_source_size(path)?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(model::MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > model::MAX_SOURCE_BYTES {
        return Err(DataError::SourceTooLarge {
            bytes: bytes.len() as u64,
            limit: model::MAX_SOURCE_BYTES,
        });
    }
    Ok(bytes)
}

/// Bound the workbook's EXPANSION before `calamine` reads a byte of
/// XML (CodeRabbit round 1 on W3.1): a zip is a compression
/// container, and `Xlsx::new` eagerly materializes the shared-strings
/// part — a few MiB of compressed XML can hide GiBs of expanded
/// strings no file-size cap sees. The pre-pass streams every entry's
/// decompressed bytes past a counting sink and refuses past the byte
/// cap: the same budget a plain file source's whole bytes already
/// obey, applied to what the workbook DECODES to. It costs one extra
/// decompression of a source the import reads once either way.
///
/// The styles part is also AUDITED for what `Xlsx::new` retains past
/// its decoded size (PR #620 review): calamine's style parse keeps
/// one owned font clone per `cellXfs` `<xf>`, so a font with a huge
/// name referenced by many cell formats multiplies that name's bytes
/// far beyond anything the decoded-parts budget sees — a styles part
/// decoding to a couple of MiB can retain a hundred times the cap.
/// The audit charges each `<xf>` the name length of the font its
/// `fontId` names, the same copies the parse itself would keep.
fn check_expanded_size(bytes: &[u8]) -> Result<(), DataError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut budget = model::MAX_SOURCE_BYTES;
    let mut buf = [0u8; 64 * 1024];
    let mut styles: Vec<u8> = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        // The styles part rides the same decoded-bytes budget, so
        // buffering it is bounded by the cap the loop enforces.
        let is_styles = entry.name().map(|n| n == "xl/styles.xml").unwrap_or(false);
        loop {
            let read = entry.read(&mut buf)?;
            if read == 0 {
                break;
            }
            if budget < read as u64 {
                return Err(DataError::WorkbookExpandsTooLarge {
                    bytes: model::MAX_SOURCE_BYTES - budget + read as u64,
                    limit: model::MAX_SOURCE_BYTES,
                });
            }
            budget -= read as u64;
            if is_styles {
                styles.extend_from_slice(&buf[..read]);
            }
        }
    }
    let amplified = styles_amplification(&styles);
    if amplified > model::MAX_SOURCE_BYTES {
        return Err(DataError::StylesAmplifyTooLarge {
            bytes: amplified,
            limit: model::MAX_SOURCE_BYTES,
        });
    }
    Ok(())
}

/// The retained font-copy bytes the styles part asks `Xlsx::new` to
/// keep: each `cellXfs` `<xf>` is charged the name length of the
/// font its `fontId` names (`Font`'s one owned string, cloned per
/// xf; a missing fontId names font 0, per OOXML). Raw attribute
/// bytes are charged — entity decoding only shrinks a name — and
/// `cellStyleXfs` is left alone, exactly the section calamine's own
/// parse leaves alone. A tag-level walk, not a parse: anything
/// malformed ends the scan and fails in the real parse instead.
fn styles_amplification(styles: &[u8]) -> u64 {
    #[derive(PartialEq)]
    enum Section {
        Other,
        Fonts,
        Font,
        CellXfs,
    }
    let mut section = Section::Other;
    let mut font_names: Vec<u64> = Vec::new();
    let mut font_name = 0u64;
    let mut total = 0u64;
    let mut rest = styles;
    while let Some(open) = rest.iter().position(|b| *b == b'<') {
        let Some(len) = rest[open + 1..].iter().position(|b| *b == b'>') else {
            break; // unterminated tag: the real parse will refuse it
        };
        let tag = &rest[open + 1..open + 1 + len];
        rest = &rest[open + 1 + len + 1..];
        let closing = tag.first() == Some(&b'/');
        let name_end = tag
            .iter()
            .position(|b| b.is_ascii_whitespace())
            .unwrap_or(tag.len());
        let name = &tag[usize::from(closing)..name_end];
        match (name, &section) {
            (b"fonts", _) => {
                section = if closing {
                    Section::Other
                } else {
                    Section::Fonts
                }
            }
            (b"font", Section::Fonts) if !closing => {
                font_name = 0;
                section = Section::Font;
            }
            (b"font", Section::Font) => {
                font_names.push(font_name);
                section = Section::Fonts;
            }
            (b"name", Section::Font) if !closing => {
                if let Some(value) = attr_value(tag, b"val") {
                    font_name = value.len() as u64;
                }
            }
            (b"cellXfs", _) => {
                section = if closing {
                    Section::Other
                } else {
                    Section::CellXfs
                }
            }
            (b"xf", Section::CellXfs) if !closing => {
                let id = attr_value(tag, b"fontId")
                    .and_then(|v| std::str::from_utf8(v).ok())
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0);
                total += font_names.get(id).copied().unwrap_or(0);
            }
            _ => {}
        }
    }
    total
}

/// One attribute's value bytes: `attr="value"` or `attr='value'`,
/// wherever it sits in the tag (self-closing slash included).
fn attr_value<'a>(tag: &'a [u8], attr: &[u8]) -> Option<&'a [u8]> {
    let mut at = 0;
    while let Some(found) = tag[at..]
        .windows(attr.len())
        .position(|w| w == attr)
        .map(|p| p + at)
    {
        let eq = found + attr.len();
        if *tag.get(eq)? != b'=' {
            at = eq;
            continue;
        }
        let quote = *tag.get(eq + 1)?;
        if quote != b'"' && quote != b'\'' {
            at = eq + 1;
            continue;
        }
        let start = eq + 2;
        let end = tag[start..]
            .iter()
            .position(|b| *b == quote)
            .map(|p| p + start)?;
        return Some(&tag[start..end]);
    }
    None
}

/// One header cell as its column name: the cell's rendered text — a
/// number-typed header names its column by its rendered number, the
/// way a CSV header field carries whatever text it carries. An empty
/// cell names nothing (`""`, refused by the builder unless trailing).
fn header_name(cell: &DataRef) -> String {
    match cell_value(cell) {
        Value::Empty => String::new(),
        v => v.render(),
    }
}

/// One worksheet cell as a [`Value`] — the typing the workbook itself
/// carries (see [`from_xlsx`] for the text-stays-text and date
/// decisions). The stream's [`DataRef`] is the same value surface as
/// [`Data`] with shared strings borrowed — the cell is converted on
/// the spot, never held.
fn cell_value(cell: &DataRef) -> Value {
    match cell {
        DataRef::Empty => Value::Empty,
        DataRef::Int(i) => Value::from_i64_exact(*i),
        // The storage cannot spell NaN or infinity; should one arrive
        // anyway the text mapping is the SQLite reader's rule —
        // non-finite numbers degrade to their text, never a poisoned
        // f64.
        DataRef::Float(f) if f.is_finite() => Value::Number(*f),
        DataRef::Float(f) => Value::String(format!("{f}")),
        DataRef::String(s) => Value::String(s.clone()),
        DataRef::SharedString(s) => Value::String((*s).into()),
        DataRef::Bool(b) => Value::String(if *b { "TRUE" } else { "FALSE" }.into()),
        // The serial number is the value the file stores; typed date
        // text is #605 W3.4b's coercion boundary.
        DataRef::DateTime(dt) => Value::Number(dt.as_f64()),
        DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => Value::String(s.clone()),
        DataRef::Error(e) => Value::String(e.to_string()),
    }
}
