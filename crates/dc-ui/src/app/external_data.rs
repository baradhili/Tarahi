//! The External Data window (#32 W2.8, the wave's last task): the
//! recordset grid — columns from the document's `DataColumns`, rows
//! from the ADO snapshot cache, the key column marked — and the
//! refreshes that re-read each recordset's source file and apply the
//! W2.6 keyed-diff refresh as ONE undoable step per recordset.
//!
//! The reference (Visio 2016 — the owner's screenshots on #32) is the
//! window's anatomy: a row-selector gutter with the current row
//! banded, bordered button-like headers, numerics right-aligned and
//! text left-aligned with an ellipsis, a horizontal scrollbar, and a
//! bottom bar of first/previous/next/last with the recordset's name
//! on a tab. The window opens at the drawing's right edge, where the
//! reference pins it. It rides the #30 Shape Data window patterns:
//! closable by the title-bar X and a labeled Close button. The window
//! is app chrome and outlives its document; what it shows does not:
//! the shown recordset, row and report reset on a document swap
//! (`reset_external_data_view`), and the sources named for a
//! document's recordsets travel with THAT document (recordset IDs
//! collide across documents).
//!
//! The snapshot contract shapes the source row: a recordset caches
//! its data and never stores a live connection (`connections.xml` is
//! the exchange layer's, #605 W3.3), so the window carries a source
//! the author names once per recordset — the refresh is TOLD the
//! fresh source exactly as the CLI driver is. Reading rides
//! [`dc::data::read_fresh_source`], the CLI's own reader-and-stamp
//! seam, so the window and `dc data refresh` cannot drift; the reader
//! is native-only (dc-data has no wasm32 build) and the web build
//! shows a note in the row's place. A refresh is a FLIGHT
//! ([`RefreshFlight`]): a worker reads the sources — I/O of
//! unbounded latency that never blocks a frame — and the diff and its
//! batch land on the frame the reads arrive, only if the document
//! still stands where the flight left it. The conflict mode is the
//! recordset's stored `RefreshOverwriteAll` (W2.7) — no control
//! anywhere in this surface sets it (#604 W2.9d: the reference
//! pictures no mode picker; the CLI's `--overwrite-all` persists it).

use super::*;

/// The row-selector gutter's width.
const GUTTER_W: f32 = 22.0;
/// A grid column's width bounds — measured from its text, clamped.
const COL_MIN_W: f32 = 48.0;
const COL_MAX_W: f32 = 180.0;
/// The room a column keeps around its text.
const COL_PAD: f32 = 12.0;
/// How many rows of a column are measured for its width.
const COL_MEASURE_ROWS: usize = 100;
/// The room a header keeps for the key glyph before its text.
const KEY_ROOM: f32 = 16.0;

/// A recordset's named fresh source — what the window's Refresh and
/// the ribbon's Refresh All re-read. Session state keyed by recordset
/// id: the package records no source (#605), so the author names it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DataSource {
    /// The source file's path as the field shows it: what the author
    /// typed, or a picked path's display form.
    pub path: String,
    /// A picked path exactly as the picker returned it, kept while the
    /// field still shows it untouched: a path need not be UTF-8, its
    /// display form can lose bytes, and a refresh reads the FILE — so
    /// it reads this, never the text. The field's first edit drops it.
    picked: Option<PathBuf>,
    /// The SQLite table or Excel worksheet to read (`dc data`'s
    /// `--table`); empty for the formats that carry exactly one
    /// recordset, and optional for a workbook with one visible
    /// worksheet.
    pub table: String,
}

impl DataSource {
    pub(crate) fn is_empty(&self) -> bool {
        self.path.trim().is_empty() && self.table.trim().is_empty()
    }

    /// A SQLite database — the one source kind REQUIRING a table. The
    /// web build shows no source row, so nothing reads it there.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn is_sqlite(&self) -> bool {
        let p = self.path.trim().to_ascii_lowercase();
        [".db", ".sqlite", ".sqlite3"]
            .iter()
            .any(|ext| p.ends_with(ext))
    }

    /// An Excel workbook (#605 W3.1) — a multi-recordset source the
    /// way a database is: the worksheet the reader is TOLD (the
    /// field's ask), where a workbook with one visible worksheet is
    /// its own answer and the field may stay empty.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn is_workbook(&self) -> bool {
        self.path.trim().to_ascii_lowercase().ends_with(".xlsx")
    }

    /// Whether the source asks for its recordset-within-the-file: a
    /// database always (its table), a workbook optionally (its
    /// worksheet). The field stays hidden for CSV and JSON — the file
    /// names its only recordset.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn asks_table(&self) -> bool {
        self.is_sqlite() || self.is_workbook()
    }

    /// The ask's label, by the source's kind: a database's table, a
    /// workbook's worksheet.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn table_label(&self) -> String {
        if self.is_workbook() {
            crate::i18n::strs().msg_data_worksheet_label()
        } else {
            crate::i18n::strs().msg_data_table_label()
        }
    }

    /// The table the reader is told to read: a SQLite source's, a
    /// workbook's worksheet, and no other source's (`None` where the
    /// file names its only recordset). A table named for a SQLite
    /// source stays in the field after the source changes to a CSV or
    /// JSON file — the field is hidden then, and the reader refuses a
    /// table for those, in the CLI's `--table` wording, for a reason
    /// nothing on screen shows. A WORKSHEET name is the sheet's own
    /// text — Excel keeps leading and trailing spaces as part of the
    /// name and the reader matches exactly, so the field passes
    /// through untouched (`" Data "` and `"Data"` are different
    /// sheets, PR #620 review); trim only to recognize a blank
    /// field, the way a SQLite identifier still trims.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn table_arg(&self) -> Option<&str> {
        if !self.asks_table() {
            return None;
        }
        if self.is_workbook() {
            return (!self.table.trim().is_empty()).then_some(self.table.as_str());
        }
        let t = self.table.trim();
        (!t.is_empty()).then_some(t)
    }

    /// A source typed into the field: no pick stands behind it.
    pub(crate) fn typed(path: impl Into<String>, table: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            picked: None,
            table: table.into(),
        }
    }

    /// A picked file: the field shows its display form, the refresh
    /// reads the path itself.
    pub(super) fn set_picked(&mut self, path: PathBuf) {
        self.path = path.display().to_string();
        self.picked = Some(path);
    }

    /// The file a refresh reads: the pick's own bytes while they
    /// stand, else the typed text.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn read_path(&self) -> PathBuf {
        self.picked
            .clone()
            .unwrap_or_else(|| PathBuf::from(self.path.trim()))
    }

    /// After a frame's edit of the field: text the pick did not put
    /// there is the author's, and the pick's bytes no longer stand.
    pub(crate) fn field_edited(&mut self, shown_before: &str) {
        if self.path != shown_before {
            self.picked = None;
        }
    }

    /// What keeps a refresh from starting, said in the window's own
    /// terms: no source, or a SQLite source with no table named. The
    /// reader's error for the second case is the CLI's `--table`
    /// wording — not this surface's.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn problem(&self) -> Option<String> {
        let s = crate::i18n::strs();
        if self.path.trim().is_empty() {
            Some(s.msg_data_source_missing())
        } else if self.is_sqlite() && self.table.trim().is_empty() {
            Some(s.msg_data_table_missing())
        } else {
            None
        }
    }
}

/// One grid column, as the window paints it.
struct GridColumn {
    /// The header: the column's `Label`, falling back to its raw
    /// `ColumnNameID` (the dialogs' rule).
    header: String,
    /// `DataType="2"` — right-aligned, the reference's numeric rule.
    numeric: bool,
    /// The `PrimaryKey` column — its header carries the key glyph.
    key: bool,
}

/// One grid row: its RowID (the cache's synthetic `c0`) and where it
/// sits in the recordset's cache — its cells resolve on demand
/// ([`GridData::cell`]), so a frame costs the rows it shows, never the
/// table.
#[derive(Clone, Copy)]
struct GridRow {
    row_id: i64,
    at: usize,
}

/// The shown recordset's row index — every cached row's RowID by its
/// place, and each RowID's place — kept across frames and rebuilt only
/// when the document's edit revision, the shown recordset, or the
/// cache's row count moves: a 100,000-row table is scanned once per
/// edit, not once per frame. Reset with the window's other
/// document-scoped state.
#[derive(Default)]
pub(crate) struct RowIndex {
    version: u64,
    recordset: Option<i64>,
    len: usize,
    rows: Vec<GridRow>,
    /// RowID → its place in `rows`. Is the current row still listed,
    /// and where: read in O(1), never by walking the table.
    places: std::collections::HashMap<i64, usize>,
}

/// The shown recordset as the grid paints it, resolved once a frame
/// and BORROWED: the headers are its only copies, the rows read the
/// cache through the kept index. A recordset of 100,000 rows by 20
/// columns is two million cells — copied per frame, that is a stall
/// before the first row is even laid out; the visible slice is a few
/// dozen.
#[derive(Default)]
struct GridData<'a> {
    columns: Vec<GridColumn>,
    rows: &'a [GridRow],
    /// RowIDs with a flagged binding — W2.7's standing divergence
    /// report (`RefreshConflict`).
    conflicted: std::collections::HashSet<i64>,
    /// Each column's `ColumnNameID` — the name a cache row's attribute
    /// is looked up by.
    names: Vec<&'a str>,
    /// The recordset's cache rows.
    cached: &'a [vsdx::model::CacheRow],
    /// The kept index's RowID → place lookup.
    places: Option<&'a std::collections::HashMap<i64, usize>>,
}

impl GridData<'_> {
    /// The row's place in the table, `None` where the recordset no
    /// longer lists it — the scroll-to-row reveal's index, and the
    /// current row's validity.
    fn place(&self, row_id: i64) -> Option<usize> {
        self.places?.get(&row_id).copied()
    }
    /// One cell of one row: the attribute its column names — empty
    /// where the cache carries none (the ADO null).
    fn cell(&self, row: &GridRow, ix: usize) -> &str {
        let Some(name) = self.names.get(ix) else {
            return "";
        };
        self.cached
            .get(row.at)
            .and_then(|cached| cached.attrs.iter().find(|(k, _)| k == name))
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    }

    /// The row's accessible name: its cells' values, in order.
    fn label(&self, row: &GridRow) -> String {
        (0..self.names.len())
            .map(|ix| self.cell(row, ix))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// One nav-bar step.
#[derive(Clone, Copy, PartialEq)]
enum Nav {
    First,
    Prev,
    Next,
    Last,
}

/// A recordset's tab name: its `Name` (the source stem), `#id` when
/// it carries none.
pub(crate) fn recordset_name(rs: &vsdx::model::DataRecordSet) -> String {
    rs.name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| format!("#{}", rs.id))
}

/// Resolve the grid: columns from the recordset's `DataColumns`, rows
/// from the cache its own Rel resolves to (the linking engine's
/// resolution), the flagged bindings from `RefreshConflict`. Borrows
/// the parts and the kept `index` — nothing row-scaled is copied or
/// scanned here unless the index is stale.
fn grid_data<'a>(
    parts: &'a vsdx::model::DataParts,
    rs_id: i64,
    version: u64,
    index: &'a mut RowIndex,
) -> GridData<'a> {
    let mut grid = GridData::default();
    let rs = parts.recordsets.iter().find(|r| r.id == rs_id);
    if let Some(rs) = rs {
        let key_col = rs
            .primary_key
            .as_ref()
            .and_then(|pk| pk.column_name_id.as_deref());
        if let Some(cols) = rs.columns.as_ref() {
            grid.columns = cols
                .columns
                .iter()
                .map(|c| GridColumn {
                    header: c
                        .label
                        .as_deref()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| c.column_name_id.clone()),
                    numeric: c.data_type.as_deref() == Some("2"),
                    key: key_col == Some(c.column_name_id.as_str()),
                })
                .collect();
            grid.names = cols
                .columns
                .iter()
                .map(|c| c.column_name_id.as_str())
                .collect();
        }
    }
    grid.cached = rs
        .and_then(|rs| rs.cache_part.as_deref())
        .and_then(|part| parts.caches.iter().find(|c| c.part == part))
        .map(|cache| cache.rows.as_slice())
        .unwrap_or_default();
    if index.version != version || index.recordset != Some(rs_id) || index.len != grid.cached.len()
    {
        index.rows = grid
            .cached
            .iter()
            .enumerate()
            .map(|(at, row)| GridRow {
                row_id: attr_i64(&row.attrs, "c0"),
                at,
            })
            .collect();
        index.places = index
            .rows
            .iter()
            .enumerate()
            .map(|(at, row)| (row.row_id, at))
            .collect();
        index.version = version;
        index.recordset = Some(rs_id);
        index.len = grid.cached.len();
    }
    grid.rows = &index.rows;
    grid.places = Some(&index.places);
    if let Some(rs) = rs {
        grid.conflicted
            .extend(rs.refresh_conflicts.iter().map(|f| f.row_id));
    }
    grid
}

/// An attribute's value as i64 (`c0` — the synthetic RowID — is
/// numeric; an absent or unreadable one reads 0, matching no real
/// RowID the conflict records carry).
fn attr_i64(attrs: &[(String, String)], name: &str) -> i64 {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0)
}

/// The current row after one nav step, clamped to the grid's ends.
fn stepped_row(rows: &[GridRow], current: Option<i64>, nav: Nav) -> Option<i64> {
    if rows.is_empty() {
        return None;
    }
    let at = rows
        .iter()
        .position(|r| Some(r.row_id) == current)
        .unwrap_or(0) as isize;
    let last = rows.len() as isize - 1;
    let target = match nav {
        Nav::First => 0,
        Nav::Prev => at - 1,
        Nav::Next => at + 1,
        Nav::Last => last,
    }
    .clamp(0, last);
    rows.get(target as usize).map(|r| r.row_id)
}

/// A nav button's glyph, the reference's bar-and-chevron — mirrored
/// with the bar under RTL (the bar marks the grid's far end).
fn nav_glyph(nav: Nav, rtl: bool) -> &'static str {
    match (nav, rtl) {
        (Nav::First, false) => "|‹",
        (Nav::First, true) => "›|",
        (Nav::Prev, false) => "‹",
        (Nav::Prev, true) => "›",
        (Nav::Next, false) => "›",
        (Nav::Next, true) => "‹",
        (Nav::Last, false) => "›|",
        (Nav::Last, true) => "|‹",
    }
}

/// Each column's width: its header's and its first rows' widest text
/// (measured, not guessed), clamped, plus the room around it.
fn column_widths(ui: &egui::Ui, grid: &GridData<'_>) -> Vec<f32> {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let painter = ui.painter();
    grid.columns
        .iter()
        .enumerate()
        .map(|(ix, col)| {
            // The measured sample resolves here — the only rows whose
            // cells a frame reads besides the visible slice.
            let widest = std::iter::once(col.header.as_str())
                .chain(
                    grid.rows
                        .iter()
                        .take(COL_MEASURE_ROWS)
                        .map(|r| grid.cell(r, ix)),
                )
                .map(|t| {
                    painter
                        .layout_no_wrap(t.to_owned(), font.clone(), Color32::PLACEHOLDER)
                        .size()
                        .x
                })
                .fold(0.0f32, f32::max);
            let key_room = if col.key { KEY_ROOM } else { 0.0 };
            widest.clamp(COL_MIN_W, COL_MAX_W) + COL_PAD + key_room
        })
        .collect()
}

/// One row's cells, laid across `rect` in visual order: the gutter at
/// the reading start, then the columns. Returns the gutter's rect
/// and each column's (index, rect) in visual order.
fn row_cells(
    rect: egui::Rect,
    widths: &[f32],
    order: &[usize],
    rtl: bool,
) -> (egui::Rect, Vec<(usize, egui::Rect)>) {
    // The table reads from the row's reading start — the left edge
    // under LTR, the right under RTL (#257) — so a row wider than its
    // table (a viewport's width) leaves the spare at the reading END.
    let total = GUTTER_W + widths.iter().sum::<f32>();
    let mut x = if rtl {
        rect.right() - total
    } else {
        rect.left()
    };
    let mut take = |w: f32| {
        let r =
            egui::Rect::from_min_max(egui::pos2(x, rect.top()), egui::pos2(x + w, rect.bottom()));
        x += w;
        r
    };
    let gutter = (!rtl).then(|| take(GUTTER_W));
    let cells = order.iter().map(|&ix| (ix, take(widths[ix]))).collect();
    let gutter = gutter.unwrap_or_else(|| take(GUTTER_W));
    (gutter, cells)
}

/// Paint one cell's text: single-line, an ellipsis past the cell,
/// at the reading start (`at_start`) or the far edge — text columns
/// and the gutter read from the start, numerics sit at the far edge,
/// and both mirror under RTL (#257). Paint only — the cell's
/// accessible node is its own widget (a Label here would take the
/// row's click).
fn cell_text(ui: &egui::Ui, rect: egui::Rect, text: &str, at_start: bool, color: Color32) {
    if text.is_empty() {
        return;
    }
    let font = egui::TextStyle::Body.resolve(ui.style());
    // One row, no wider than the cell: past it the galley elides.
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = (rect.width() - 8.0).max(0.0);
    job.wrap.max_rows = 1;
    let galley = ui.painter().layout_job(job);
    let size = galley.size();
    let leading = at_start != crate::i18n::rtl();
    let x = if leading {
        rect.left() + 4.0
    } else {
        rect.right() - 4.0 - size.x
    };
    ui.painter()
        .galley(egui::pos2(x, rect.center().y - size.y / 2.0), galley, color);
}

/// One cell's border — the grid line each column and row draws.
fn cell_frame(ui: &egui::Ui, rect: egui::Rect, line: egui::Stroke) {
    ui.painter()
        .rect_stroke(rect.shrink(0.5), 0, line, egui::StrokeKind::Inside);
}

/// The current row's dotted focus outline (the reference's).
fn dotted_outline(ui: &egui::Ui, rect: egui::Rect) {
    let color = ui.visuals().selection.stroke.color;
    let p = ui.painter();
    // The reference marks the row's cells, its gutter outside the
    // outline.
    let rect = rect.shrink(1.0);
    let dot = |x: f32, y: f32| {
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(1.0, 1.0)),
            0,
            color,
        )
    };
    let mut x = rect.left();
    while x < rect.right() {
        dot(x, rect.top());
        dot(x, rect.bottom() - 1.0);
        x += 3.0;
    }
    let mut y = rect.top();
    while y < rect.bottom() {
        dot(rect.left(), y);
        dot(rect.right() - 1.0, y);
        y += 3.0;
    }
}

/// Paint the grid — the header row, then the cached rows — and report
/// the clicked row (any cell or the gutter selects its row). The rows
/// are VIRTUALIZED: the body reserves the whole table's height, and
/// only the rows the viewport shows are laid out — a recordset of
/// 100,000 rows costs its visible slice, never its table. A row a
/// navigation step just selected (`reveal`) is scrolled into view by
/// its place in the table, before the slice is chosen (it may sit far
/// outside it this frame): vertically only — a wide table scrolled
/// sideways keeps its place.
fn paint_grid(
    ui: &mut egui::Ui,
    grid: &GridData<'_>,
    current: Option<i64>,
    reveal: Option<i64>,
) -> Option<i64> {
    let widths = column_widths(ui, grid);
    let rtl = crate::i18n::rtl();
    // The columns in visual order — the reading start first.
    let order: Vec<usize> = if rtl {
        (0..grid.columns.len()).rev().collect()
    } else {
        (0..grid.columns.len()).collect()
    };
    let table_w = GUTTER_W + widths.iter().sum::<f32>();
    let row_h = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
    let line = ui.visuals().widgets.noninteractive.bg_stroke;
    let text = ui.visuals().text_color();
    // The note, the nav bar and the action bar sit below the grid.
    let max_h = (ui.available_height() - 120.0).max(96.0);
    let mut clicked = None;
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .min_scrolled_height(120.0)
        .max_height(max_h)
        .show(ui, |ui| {
            // Rows span the viewport when the table is narrower.
            let width = table_w.max(ui.available_width());
            // The header row: bordered button-like cells, the text
            // strong; the key column's header carries the key glyph
            // and names its role on hover.
            let (hdr_rect, _) =
                ui.allocate_exact_size(egui::vec2(width, row_h), egui::Sense::hover());
            let (hdr_gutter, hdr_cells) = row_cells(hdr_rect, &widths, &order, rtl);
            ui.painter()
                .rect_filled(hdr_rect, 0, ui.visuals().extreme_bg_color);
            for r in std::iter::once(hdr_gutter).chain(hdr_cells.iter().map(|(_, r)| *r)) {
                cell_frame(ui, r, line);
            }
            for (ix, rect) in &hdr_cells {
                let col = &grid.columns[*ix];
                let mut text_rect = *rect;
                if col.key {
                    let icon = egui::Rect::from_min_size(
                        egui::pos2(rect.left() + 4.0, rect.center().y - 6.0),
                        egui::vec2(12.0, 12.0),
                    );
                    // #257: mirrored columns keep the glyph at the
                    // cell's reading start.
                    let icon = if rtl {
                        egui::Rect::from_min_max(
                            egui::pos2(rect.right() - 16.0, icon.top()),
                            egui::pos2(rect.right() - 4.0, icon.bottom()),
                        )
                    } else {
                        icon
                    };
                    if let Some(tex) = crate::icontex::texture(ui.ctx(), "key", text) {
                        let uv =
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0));
                        ui.painter().image(tex.id(), icon, uv, Color32::WHITE);
                    }
                    // The text starts after the glyph.
                    if rtl {
                        text_rect.max.x -= KEY_ROOM;
                    } else {
                        text_rect.min.x += KEY_ROOM;
                    }
                }
                cell_text(
                    ui,
                    text_rect,
                    &col.header,
                    true,
                    ui.visuals().strong_text_color(),
                );
                let resp = ui.interact(
                    *rect,
                    ui.scope_id().with(("dc-ext-head", ix)),
                    egui::Sense::hover(),
                );
                let label = col.header.clone();
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::ColumnHeader, true, label.clone())
                });
                if col.key {
                    resp.on_hover_text(crate::i18n::strs().msg_key_column_tip());
                }
            }
            // The cached rows. The body reserves the whole table's
            // height at once; a child Ui over the visible slice lays
            // out the rows it shows. The row is ONE named, clickable
            // node (its cells' values, in order — and the gutter with
            // them: the reference's row selector), with a cell node on
            // top of each value.
            let stride = row_h + ui.spacing().item_spacing.y;
            let total = grid.rows.len();
            let (body, _) = ui.allocate_exact_size(
                egui::vec2(width, total as f32 * stride),
                egui::Sense::hover(),
            );
            // The navigation reveal — by the row's place in the
            // table, whether or not this frame shows it. The band is
            // the row's slice inside the viewport's width, so the
            // scroll target asks for no sideways travel.
            if let Some(i) = reveal.and_then(|id| grid.place(id)) {
                let visible = ui.clip_rect();
                let top = body.top() + i as f32 * stride;
                let band = egui::Rect::from_min_max(
                    egui::pos2(body.left().max(visible.left()), top),
                    egui::pos2(body.right().min(visible.right()), top + row_h),
                );
                ui.scroll_to_rect(band, Some(egui::Align::Center));
            }
            let clip = ui.clip_rect();
            let first = ((clip.top() - body.top()) / stride).floor().max(0.0) as usize;
            let last = (((clip.bottom() - body.top()) / stride).ceil() as usize).saturating_add(1);
            let first = first.min(total);
            let last = last.clamp(first, total);
            if first == last {
                return;
            }
            let slice = egui::Rect::from_min_max(
                egui::pos2(body.left(), body.top() + first as f32 * stride),
                egui::pos2(body.right(), body.top() + last as f32 * stride),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(slice)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |rows_ui| {
                    // The slice's rows keep the ids they had in the
                    // whole table.
                    rows_ui.skip_ahead_auto_ids(first);
                    for (i, row) in grid.rows[first..last].iter().enumerate() {
                        let is_current = Some(row.row_id) == current;
                        let flagged = grid.conflicted.contains(&row.row_id);
                        let (rect, resp) = rows_ui
                            .allocate_exact_size(egui::vec2(width, row_h), egui::Sense::click());
                        let label = grid.label(row);
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Row, true, label.clone())
                        });
                        let fill = if is_current {
                            rows_ui.visuals().selection.bg_fill
                        } else if (first + i) % 2 == 1 {
                            rows_ui.visuals().faint_bg_color
                        } else {
                            rows_ui.visuals().extreme_bg_color
                        };
                        rows_ui.painter().rect_filled(rect, 0, fill);
                        let (gutter, cells) = row_cells(rect, &widths, &order, rtl);
                        for r in std::iter::once(gutter).chain(cells.iter().map(|(_, r)| *r)) {
                            cell_frame(rows_ui, r, line);
                        }
                        if is_current {
                            dotted_outline(rows_ui, rect);
                        }
                        // The gutter: the current row's marker, a flagged
                        // binding's mark (the W2.7 report's window reader).
                        let mark = if flagged {
                            rows_ui.visuals().error_fg_color
                        } else {
                            rows_ui.visuals().strong_text_color()
                        };
                        cell_text(
                            rows_ui,
                            gutter,
                            flagged_mark(flagged, is_current, rtl),
                            true,
                            mark,
                        );
                        // The gutter's hover: the reference's row-selector
                        // tooltip — a flagged row's conflict note wins.
                        if rows_ui
                            .input(|i| i.pointer.latest_pos())
                            .is_some_and(|p| gutter.contains(p))
                        {
                            let tip = if flagged {
                                crate::i18n::strs().msg_data_refresh_conflict_row()
                            } else {
                                crate::i18n::strs().msg_data_drag_rows_tip()
                            };
                            resp.clone().on_hover_text(tip);
                        }
                        if resp.clicked() {
                            clicked = Some(row.row_id);
                        }
                        for (ix, cell_rect) in &cells {
                            let col = &grid.columns[*ix];
                            let value = grid.cell(row, *ix);
                            // Text reads from the start; numerics sit at the
                            // far edge (the reference's right-aligned numbers).
                            cell_text(rows_ui, *cell_rect, value, !col.numeric, text);
                            let c = rows_ui.interact(
                                *cell_rect,
                                rows_ui.scope_id().with(("dc-ext-cell", row.row_id, ix)),
                                egui::Sense::click(),
                            );
                            let label = value.to_owned();
                            c.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::GridCell, true, label.clone())
                            });
                            if c.clicked() {
                                clicked = Some(row.row_id);
                            }
                        }
                    }
                },
            );
        });
    clicked
}

/// The gutter's mark: a flagged binding's "!" wins over the current
/// row's chevron (pointing into the grid from the reading start).
fn flagged_mark(flagged: bool, is_current: bool, rtl: bool) -> &'static str {
    if flagged {
        "!"
    } else if is_current {
        if rtl {
            "‹"
        } else {
            "›"
        }
    } else {
        ""
    }
}

impl App {
    /// The External Data window (#32 W2.8). The grid is the shown
    /// recordset's snapshot: one column per `DataColumn`, one row per
    /// cached `z:row`, the `PrimaryKey` column's header carrying the
    /// key glyph with a hover naming its role. A row flagged
    /// `RefreshConflict` carries the flag in its gutter with a hover —
    /// the flag's window reader.
    pub(super) fn external_data_window(&mut self, ctx: &egui::Context) {
        if !self.external_data_open {
            return;
        }
        let s = crate::i18n::strs();
        let recordsets: Vec<(i64, String)> = self
            .ed()
            .and_then(|ed| ed.doc.data_parts.as_ref())
            .map(|parts| {
                parts
                    .recordsets
                    .iter()
                    .map(|rs| (rs.id, recordset_name(rs)))
                    .collect()
            })
            .unwrap_or_default();
        // The shown recordset: the author's pick while it survives,
        // else the first. An authored document's `DataWindowOrder` is
        // not read.
        if !recordsets
            .iter()
            .any(|(id, _)| Some(*id) == self.external_data_rs)
        {
            self.external_data_rs = recordsets.first().map(|(id, _)| *id);
        }
        let shown = self.external_data_rs;
        // The grid borrows the editor's data parts and the kept row
        // index for the frame — those fields alone, so the window's
        // other state stays writable beside them.
        let grid = shown
            .zip(self.ed.as_ref().and_then(|ed| ed.doc.data_parts.as_ref()))
            .map(|(id, parts)| {
                grid_data(parts, id, self.version, &mut self.external_data_row_index)
            })
            .unwrap_or_default();
        // The current (►) row follows the grid: unset or gone, the
        // first row.
        if !self
            .external_data_row
            .is_some_and(|id| grid.place(id).is_some())
        {
            self.external_data_row = grid.rows.first().map(|r| r.row_id);
        }
        let mut current = self.external_data_row;
        // The shown recordset's source draft leaves state for the
        // frame — the egui closure edits it.
        // The source row is native-only: the web build shows the note
        // in its place and never edits the draft.
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut source = shown
            .and_then(|id| self.external_data_sources.remove(&id))
            .unwrap_or_default();
        // What the field showed going in: a frame's edit of it is the
        // author's text, and a picked path's exact bytes no longer
        // stand behind it.
        let path_before = source.path.clone();
        let note = std::mem::take(&mut self.external_data_note);
        // The row a navigation step selected on the frame before, and
        // the one this frame's steps select (the grid painted first).
        let reveal = self.external_data_scroll_to.take();
        let mut scroll_to = None;
        let mut open = true;
        let mut close_btn = false;
        #[cfg(not(target_arch = "wasm32"))]
        let mut refresh_now = false;
        // The source row's Refresh waits out a flight already reading.
        #[cfg(not(target_arch = "wasm32"))]
        let refreshing = self.data_refresh.is_some();
        // The Browse… that sets it rides the native source row.
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut browse_now = false;
        let mut pick: Option<i64> = None;
        // Visio pins the window at the drawing's right edge, a tall
        // pane; default it there, beside the canvas.
        let (win_w, win_h, top_right) = ctx.input(|i| i.viewport().inner_rect).map_or(
            (460.0, 560.0, egui::pos2(440.0, 60.0)),
            |r| {
                let w = (r.width() * 0.45).clamp(320.0, 480.0);
                let h = (r.height() - 100.0).clamp(260.0, 560.0);
                (w, h, r.right_top() + egui::vec2(-w - 12.0, 60.0))
            },
        );
        egui::Window::new(s.msg_external_data())
            .open(&mut open)
            .resizable(true)
            .collapsible(false)
            .default_width(win_w)
            .default_height(win_h)
            .default_pos(top_right)
            .show(ctx, |ui| {
                ui.set_min_size(egui::vec2(win_w - 24.0, win_h - 60.0));
                if recordsets.is_empty() {
                    ui.weak(s.msg_data_no_recordsets());
                } else {
                    // The source row: the file the keyed diff reads,
                    // its table for SQLite / worksheet for a workbook,
                    // and the Refresh. Native
                    // only — the reader rides dc-data (no wasm32
                    // build); the web build shows the note in its
                    // place.
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        row(ui, |ui| {
                            ui.label(s.msg_data_source_label());
                            let edit = ui.add(
                                egui::TextEdit::singleline(&mut source.path)
                                    .desired_width((ui.available_width() - 76.0).max(80.0)),
                            );
                            edit.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::TextInput,
                                    true,
                                    s.msg_data_source_label(),
                                )
                            });
                            if ui.add(egui::Button::new(s.msg_browse())).clicked() {
                                browse_now = true;
                            }
                        });
                        if source.asks_table() {
                            let ask = source.table_label();
                            row(ui, |ui| {
                                ui.label(ask.as_str());
                                let edit = ui.add(
                                    egui::TextEdit::singleline(&mut source.table)
                                        .desired_width(140.0),
                                );
                                edit.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::TextInput,
                                        true,
                                        ask.as_str(),
                                    )
                                });
                            });
                        }
                        row_rev(ui, |ui| {
                            if ui
                                .add_enabled(!refreshing, egui::Button::new(s.msg_refresh_data()))
                                .clicked()
                            {
                                refresh_now = true;
                            }
                        });
                    }
                    #[cfg(target_arch = "wasm32")]
                    ui.weak(s.msg_data_web_refresh());
                    if !note.is_empty() {
                        ui.weak(&note);
                    }
                    ui.add_space(4.0);
                    if let Some(row_id) = paint_grid(ui, &grid, current, reveal) {
                        current = Some(row_id);
                    }
                    // The bottom bar (the reference's): the row
                    // navigation, then the recordset's tab.
                    ui.add_space(4.0);
                    row(ui, |ui| {
                        let mut nav = |ui: &mut egui::Ui, step: Nav, tip: String| {
                            let r = ui
                                .add(egui::Button::new(
                                    egui::RichText::new(nav_glyph(step, crate::i18n::rtl()))
                                        .size(11.0),
                                ))
                                .on_hover_text(&tip);
                            r.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Button, true, tip.clone())
                            });
                            if r.clicked() {
                                current = stepped_row(grid.rows, current, step);
                                // Revealed by the next grid frame — the
                                // nav bar paints after the grid.
                                scroll_to = current;
                            }
                        };
                        nav(ui, Nav::First, s.msg_data_first_row());
                        nav(ui, Nav::Prev, s.msg_data_previous_row());
                        nav(ui, Nav::Next, s.msg_data_next_row());
                        nav(ui, Nav::Last, s.msg_data_last_row());
                        ui.separator();
                        for (id, name) in recordsets {
                            if ui
                                .selectable_label(
                                    Some(id) == shown,
                                    egui::RichText::new(name).strong(),
                                )
                                .clicked()
                            {
                                pick = Some(id);
                            }
                        }
                    });
                }
                // The action bar (the #30 pattern): Close at the end.
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    row_rev(ui, |ui| {
                        if ui.button(s.msg_close()).clicked() {
                            close_btn = true;
                        }
                    });
                });
            });
        self.external_data_row = current;
        self.external_data_scroll_to = scroll_to;
        if let Some(id) = pick {
            self.external_data_rs = Some(id);
        }
        if let Some(id) = shown {
            // A cleared source is dropped, so the draft never outlives
            // its text.
            if !source.is_empty() {
                source.field_edited(&path_before);
                self.external_data_sources.insert(id, source);
            }
        }
        if open && !close_btn {
            self.external_data_note = note;
        } else {
            self.external_data_open = false;
        }
        if browse_now {
            // The picker carries the recordset this row names: the
            // pick lands on it, whichever recordset shows on return.
            if let Some(id) = shown {
                self.begin_dialog(PendingKind::DataSource(id));
            }
        }
        // The reader rides dc-data (no wasm32 build): the Refresh
        // row is native-only.
        #[cfg(not(target_arch = "wasm32"))]
        if refresh_now {
            if let Some(id) = self.external_data_rs {
                self.external_data_refresh(id);
            }
        }
    }

    /// Drop the External Data window's view of the outgoing document
    /// (#32 W2.8): the shown recordset, row and report were its data's,
    /// a refresh reading for it is moot, and the Data Selector imports
    /// into the open document. The SOURCES stay with the document —
    /// the swap site moves them (a stash) or drops them (a close).
    pub(super) fn reset_external_data_view(&mut self) {
        self.external_data_rs = None;
        self.external_data_row = None;
        self.external_data_scroll_to = None;
        self.external_data_note.clear();
        self.external_data_row_index = Default::default();
        self.data_selector = None;
        self.data_selector_sub = None;
        self.quick_import_progress = None;
        self.link_data = None;
        self.refresh_data = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.data_refresh = None;
            self.quick_import = None;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl App {
    /// The window's Refresh (#32 W2.8): re-read the recordset's named
    /// source and apply the W2.6 keyed-diff refresh — one undoable
    /// batch, the stored conflict mode governing (W2.7). Failures and
    /// the summary land in the window's note line and the status bar
    /// both.
    fn external_data_refresh(&mut self, recordset_id: i64) {
        let src = self
            .external_data_sources
            .get(&recordset_id)
            .cloned()
            .unwrap_or_default();
        self.start_data_refresh(vec![RefreshTarget {
            id: recordset_id,
            name: None,
            src,
        }]);
    }

    /// The Data tab's Refresh All (#32 W2.8): every recordset with a
    /// named source, one undoable batch each (the engine's per-batch
    /// contract — several recordsets are several undo steps). A
    /// recordset with no source named is skipped, never an error; a
    /// named source that fails reads in the report and the rest still
    /// run. The report lands in the External Data window's note and
    /// its first line in the status bar.
    pub(super) fn refresh_all_data(&mut self) {
        let s = crate::i18n::strs();
        let recordsets: Vec<(i64, String)> = self
            .ed()
            .and_then(|ed| ed.doc.data_parts.as_ref())
            .map(|parts| {
                parts
                    .recordsets
                    .iter()
                    .map(|rs| (rs.id, recordset_name(rs)))
                    .collect()
            })
            .unwrap_or_default();
        if recordsets.is_empty() {
            self.status = s.msg_data_no_recordsets();
            self.external_data_note = self.status.clone();
            return;
        }
        let targets = recordsets
            .into_iter()
            .map(|(id, name)| RefreshTarget {
                id,
                name: Some(name),
                src: self
                    .external_data_sources
                    .get(&id)
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect();
        self.start_data_refresh(targets);
    }

    /// Start one refresh flight over `targets`, in order. What needs
    /// no reading is settled here — a recordset with no source named
    /// is skipped, a source that cannot start reads as its recordset's
    /// failure — and the rest go to a worker: reading a source is I/O
    /// of unbounded latency (a big file, slow mounted storage), and it
    /// does not belong on the frame. One flight at a time: a Refresh
    /// asked for while one reads waits (the status says so).
    pub(super) fn start_data_refresh(&mut self, targets: Vec<RefreshTarget>) {
        let s = crate::i18n::strs();
        if self.data_refresh.is_some() {
            self.status = s.msg_data_refreshing();
            return;
        }
        // The window's own Refresh: one recordset, no name in its
        // report.
        let single = targets.len() == 1 && targets[0].name.is_none();
        // The snapshot contract again: nothing in the package names
        // the source, so the author has to — the note says what the
        // row is for.
        if single {
            if let Some(problem) = targets[0].src.problem() {
                self.status = problem.clone();
                self.external_data_note = problem;
                return;
            }
        }
        let mut skipped = 0;
        let mut failures: Vec<(String, String)> = Vec::new();
        let mut reading: Vec<RefreshTarget> = Vec::new();
        for t in targets {
            if t.src.is_empty() {
                skipped += 1;
                continue;
            }
            match t.src.problem() {
                Some(problem) => failures.push((t.name.clone().unwrap_or_default(), problem)),
                None => reading.push(t),
            }
        }
        let total = skipped + failures.len() as i64 + reading.len() as i64;
        if reading.is_empty() {
            let (status, note) = refresh_report(single, total, skipped, &reading, &[], &failures);
            self.status = status;
            self.external_data_note = note;
            return;
        }
        let reads: Vec<(PathBuf, Option<String>)> = reading
            .iter()
            .map(|t| (t.src.read_path(), t.src.table_arg().map(str::to_owned)))
            .collect();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let read: Vec<SourceRead> = reads
                .into_iter()
                .map(|(path, table)| {
                    dc::data::read_fresh_source(std::path::Path::new(&path), table.as_deref())
                })
                .collect();
            let _ = tx.send(read);
        });
        self.data_refresh = Some(RefreshFlight {
            version: self.version,
            all: (!single).then_some(total),
            targets: reading,
            skipped,
            failures,
            rx,
        });
        self.status = s.msg_data_refreshing();
        self.external_data_note = self.status.clone();
    }

    /// Poll the refresh flight (#32 W2.8). The reads that arrived are
    /// diffed and applied here, in order — each its own undoable
    /// batch — unless the document was edited while they were in the
    /// air: the diff is planned against the document as it stands,
    /// and a refresh of data the author has since changed underneath
    /// is not this refresh's to make, so the reads are dropped and
    /// the report asks for the refresh again.
    pub(super) fn poll_data_refresh(&mut self, ctx: &egui::Context) {
        let s = crate::i18n::strs();
        let Some(flight) = self.data_refresh.take() else {
            return;
        };
        let reads = match flight.rx.try_recv() {
            Ok(reads) => reads,
            Err(mpsc::TryRecvError::Empty) => {
                // Still reading: polled again next frame.
                self.data_refresh = Some(flight);
                ctx.request_repaint();
                return;
            }
            // The reader died: every target reads as failed.
            Err(mpsc::TryRecvError::Disconnected) => flight
                .targets
                .iter()
                .map(|_| Err(anyhow::anyhow!("the refresh worker died")))
                .collect(),
        };
        // A live text edit is a pending document change: it commits
        // first — the house rule for every operation that touches the
        // document — so no draft outlives the refresh to be committed
        // over what it wrote. A draft that HAD changed moves the
        // revision, and the read lands stale just below with the draft
        // kept; an unchanged draft is no edit, and the refresh lands.
        if self.text_edit.is_some() {
            self.end_text_edit(true);
        }
        if self.version != flight.version {
            let text = s.msg_data_refresh_stale();
            self.status = text.clone();
            self.external_data_note = text;
            return;
        }
        // Each recordset is diffed against the document as it stands —
        // after the ones before it applied, the order the CLI runs
        // them in — and applied at once: no two plans share a snapshot
        // (a shape bound to two recordsets reads the first refresh's
        // write). The plan is owned, so the editor borrow ends before
        // `apply` needs the App.
        let mut outcomes = Vec::with_capacity(flight.targets.len());
        for (t, read) in flight.targets.iter().zip(reads) {
            let planned = self
                .ed()
                .map(|ed| &ed.doc)
                .ok_or_else(|| anyhow::anyhow!("no document open"))
                .and_then(|doc| {
                    read.and_then(|(fresh, stamp)| {
                        dc_core::datalink::refresh(doc, t.id, &fresh, &stamp, None)
                    })
                });
            match planned {
                Ok(plan) => {
                    let counts = [
                        plan.updated.len(),
                        plan.added.len(),
                        plan.removed.len(),
                        plan.conflicts.len(),
                    ];
                    // The batch always applies — even a zero diff
                    // stamps `TimeRefreshed`, the refresh's own meaning
                    // (the engine's contract, the same one the CLI
                    // rides). A refusal at the engine's apply gate is
                    // its recordset's failure, in the gate's words.
                    if self.apply(plan.cmd) {
                        outcomes.push(RefreshOutcome::Applied(counts));
                    } else {
                        outcomes.push(RefreshOutcome::Failed(std::mem::take(&mut self.status)));
                    }
                }
                Err(e) => outcomes.push(RefreshOutcome::Failed(format!("{e:#}"))),
            }
        }
        let (status, note) = refresh_report(
            flight.all.is_none(),
            flight.all.unwrap_or(1),
            flight.skipped,
            &flight.targets,
            &outcomes,
            &flight.failures,
        );
        self.status = status;
        self.external_data_note = note;
    }
}

/// One recordset whose named source a refresh reads.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct RefreshTarget {
    pub(super) id: i64,
    /// The recordset's name — Refresh All's report names it; the
    /// window's own Refresh does not.
    pub(super) name: Option<String>,
    pub(super) src: DataSource,
}

/// #32 W2.8: one in-flight data refresh. The WORKER reads the named
/// sources — I/O of unbounded latency (a big file, slow mounted
/// storage); the diff and its undoable batches land on the frame the
/// reads arrive. (The plan itself cannot make that trip: a `Macro` is
/// a bag of `Box<dyn Command>`, not `Send`.)
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct RefreshFlight {
    /// The document's edit revision when the reads began.
    version: u64,
    /// `Some(total)` for Refresh All over `total` recordsets; `None`
    /// for the window's own Refresh.
    all: Option<i64>,
    /// The recordsets being read, in order.
    targets: Vec<RefreshTarget>,
    /// Refresh All's recordsets with no source named.
    skipped: i64,
    /// Sources that could not start: (recordset name, the problem).
    failures: Vec<(String, String)>,
    rx: mpsc::Receiver<Vec<SourceRead>>,
}

/// The worker's result, one entry per read target in its order: the
/// fresh source and its stamp, or the read's failure.
#[cfg(not(target_arch = "wasm32"))]
type SourceRead = anyhow::Result<(dc_core::datalink::FreshSource, String)>;

/// One read recordset's refresh outcome.
#[cfg(not(target_arch = "wasm32"))]
enum RefreshOutcome {
    /// The batch applied: (updated, added, removed, conflicts).
    Applied([usize; 4]),
    Failed(String),
}

/// The refresh report: the window's own Refresh states its one
/// recordset's diff or failure; Refresh All counts what ran against
/// the recordsets, names what it skipped, then each failure. The
/// status bar takes the first line, the window's note all of them.
#[cfg(not(target_arch = "wasm32"))]
fn refresh_report(
    single: bool,
    total: i64,
    skipped: i64,
    targets: &[RefreshTarget],
    outcomes: &[RefreshOutcome],
    failures: &[(String, String)],
) -> (String, String) {
    let s = crate::i18n::strs();
    if single {
        let text = match &outcomes[0] {
            RefreshOutcome::Applied([updated, added, removed, conflicts]) => s
                .msg_data_refreshed_summary(
                    *updated as i64,
                    *added as i64,
                    *removed as i64,
                    *conflicts as i64,
                ),
            RefreshOutcome::Failed(e) => s.msg_data_refresh_failed_e(e.clone()),
        };
        return (text.clone(), text);
    }
    let mut lines: Vec<String> = Vec::new();
    let done = outcomes
        .iter()
        .filter(|o| matches!(o, RefreshOutcome::Applied(_)))
        .count() as i64;
    if done == 0
        && failures.is_empty()
        && !outcomes
            .iter()
            .any(|o| matches!(o, RefreshOutcome::Failed(_)))
    {
        lines.push(s.msg_data_refresh_all_no_sources());
    } else {
        lines.push(s.msg_data_refresh_all_done(done, total));
        if skipped > 0 {
            lines.push(s.msg_data_refresh_all_skipped(skipped));
        }
        for (name, e) in failures {
            lines.push(s.msg_data_refresh_all_failed(name, e.clone()));
        }
        for (t, outcome) in targets.iter().zip(outcomes) {
            if let RefreshOutcome::Failed(e) = outcome {
                lines.push(
                    s.msg_data_refresh_all_failed(t.name.as_deref().unwrap_or_default(), e.clone()),
                );
            }
        }
    }
    (lines[0].clone(), lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_ids(rows: &[i64]) -> Vec<GridRow> {
        rows.iter()
            .map(|id| GridRow { row_id: *id, at: 0 })
            .collect()
    }

    /// The nav bar's contract: every step clamps to the grid's ends,
    /// an unset current row reads as the first, and an empty grid has
    /// no current row.
    #[test]
    fn stepped_row_walks_and_clamps() {
        let rows = row_ids(&[1, 2, 3]);
        assert_eq!(stepped_row(&rows, None, Nav::Next), Some(2));
        assert_eq!(stepped_row(&rows, None, Nav::Prev), Some(1));
        assert_eq!(stepped_row(&rows, Some(3), Nav::Next), Some(3));
        assert_eq!(stepped_row(&rows, Some(1), Nav::Prev), Some(1));
        assert_eq!(stepped_row(&rows, Some(2), Nav::First), Some(1));
        assert_eq!(stepped_row(&rows, Some(2), Nav::Last), Some(3));
        // A current row the grid no longer lists reads as the first.
        assert_eq!(stepped_row(&rows, Some(9), Nav::Next), Some(2));
        assert_eq!(stepped_row(&[], Some(1), Nav::Last), None);
    }

    /// The gutter's mark: a flagged binding wins over the current
    /// row's chevron, which points in from the reading start.
    #[test]
    fn gutter_mark_prefers_the_conflict_flag() {
        assert_eq!(flagged_mark(true, true, false), "!");
        assert_eq!(flagged_mark(false, true, false), "›");
        assert_eq!(flagged_mark(false, true, true), "‹");
        assert_eq!(flagged_mark(false, false, false), "");
    }

    /// The row index outlives the frame (CodeRabbit round 4): a
    /// table-sized scan belongs to an edit, not to a repaint. The
    /// same revision does not rescan the cache; a moved revision,
    /// another recordset, or a changed row count rebuilds it.
    #[test]
    fn row_index_rebuilds_only_when_its_key_moves() {
        use vsdx::model::{AdoCache, CacheRow, DataParts, DataRecordSet};
        let row = |id: &str| CacheRow {
            attrs: vec![("c0".into(), id.into())],
        };
        let cache = |part: &str, ids: &[&str]| AdoCache {
            part: part.into(),
            rows: ids.iter().map(|id| row(id)).collect(),
            ..Default::default()
        };
        let recordset = |id: i64, part: &str| DataRecordSet {
            id,
            cache_part: Some(part.into()),
            ..Default::default()
        };
        const ONE: &str = "/visio/data/data1.xml";
        const TWO: &str = "/visio/data/data2.xml";
        let mut parts = DataParts {
            recordsets: vec![recordset(1, ONE), recordset(2, TWO)],
            caches: vec![cache(ONE, &["100", "200"]), cache(TWO, &["900"])],
            ..Default::default()
        };
        let mut index = RowIndex::default();
        // The grid's RowIDs in table order, and `asked`'s place in
        // them (None where the recordset does not list it).
        let mut ids = |parts: &DataParts, rs: i64, v: u64, asked: i64| {
            let grid = grid_data(parts, rs, v, &mut index);
            let ids = grid.rows.iter().map(|r| r.row_id).collect::<Vec<_>>();
            (ids, grid.place(asked))
        };

        assert_eq!(ids(&parts, 1, 7, 100), (vec![100, 200], Some(0)));
        // The same revision resolves WITHOUT a rescan: a cache edited
        // under it is not what the app does (every edit moves the
        // revision) — it shows the kept index still standing.
        parts.caches[0].rows[0] = row("300");
        assert_eq!(
            ids(&parts, 1, 7, 100),
            (vec![100, 200], Some(0)),
            "no rescan on the same revision"
        );
        // The revision moves: rebuilt against the cache as it is now,
        // the lookup with it.
        assert_eq!(ids(&parts, 1, 8, 300), (vec![300, 200], Some(0)));
        assert_eq!(ids(&parts, 1, 8, 200), (vec![300, 200], Some(1)));
        assert_eq!(
            ids(&parts, 1, 8, 100),
            (vec![300, 200], None),
            "the replaced RowID is gone"
        );
        assert_eq!(ids(&parts, 1, 8, 999), (vec![300, 200], None));
        // Another recordset is its own index, same revision.
        assert_eq!(ids(&parts, 2, 8, 900), (vec![900], Some(0)));
        assert_eq!(ids(&parts, 1, 8, 300), (vec![300, 200], Some(0)));
        // A changed row count rebuilds even on an unchanged revision.
        parts.caches[0].rows.push(row("400"));
        assert_eq!(ids(&parts, 1, 8, 400), (vec![300, 200, 400], Some(2)));
    }

    /// The table argument follows the source's KIND (PR #611 review):
    /// a table named for a SQLite source is read for that source and
    /// for no other — one that stays in the field after the source
    /// changes to a CSV or JSON file never reaches the reader, which
    /// refuses it for those. A workbook takes its worksheet the same
    /// way (#605 W3.1) — optionally, a one-visible-sheet workbook
    /// being its own answer — and the ask shows for the kinds that
    /// take one, labeled by kind.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_table_argument_follows_the_source_kind() {
        let sqlite = DataSource::typed("/tmp/steps.db", " steps ");
        assert_eq!(sqlite.table_arg(), Some("steps"));
        assert_eq!(DataSource::typed("/tmp/steps.db", "").table_arg(), None);
        assert_eq!(DataSource::typed("/tmp/steps.db", "  ").table_arg(), None);
        // A workbook's worksheet rides the same argument — as its own
        // text: a sheet named " Data " is not the sheet "Data", and
        // the field passes through untouched (blank still means
        // unnamed).
        let book = DataSource::typed("/tmp/steps.xlsx", " Data ");
        assert_eq!(book.table_arg(), Some(" Data "));
        assert_eq!(
            DataSource::typed("/tmp/steps.xlsx", "Data").table_arg(),
            Some("Data"),
            "the two spellings ask for different sheets"
        );
        assert!(book.asks_table());
        // An unnamed workbook asks nothing — the one-visible-sheet
        // default is the reader's, and no problem is reported.
        let bare = DataSource::typed("/tmp/steps.xlsx", "");
        assert_eq!(bare.table_arg(), None);
        assert_eq!(DataSource::typed("/tmp/steps.xlsx", "  ").table_arg(), None);
        assert!(bare.asks_table());
        assert!(bare.problem().is_none());
        // The same table, a source that takes none.
        for other in ["/tmp/steps.csv", "/tmp/steps.json"] {
            let src = DataSource::typed(other, "steps");
            assert_eq!(src.table_arg(), None, "{other}");
            assert!(!src.asks_table(), "{other}");
        }
        assert_eq!(
            DataSource::typed("/tmp/STEPS.DB", "steps").table_arg(),
            Some("steps"),
            "the kind ignores case"
        );
        assert!(
            DataSource::typed("/tmp/STEPS.XLSX", "").is_workbook(),
            "the kind ignores case"
        );
    }

    /// A refresh in the air belongs to the document it was started on
    /// (CodeRabbit round 4). Every document swap — a Window-menu
    /// activation, a close, a New — resets the window's
    /// document-scoped state, the flight with it: dropped, never
    /// handed to the next document's same-numbered recordset. The
    /// worker's sender is still live here, so the reads have not
    /// arrived when each swap lands.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_document_swap_drops_the_in_flight_refresh() {
        let in_flight = |app: &mut super::super::App| {
            // A read in the air for the active document's recordset 7.
            let (tx, rx) = std::sync::mpsc::channel();
            app.data_refresh = Some(RefreshFlight {
                version: app.version,
                all: None,
                targets: vec![RefreshTarget {
                    id: 7,
                    name: None,
                    src: DataSource::typed("/tmp/one.csv", ""),
                }],
                skipped: 0,
                failures: Vec::new(),
                rx,
            });
            tx
        };
        let mut app = super::super::App::with_doc_opt(None);
        app.do_new();
        app.path = std::path::PathBuf::from("/tmp/first.vsdx");
        app.stash_active_doc();
        app.do_new();
        app.path = std::path::PathBuf::from("/tmp/second.vsdx");
        let ctx = egui::Context::default();

        // A Window-menu activation.
        let tx = in_flight(&mut app);
        assert!(app.data_refresh.is_some());
        app.activate_doc(0);
        assert_eq!(app.path, std::path::PathBuf::from("/tmp/first.vsdx"));
        assert!(
            app.data_refresh.is_none(),
            "the activation dropped the flight"
        );
        assert!(
            tx.send(Vec::new()).is_err(),
            "nothing is left to land the reads on"
        );

        // A close: the other document is promoted, without the flight.
        let tx = in_flight(&mut app);
        app.close_doc();
        assert_eq!(app.path, std::path::PathBuf::from("/tmp/second.vsdx"));
        assert!(app.data_refresh.is_none(), "the close dropped the flight");
        assert!(tx.send(Vec::new()).is_err());

        // A New document (a clean document lands without a prompt).
        let tx = in_flight(&mut app);
        app.do_new();
        assert!(app.data_refresh.is_none(), "New dropped the flight");
        assert!(tx.send(Vec::new()).is_err());
        // And with no flight, the poll is a no-op.
        let version = app.version;
        app.poll_data_refresh(&ctx);
        assert_eq!(app.version, version);
    }
}
