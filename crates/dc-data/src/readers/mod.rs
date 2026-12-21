//! Tier-1 source readers — one module per format, one
//! [`crate::Recordset`] out of each.

pub mod csv;
pub mod json;
pub mod sqlite;
pub mod xlsx;

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::error::DataError;
use crate::model;

/// Reject a source over the byte cap, from metadata, BEFORE any
/// read — an unbounded `fs::read` on a crafted file is the first
/// denial vector. (The file readers go further and use
/// [`read_source`]; this stays for SQLite, whose connection opens
/// the file itself.)
pub(crate) fn check_source_size(path: &Path) -> Result<(), DataError> {
    let bytes = std::fs::metadata(path)?.len();
    if bytes > model::MAX_SOURCE_BYTES {
        return Err(DataError::SourceTooLarge {
            bytes,
            limit: model::MAX_SOURCE_BYTES,
        });
    }
    Ok(())
}

/// Read a file source BOUNDED by the byte cap. The metadata check
/// runs first (cheap refusal of the already-oversized), but it is
/// advisory — the file can grow between the stat and the read — so
/// the read itself stops one byte past the cap and anything that
/// long is a refusal, never an unbounded slurp.
pub(crate) fn read_source(path: &Path) -> Result<Vec<u8>, DataError> {
    check_source_size(path)?;
    let mut buf = Vec::new();
    File::open(path)?
        .take(model::MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > model::MAX_SOURCE_BYTES {
        return Err(DataError::SourceTooLarge {
            bytes: buf.len() as u64,
            limit: model::MAX_SOURCE_BYTES,
        });
    }
    Ok(buf)
}

/// Strip a leading UTF-8 BOM if present.
///
/// Excel-style exports open CSV files with one, and both the `csv`
/// crate and `serde_json` would otherwise fold it into the first
/// column name.
pub(crate) fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix("\u{feff}".as_bytes()).unwrap_or(bytes)
}
