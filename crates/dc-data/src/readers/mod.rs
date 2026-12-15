//! Tier-1 source readers — one module per format, one
//! [`crate::Recordset`] out of each.

pub mod csv;
pub mod json;
pub mod sqlite;

use std::path::Path;

use crate::error::DataError;
use crate::model;

/// Reject a source over the byte cap, from metadata, BEFORE any
/// read — an unbounded `fs::read` on a crafted file is the first
/// denial vector.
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

/// Strip a leading UTF-8 BOM if present.
///
/// Excel-style exports open CSV files with one, and both the `csv`
/// crate and `serde_json` would otherwise fold it into the first
/// column name.
pub(crate) fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix("\u{feff}".as_bytes()).unwrap_or(bytes)
}
