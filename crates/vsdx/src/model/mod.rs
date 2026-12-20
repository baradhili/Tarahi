//! The VSDX document model: sheets of cells/sections, with master and
//! stylesheet inheritance resolution.
//!
//! v0.2: every container is ordered and every element keeps its original
//! attribute list, so a parsed document can be written back without data
//! loss (unknown cells, attributes, and whole elements survive verbatim).
//!
//! Layout: [`raw`] the verbatim-kept elements and ordered attribute
//! lists; [`cell`] the cells, rows, and sections; [`sheet`] the
//! ShapeSheet and its child containers; [`shape`]/[`master`]/[`page`]/
//! [`style`] the document entities; [`document`] the parsed document and
//! master/style inheritance resolution; [`env`] the instance evaluation
//! environments; [`snap_glue`] the DocumentSettings snap & glue
//! settings; [`legacy_colors`] the extracted Visio 2003–2010 colour
//! sets behind `User.msvThemeColors`; [`validation`] the
//! diagram-validation part (rule sets, rules, issues); and [`data`]
//! the data-linking parts (#32).

mod cell;
mod data;
mod document;
mod env;
mod legacy_colors;
mod master;
mod page;
mod raw;
mod shape;
mod sheet;
mod snap_glue;
mod style;
mod validation;

pub use cell::{Cell, Row, Section};
pub use data::{
    AdoCache, CacheAttributeType, CacheRow, DataColumn, DataColumns, DataParts, DataRecordSet,
    PrimaryKey, RecordsetRel, RefreshConflict, RowKeyValue, RowMap,
};
pub use document::{AuthoredDataParts, DocItem, Document, MediaRef, ThemeSchemeColors};
pub use env::{instance_env, qualified_env};
pub use legacy_colors::{
    legacy_color_theme, legacy_theme_color, resolve_legacy_color_theme, LegacyColorRole,
    LegacyColorTheme, LegacySelectorError, LEGACY_COLOR_THEMES,
};
pub use master::Master;
pub use page::Page;
pub use raw::{Attrs, RawEl};
pub use shape::{find_shape_by_id, find_shape_by_id_mut, find_shape_by_name_u, Shape, ShapeFlow};
pub use sheet::{IndexChild, Sheet, SheetChild, SHAPE_DATA_SECTIONS};
pub use snap_glue::{glue_bits, snap_bits, DocSnapGlue};
pub use style::{builtin_defaults, StyleSheet};
pub use validation::{
    Issue, IssueTarget, Issues, Rule, RuleInfo, RuleSet, RuleSetFlags, RuleSets, Validation,
    ValidationProperties,
};

#[cfg(test)]
mod tests;
