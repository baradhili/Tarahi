//! The Data Selector (#32 W2.8): Visio's two import fronts on the Data
//! tab — Quick Import's single page and the Custom Import wizard —
//! with Quick Import's processing dialog.
//!
//! Quick Import is WIRED (#604 W2.9a): the page runs over today's
//! sources (CSV, JSON, SQLite, and — #605 W3.1 — Excel workbooks,
//! the tier-1 reader), and Done embeds
//! the recordset into the open package as one undoable batch through
//! the W2.2 authoring path, on the flight discipline the refresh
//! taught (#32 W2.8: the read is I/O of unbounded latency and never
//! blocks a frame; the batch lands only if the document still stands
//! where the flight left it). Its processing dialog ticks the two
//! engine-backed stages — identifying, importing — and leaves the
//! linking and data-graphics stages unticked: their engines are
//! #134's and #116's, and an unticked stage says so more honestly
//! than a tick nothing earned.
//!
//! The wizard stays BUILT, NOT WIRED, per the owner's ruling on the
//! reference screenshots (#32, "images for w2.8"): build everything
//! pictured, leave disabled whatever has nothing behind it. Nothing
//! does yet — Excel workbooks are the tier-2 exchange's (#605) and
//! the other sources the graph/SQL engine's (#606) — so the ribbon's
//! Custom Import entry is disabled, every control that would read a
//! workbook or run the wizard's import is disabled, and only what
//! needs no engine is live: choosing a source kind, the heading
//! toggle and the key mode (plain dialog state), Back, Cancel, the ✕,
//! and the two sub-dialogs.
//!
//! The pages follow the reference's six wizard pages, its two
//! sub-dialogs and the processing dialog's four ticks. The wizard's
//! orange banner artwork is Microsoft's and is not reproduced
//! (the cleanroom policy). Chrome rides the Options dialog's idiom
//! (#396): an in-frame title bar with a disabled Help (?), and a
//! footer with the actions at the trailing edge.

use super::external_data::DataSource;
use super::*;

/// The wizard's first page — its source kinds, in the reference's
/// order (the rule sits above the last).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceKind {
    Excel,
    Access,
    SharePointList,
    SqlServer,
    OtherOledbOdbc,
    PreviousConnection,
}

impl SourceKind {
    const ALL: [SourceKind; 6] = [
        SourceKind::Excel,
        SourceKind::Access,
        SourceKind::SharePointList,
        SourceKind::SqlServer,
        SourceKind::OtherOledbOdbc,
        SourceKind::PreviousConnection,
    ];

    /// Whether an import engine stands behind the kind. None yet —
    /// the wizard's Next past the first page waits on it.
    fn backed(self) -> bool {
        false
    }

    fn label(self) -> String {
        let s = crate::i18n::strs();
        match self {
            SourceKind::Excel => s.msg_ds_source_excel(),
            SourceKind::Access => s.msg_ds_source_access(),
            SourceKind::SharePointList => s.msg_ds_source_sharepoint(),
            SourceKind::SqlServer => s.msg_ds_source_sqlserver(),
            SourceKind::OtherOledbOdbc => s.msg_ds_source_oledb(),
            SourceKind::PreviousConnection => s.msg_ds_source_previous(),
        }
    }
}

/// The Custom Import wizard's pages, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WizardPage {
    /// "What data do you want to use?" — the source kinds.
    SourceKind,
    /// "Connect to Microsoft Excel Workbook" — which workbook.
    Workbook,
    /// The worksheet or range.
    Worksheet,
    /// "Connect to data" — the columns and rows to include.
    ColumnsRows,
    /// "Configure Refresh Unique Identifier".
    UniqueId,
    /// The success page.
    Finished,
}

impl WizardPage {
    /// The page Back reaches (`None` on the first).
    fn back(self) -> Option<Self> {
        match self {
            WizardPage::SourceKind => None,
            WizardPage::Workbook => Some(WizardPage::SourceKind),
            WizardPage::Worksheet => Some(WizardPage::Workbook),
            WizardPage::ColumnsRows => Some(WizardPage::Worksheet),
            WizardPage::UniqueId => Some(WizardPage::ColumnsRows),
            WizardPage::Finished => Some(WizardPage::UniqueId),
        }
    }

    /// The page Next reaches — `None` wherever the next page is built
    /// from what only an import engine could read (a workbook's
    /// sheets, its columns), or where Next would run the import.
    fn next(self) -> Option<Self> {
        match self {
            WizardPage::ColumnsRows => Some(WizardPage::UniqueId),
            _ => None,
        }
    }
}

/// One wizard move the footer asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WizardMove {
    Back,
    Next,
    Finish,
}

/// The Data Selector's two sub-dialogs ("Connect to data" page).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubDialog {
    SelectColumns,
    FilterRows,
}

/// Which Data Selector surface is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DataSelector {
    QuickImport,
    Wizard(WizardPage),
}

/// The wizard's dialog state — what the author chose on its pages.
/// The wizard half is plain dialog state its pages bind to; the
/// `import` half is Quick Import's live source (the External Data
/// window's own `DataSource`, picked or typed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DataSelectorModel {
    /// The chosen source kind (the reference opens with Excel).
    pub source: Option<SourceKind>,
    pub workbook: String,
    pub worksheet: String,
    pub first_row_headings: bool,
    /// The key mode: `false` = named columns, `true` = the row order.
    pub key_by_row_order: bool,
    /// Quick Import's source (#604 W2.9a): the file (and SQLite
    /// table) the import reads.
    pub import: DataSource,
}

impl Default for DataSelectorModel {
    fn default() -> Self {
        DataSelectorModel {
            source: Some(SourceKind::Excel),
            workbook: String::new(),
            worksheet: String::new(),
            first_row_headings: true,
            key_by_row_order: false,
            import: DataSource::default(),
        }
    }
}

/// The wizard footer's button states for a page: (Back, Next, Finish).
///
/// The reference lights (Back, Next, Finish) per page as `p1 (F,T,F),
/// p2 (T,F,F), p3 (T,T,F), p4 (T,T,T), p5 (T,T,T), p6 (T,F,T)`. Back
/// and Finish-on-the-last-page are navigation and match it. Every
/// Next or Finish that would read a workbook or run the import is
/// OFF until an engine stands behind the wizard; only the one Next
/// that is pure navigation (columns → unique id) stays lit.
pub(crate) fn wizard_buttons(page: WizardPage, m: &DataSelectorModel) -> (bool, bool, bool) {
    match page {
        WizardPage::SourceKind => (false, m.source.is_some_and(SourceKind::backed), false),
        WizardPage::Workbook => (true, false, false),
        WizardPage::Worksheet => (true, false, false),
        WizardPage::ColumnsRows => (true, true, false),
        WizardPage::UniqueId => (true, false, false),
        WizardPage::Finished => (true, false, true),
    }
}

/// What one frame asks of the app.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Actions {
    /// Cancel, the ✕, Done, or Esc — close the surface.
    pub(super) close: bool,
    went: Option<WizardMove>,
    open_sub: Option<SubDialog>,
    /// Quick Import's Browse… — open the native source picker.
    pub(super) browse: bool,
    /// Quick Import's Done — run the import on the model's source.
    pub(super) import: bool,
}

/// The direction that pins a footer's or title bar's trailing group
/// (`row_rev`'s flip, for a scope nested in a `row`).
pub(super) fn end_dir() -> egui::Layout {
    if crate::i18n::rtl() {
        egui::Layout::left_to_right(egui::Align::Center)
    } else {
        egui::Layout::right_to_left(egui::Align::Center)
    }
}

/// A footer/title-bar button: its face is its accessible name, and a
/// disabled one cannot fire.
pub(super) fn action_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let r = ui.add_enabled(enabled, egui::Button::new(label));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    r.clicked()
}

/// The Help (?) button — DISABLED: no help mechanism ships yet (the
/// #396 rule — a control without a mechanism is disabled, not
/// hidden); the Options dialog's title-bar idiom.
fn help_button(ui: &mut egui::Ui) {
    let help_tip = crate::i18n::strs().msg_help_about();
    let r = ui.add_enabled(
        false,
        egui::Button::new(egui::RichText::new("").size(12.0)).min_size(egui::vec2(22.0, 22.0)),
    );
    let help_rect = r.rect;
    // The painted glyph carries no text of its own — the accessible
    // name is the command's (#252's icon-only rule).
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, false, &help_tip));
    r.on_disabled_hover_text(help_tip);
    crate::ribbon::Icon::Help.paint(ui, help_rect, false);
}

/// The in-frame title bar (the Options dialog's): the title at the
/// leading edge; at the trailing edge the ✕ (it closes like Cancel),
/// with the Help (?) before it where the reference carries it there
/// (`help`).
pub(super) fn title_bar(ui: &mut egui::Ui, title: &str, help: bool, on: &mut Actions) {
    crate::app::row(ui, |ui| {
        ui.strong(title);
        ui.with_layout(end_dir(), |ui| {
            if action_button(ui, &crate::i18n::strs().msg_close(), true) {
                on.close = true;
            }
            if help {
                help_button(ui);
            }
        });
    });
}

/// The reference's heading band: the page's bold title (and its
/// indented subtitle where it has one) on its own band, a rule below.
pub(super) fn heading_band(ui: &mut egui::Ui, heading: &str, sub: Option<&str>) {
    let h = if sub.is_some() { 60.0 } else { 46.0 };
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 0, ui.visuals().extreme_bg_color);
    let mut band = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(12.0, 0.0)))
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    band.add_space(6.0);
    band.label(egui::RichText::new(heading).strong());
    if let Some(sub) = sub {
        band.label(sub);
    }
    ui.separator();
}

/// The reference's combo field — here a disabled read-only face. The
/// stock ComboBox's arrow glyph is missing from the pinned font set
/// (the #30 List-field note), so the face is a button-style field
/// with a "›".
fn disabled_combo(ui: &mut egui::Ui, text: &str, name: &str) {
    let face = format!("{text}  ›");
    let r = ui.add_enabled(
        false,
        egui::Button::new(&face).min_size(egui::vec2(ui.available_width(), 24.0)),
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, false, name));
}

/// A boxed list on a bordered white ground — the reference's list
/// boxes. `items` are its lines (empty where only an engine could
/// fill it).
fn framed_list(ui: &mut egui::Ui, items: &[String], height: f32) {
    let line = ui.visuals().widgets.noninteractive.bg_stroke;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, 0, ui.visuals().extreme_bg_color);
    ui.painter()
        .rect_stroke(rect.shrink(0.5), 0, line, egui::StrokeKind::Inside);
    let mut list = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(6.0, 3.0)))
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    for item in items {
        list.label(item);
    }
}

/// A radio row whose text wraps — `ui.radio_value` never wraps, and
/// the reference's rows run to two lines.
fn radio_wrap<T: PartialEq>(ui: &mut egui::Ui, current: &mut T, alternative: T, text: &str) {
    let mut clicked = false;
    let selected = *current == alternative;
    ui.horizontal(|ui| {
        // The circle's face is empty — the row's text is its name
        // (#252's icon-only rule, read by screen readers and kittest).
        let r = ui.radio(selected, "");
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, text));
        clicked |= r.clicked();
        clicked |= ui
            .add(egui::Label::new(text).wrap().sense(egui::Sense::click()))
            .clicked();
    });
    if clicked {
        *current = alternative;
    }
}

/// Quick Import's page and the wizard's workbook page share the
/// question; the wizard's body stays the built-not-wired one — the
/// disabled combo and Browse…, no workbook reader behind them (#605).
fn workbook_question(ui: &mut egui::Ui) {
    let s = crate::i18n::strs();
    ui.add_space(24.0);
    ui.label(s.msg_ds_what_workbook());
    ui.add_space(4.0);
    disabled_combo(ui, &s.msg_ds_select_workbook(), &s.msg_ds_select_workbook());
    ui.add_space(4.0);
    crate::app::row_rev(ui, |ui| {
        // No workbook reader behind it yet (#605).
        action_button(ui, &s.msg_browse(), false);
    });
    ui.add_space(24.0);
    ui.label(s.msg_ds_sharepoint_note());
    ui.add_space(24.0);
}

/// Quick Import's body (#604 W2.9a): the reference's question over a
/// LIVE source field — the External Data window's own row idiom
/// (typed or picked through Browse…, a SQLite source asked its
/// table, a workbook its worksheet — #605 W3.1) — restricted to
/// today's sources: CSV, JSON, SQLite, Excel. The
/// reference's combo face is a text field here for the same reason
/// the window's Source row is one: functional combos are #452's.
/// Native only: the reader rides dc-data (#511), and on the web build
/// the page is unreachable (its ribbon entry is disabled there).
#[cfg(not(target_arch = "wasm32"))]
fn quick_import_body(ui: &mut egui::Ui, m: &mut DataSelectorModel, on: &mut Actions) {
    let s = crate::i18n::strs();
    ui.add_space(24.0);
    let question = s.msg_ds_what_workbook();
    ui.label(question.as_str());
    ui.add_space(4.0);
    let shown_before = m.import.path.clone();
    let edit = ui.add(
        egui::TextEdit::singleline(&mut m.import.path)
            .desired_width(ui.available_width().max(80.0))
            .hint_text(s.msg_quick_import_hint()),
    );
    edit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, question.as_str()));
    m.import.field_edited(&shown_before);
    ui.add_space(4.0);
    crate::app::row_rev(ui, |ui| {
        if action_button(ui, &s.msg_browse(), true) {
            on.browse = true;
        }
    });
    if m.import.asks_table() {
        ui.add_space(4.0);
        crate::app::row(ui, |ui| {
            let label = m.import.table_label();
            ui.label(label.as_str());
            let edit = ui.add(egui::TextEdit::singleline(&mut m.import.table).desired_width(160.0));
            edit.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, label.as_str())
            });
        });
    }
    ui.add_space(24.0);
    ui.label(s.msg_ds_sharepoint_note());
    ui.add_space(24.0);
}

/// One wizard page's heading and body.
fn wizard_page(ui: &mut egui::Ui, page: WizardPage, m: &mut DataSelectorModel, on: &mut Actions) {
    let s = crate::i18n::strs();
    ui.set_min_height(250.0);
    match page {
        WizardPage::SourceKind => {
            // The reference's banner column is Microsoft artwork and
            // is not reproduced (the cleanroom policy).
            ui.add_space(24.0);
            ui.label(s.msg_ds_what_data());
            ui.add_space(10.0);
            for (i, kind) in SourceKind::ALL.into_iter().enumerate() {
                if i + 1 == SourceKind::ALL.len() {
                    ui.separator();
                }
                radio_wrap(ui, &mut m.source, Some(kind), &kind.label());
            }
        }
        WizardPage::Workbook => {
            heading_band(ui, &s.msg_ds_connect_excel(), None);
            workbook_question(ui);
        }
        WizardPage::Worksheet => {
            heading_band(ui, &s.msg_ds_connect_excel(), None);
            ui.add_space(24.0);
            ui.label(s.msg_ds_what_worksheet());
            ui.add_space(4.0);
            disabled_combo(ui, &s.msg_ds_select_workbook(), &s.msg_ds_select_workbook());
            ui.add_space(8.0);
            // A range needs the workbook's sheets — no reader yet.
            action_button(ui, &s.msg_ds_select_custom_range(), false);
            ui.add_space(12.0);
            ui.checkbox(&mut m.first_row_headings, s.msg_ds_first_row_headings());
        }
        WizardPage::ColumnsRows => {
            heading_band(
                ui,
                &s.msg_ds_connect_data(),
                Some(&s.msg_ds_select_columns_rows()),
            );
            ui.add_space(18.0);
            // The reference's two panes side by side. Real columns,
            // each half the width — a `vertical` inside a horizontal
            // row would report the parent's whole width for its list.
            // #257: mirrored — the panes swap, columns at the reading
            // start.
            let mut panes = [
                (
                    s.msg_ds_columns_include(),
                    s.msg_ds_all_columns(),
                    s.msg_ds_select_columns(),
                    SubDialog::SelectColumns,
                ),
                (
                    s.msg_ds_rows_include(),
                    s.msg_ds_all_data(),
                    s.msg_ds_select_rows(),
                    SubDialog::FilterRows,
                ),
            ];
            if crate::i18n::rtl() {
                panes.reverse();
            }
            ui.columns(2, |cols: &mut [egui::Ui]| {
                for (col, (title, placeholder, opener, sub)) in cols.iter_mut().zip(panes) {
                    col.label(title);
                    // The lists stay at their "(All …)" defaults: a
                    // column list comes from the workbook.
                    framed_list(col, &[placeholder], 150.0);
                    if col
                        .add_sized([col.available_width(), 24.0], egui::Button::new(opener))
                        .clicked()
                    {
                        on.open_sub = Some(sub);
                    }
                }
            });
        }
        WizardPage::UniqueId => {
            heading_band(ui, &s.msg_ds_unique_id_title(), None);
            ui.add_space(18.0);
            ui.label(s.msg_ds_unique_id_intro());
            ui.add_space(8.0);
            ui.label(s.msg_ds_identify_changes());
            // The column checklist under the first mode comes from
            // the workbook — empty until a reader lands.
            let mut by_order = m.key_by_row_order;
            radio_wrap(ui, &mut by_order, false, &s.msg_ds_identified_by());
            ui.indent("ds-key-columns", |ui| {
                framed_list(ui, &[], 90.0);
            });
            ui.add_space(8.0);
            radio_wrap(ui, &mut by_order, true, &s.msg_ds_no_unique_id());
            m.key_by_row_order = by_order;
        }
        WizardPage::Finished => {
            ui.add_space(24.0);
            ui.label(s.msg_ds_success());
            ui.add_space(6.0);
            ui.label(s.msg_ds_click_finish());
        }
    }
}

/// The Data Selector footer: Help (?) at the reading start, the
/// actions at the trailing edge (emitted end-to-start — Finish, Next,
/// Back, Cancel; Done, Cancel for Quick Import).
fn selector_footer(
    ui: &mut egui::Ui,
    surface: DataSelector,
    m: &DataSelectorModel,
    on: &mut Actions,
) {
    let s = crate::i18n::strs();
    ui.add_space(10.0);
    ui.separator();
    crate::app::row(ui, |ui| {
        help_button(ui);
        ui.with_layout(end_dir(), |ui| {
            match surface {
                DataSelector::QuickImport => {
                    // Done runs the import on the model's source —
                    // ready when the source resolves (a SQLite source
                    // names its table). On the web build the page is
                    // unreachable and Done stays off (#511).
                    #[cfg(not(target_arch = "wasm32"))]
                    let ready = m.import.problem().is_none();
                    #[cfg(target_arch = "wasm32")]
                    let ready = false;
                    if action_button(ui, &s.msg_ds_done(), ready) {
                        on.import = true;
                    }
                    if action_button(ui, &s.msg_cancel(), true) {
                        on.close = true;
                    }
                }
                DataSelector::Wizard(page) => {
                    let (back, next, finish) = wizard_buttons(page, m);
                    if action_button(ui, &s.msg_ds_finish(), finish) {
                        on.went = Some(WizardMove::Finish);
                    }
                    if action_button(ui, &s.msg_ds_next(), next) {
                        on.went = Some(WizardMove::Next);
                    }
                    if action_button(ui, &s.msg_ds_back(), back) {
                        on.went = Some(WizardMove::Back);
                    }
                    if action_button(ui, &s.msg_cancel(), true) {
                        on.close = true;
                    }
                }
            }
        });
    });
}

impl App {
    /// The Data Selector surfaces, topmost first. Escape never
    /// arrives here: while a surface is up, `handle_shortcuts` takes
    /// the key (`close_front_data_selector`) before the frame's
    /// windows and consumes the press.
    pub(super) fn data_selector_windows(&mut self, ctx: &egui::Context) {
        if let Some(sub) = self.data_selector_sub {
            self.data_selector_sub_window(ctx, sub);
        }
        if self.quick_import_progress.is_some() {
            self.quick_import_progress_window(ctx);
        }
        if let Some(surface) = self.data_selector {
            self.data_selector_window(ctx, surface);
        }
    }

    /// Esc on the Data Selector closes its frontmost surface — a
    /// sub-dialog, the processing dialog, then the page — frontmost
    /// first, each press one surface. While the selector is up this
    /// is the ONE thing `handle_shortcuts` does — the surfaces are
    /// modals of the Options tier (#304), so no application or
    /// document shortcut fires behind them — and the press is the
    /// selector's alone: consumed for everything behind its modal (a
    /// dialog, About, the in-place text editor, the tool shortcuts).
    /// (`close_front_dialog` keeps the selector first in its list for
    /// the sweep that closes every dialog, as a slideshow starts.)
    /// Under a document confirmation or the
    /// repair report the selector yields the key — modals of the same
    /// layer, drawn later in the frame, they sit on top and handle
    /// their own. (About and Help are ordinary windows — the Middle
    /// layer, under this modal.)
    pub(super) fn close_front_data_selector(&mut self) -> bool {
        if self.escape_taken_above_data_selector() {
            return false;
        }
        if self.data_selector_sub.take().is_some() {
            return true;
        }
        if self.quick_import_progress.take().is_some() {
            return true;
        }
        if self.link_data.take().is_some() {
            return true;
        }
        if self.refresh_data.take().is_some() {
            return true;
        }
        if self.data_selector.take().is_some() {
            // Esc is Cancel (the reference's): the page's draft — the
            // wizard's choices — goes with the page, as it does on
            // Cancel and the ✕. A sub-dialog or the processing dialog
            // closing alone leaves the page, and its draft, standing.
            self.data_selector_model = Default::default();
            return true;
        }
        false
    }

    /// Whether any Data Selector-tier surface is up — the selector's
    /// own, or the tier's later siblings (#604's link dialog and
    /// refresh chooser).
    pub(super) fn data_selector_is_open(&self) -> bool {
        self.data_selector.is_some()
            || self.quick_import_progress.is_some()
            || self.link_data.is_some()
            || self.refresh_data.is_some()
    }

    /// Whether a modal painted above the Data Selector takes Escape:
    /// the document confirmations (close, new) and the repair report.
    pub(super) fn escape_taken_above_data_selector(&self) -> bool {
        self.confirm_close.is_some() || self.confirm_new || self.repair_report.is_some()
    }

    /// Quick Import's page or a Custom Import wizard page, on the
    /// shared "Data Selector" modal.
    fn data_selector_window(&mut self, ctx: &egui::Context, surface: DataSelector) {
        let s = crate::i18n::strs();
        let mut model = std::mem::take(&mut self.data_selector_model);
        let mut on = Actions::default();
        egui::Modal::new(egui::Id::unique("dc-data-selector")).show(ctx, |ui| {
            ui.set_min_width(560.0);
            ui.with_layout(dialog_dir(), |ui| {
                // The reference carries Help in the footer on every
                // Data Selector page.
                title_bar(ui, &s.msg_ds_title(), false, &mut on);
                ui.add_space(6.0);
                match surface {
                    DataSelector::QuickImport => {
                        heading_band(ui, &s.msg_ds_connect_excel(), None);
                        #[cfg(not(target_arch = "wasm32"))]
                        quick_import_body(ui, &mut model, &mut on);
                        // The web build keeps the built-not-wired page
                        // (#511): nothing can reach it but the seam.
                        #[cfg(target_arch = "wasm32")]
                        workbook_question(ui);
                    }
                    DataSelector::Wizard(page) => wizard_page(ui, page, &mut model, &mut on),
                }
                selector_footer(ui, surface, &model, &mut on);
            });
        });
        // (Esc is Cancel — the reference's — and arrives through
        // `close_front_data_selector`, before this frame's windows.)
        // Done starts the import (which closes the page itself, or
        // refuses and leaves it up with the reason in the status
        // bar) — handled before the close, which would reset the
        // draft the import reads. Native only: the runner lives in
        // the native impl, and on the web build Done never fires
        // (it is disabled there, #511).
        if on.import {
            #[cfg(not(target_arch = "wasm32"))]
            self.run_quick_import(&model.import.clone());
        }
        // A close (Esc, Cancel, the ✕) wins over a sub-dialog opener
        // hit in the same frame: the page goes, and no child outlives
        // it.
        if on.close {
            self.data_selector = None;
            self.data_selector_sub = None;
            return;
        }
        if on.open_sub.is_some() {
            self.data_selector_sub = on.open_sub;
        }
        if on.browse {
            self.begin_dialog(PendingKind::QuickImportSource);
        }
        match (surface, on.went) {
            (DataSelector::Wizard(page), Some(WizardMove::Back)) => {
                self.data_selector = Some(DataSelector::Wizard(page.back().unwrap_or(page)));
            }
            (DataSelector::Wizard(page), Some(WizardMove::Next)) => {
                self.data_selector = Some(DataSelector::Wizard(page.next().unwrap_or(page)));
            }
            // Finish on the success page closes the wizard; anywhere
            // else it is disabled (it would run the import).
            (_, Some(WizardMove::Finish)) => self.data_selector = None,
            _ => {}
        }
        if self.data_selector.is_some() {
            self.data_selector_model = model;
        }
    }

    /// The two sub-dialogs ("Select Columns", "Filter Rows") on their
    /// own modal above the page. Their tables come from the workbook —
    /// the headers are built, the rows wait on a reader.
    fn data_selector_sub_window(&mut self, ctx: &egui::Context, sub: SubDialog) {
        let s = crate::i18n::strs();
        let mut on = Actions::default();
        let id = match sub {
            SubDialog::SelectColumns => "dc-ds-select-columns",
            SubDialog::FilterRows => "dc-ds-filter-rows",
        };
        let (title, hint) = match sub {
            SubDialog::SelectColumns => (
                s.msg_ds_select_columns_title(),
                s.msg_ds_check_column_hint(),
            ),
            // "a specific criteria" is the reference dialog's own
            // wording, kept verbatim — not a slip of ours to correct.
            SubDialog::FilterRows => (s.msg_ds_filter_rows_title(), s.msg_ds_filter_hint()),
        };
        egui::Modal::new(egui::Id::unique(id)).show(ctx, |ui| {
            ui.set_min_width(520.0);
            ui.with_layout(dialog_dir(), |ui| {
                title_bar(ui, &title, false, &mut on);
                ui.add_space(10.0);
                ui.label(&hint);
                ui.add_space(8.0);
                // The header band and the body: no columns are known
                // until a workbook is read.
                let head = match sub {
                    SubDialog::SelectColumns => {
                        vec![s.msg_ds_column_name(), s.msg_ds_sample_values()]
                    }
                    SubDialog::FilterRows => Vec::new(),
                };
                let mut header = String::new();
                for h in &head {
                    if !header.is_empty() {
                        header.push_str("      ");
                    }
                    header.push_str(h);
                }
                framed_list(ui, &[header], 28.0);
                framed_list(ui, &[], 170.0);
                if sub == SubDialog::SelectColumns {
                    ui.add_space(8.0);
                    crate::app::row(ui, |ui| {
                        // Nothing to check or uncheck until the
                        // columns are read.
                        action_button(ui, &s.msg_ds_check_all(), false);
                        ui.add_space(8.0);
                        action_button(ui, &s.msg_ds_uncheck_all(), false);
                    });
                }
                // The footer: Help (?) at the reading start; OK and
                // Cancel both close — there is nothing to apply yet.
                ui.add_space(10.0);
                ui.separator();
                crate::app::row(ui, |ui| {
                    help_button(ui);
                    ui.with_layout(end_dir(), |ui| {
                        if action_button(ui, &s.msg_ok(), true) {
                            on.close = true;
                        }
                        if action_button(ui, &s.msg_cancel(), true) {
                            on.close = true;
                        }
                    });
                });
            });
        });
        if on.close {
            self.data_selector_sub = None;
        }
    }

    /// Quick Import's processing dialog: the four stages in order,
    /// a tick beside each as it lands. Cancel shows while the run is
    /// still going and gives way to Done when the engine-backed
    /// stages — identifying, importing — have ticked (#604 W2.9a);
    /// the linking and data-graphics stages stay unticked, their
    /// engines unbuilt (#134/#116). Both buttons close it.
    fn quick_import_progress_window(&mut self, ctx: &egui::Context) {
        let s = crate::i18n::strs();
        let Some((ticks, file)) = self.quick_import_progress.clone() else {
            return;
        };
        let done = ticks[0] && ticks[1];
        let mut on = Actions::default();
        egui::Modal::new(egui::Id::unique("dc-quick-import-progress")).show(ctx, |ui| {
            ui.set_min_width(480.0);
            ui.with_layout(dialog_dir(), |ui| {
                // The reference carries Help in this dialog's title
                // bar, and no footer Help.
                title_bar(ui, &s.msg_quick_import_title(), true, &mut on);
                ui.add_space(14.0);
                let labels = [
                    s.msg_quick_import_identifying(file.as_str()),
                    s.msg_quick_import_importing_rows(),
                    s.msg_quick_import_linking(),
                    s.msg_quick_import_graphics(),
                ];
                for (ticked, label) in ticks.iter().zip(labels) {
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                        let green = Color32::from_rgb(0x3a, 0x9e, 0x5a);
                        let green = if ui.visuals().dark_mode {
                            crate::theme::lift_for_dark(green)
                        } else {
                            green
                        };
                        if *ticked {
                            if let Some(tex) = crate::icontex::texture(ui.ctx(), "check", green) {
                                let uv = egui::Rect::from_min_max(
                                    egui::Pos2::ZERO,
                                    egui::Pos2::new(1.0, 1.0),
                                );
                                ui.painter().image(tex.id(), rect, uv, Color32::WHITE);
                            }
                        } else {
                            // A stage still running: its empty box.
                            ui.painter().rect_stroke(
                                rect.shrink(1.5),
                                2,
                                egui::Stroke::new(
                                    1.0,
                                    ui.visuals().widgets.noninteractive.bg_stroke.color,
                                ),
                                egui::StrokeKind::Inside,
                            );
                        }
                        ui.add_space(8.0);
                        ui.label(label);
                    });
                    ui.add_space(16.0);
                }
                ui.add_space(4.0);
                ui.separator();
                crate::app::row_rev(ui, |ui| {
                    if action_button(ui, &s.msg_ds_done(), done) {
                        on.close = true;
                    }
                    if action_button(ui, &s.msg_cancel(), !done) {
                        on.close = true;
                    }
                });
            });
        });
        if on.close {
            self.quick_import_progress = None;
        }
    }
}

/// #604 W2.9a: the Quick Import flight — the WORKER reads and
/// authors the source standalone (I/O of unbounded latency), and the
/// undoable graft lands on the frame the parts arrive, only if the
/// document still stands where the flight left it. (The staged model
/// makes the trip; the command that grafts it is not `Send` and is
/// built on the landing frame, like the refresh's diff.)
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct QuickImportFlight {
    /// The document's edit revision when the read began.
    version: u64,
    rx: mpsc::Receiver<anyhow::Result<vsdx::model::DataParts>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl App {
    /// The ribbon's Quick Import (#604 W2.9a): open the selector's
    /// single page on a fresh draft. The web build never arrives
    /// (its entry is disabled — no dc-data reader, #511).
    pub(super) fn open_quick_import(&mut self) {
        self.data_selector_model = Default::default();
        self.data_selector = Some(DataSelector::QuickImport);
    }

    /// Done on Quick Import's page: start the import flight on the
    /// model's source. The page closes when the flight starts; a
    /// refusal leaves it up with the reason in the status bar.
    fn run_quick_import(&mut self, src: &DataSource) {
        let s = crate::i18n::strs();
        if self.quick_import.is_some() {
            self.status = s.msg_quick_import_running();
            return;
        }
        if let Some(problem) = src.problem() {
            self.status = problem;
            return;
        }
        // The engine's merge refusal, said before the read: one
        // recordset per document until the exchange layer (#605).
        if self.ed().is_some_and(|ed| ed.doc.data_parts.is_some()) {
            self.status = s.msg_quick_import_already();
            return;
        }
        let path = src.read_path();
        let table = src.table_arg().map(str::to_owned);
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(dc::data::author_data_parts(&path, table.as_deref()));
        });
        self.quick_import = Some(QuickImportFlight {
            version: self.version,
            rx,
        });
        // The page goes; the processing dialog rides the flight.
        self.data_selector = None;
        self.data_selector_sub = None;
        self.quick_import_progress = Some(([false; 4], file));
        self.status = s.msg_quick_import_running();
    }

    /// Poll the import flight (#604 W2.9a). The staged parts that
    /// arrived are grafted here — model, parts, wiring, ONE undoable
    /// batch — unless the document was edited while they were in the
    /// air, or the processing dialog was closed (Cancel, Esc): the
    /// run is not this flight's to land anymore. On success the
    /// External Data window opens on the new recordset, the way
    /// Visio's import does.
    pub(super) fn poll_quick_import(&mut self, ctx: &egui::Context) {
        let s = crate::i18n::strs();
        let Some(flight) = self.quick_import.take() else {
            return;
        };
        let read = match flight.rx.try_recv() {
            Ok(read) => read,
            Err(mpsc::TryRecvError::Empty) => {
                if self.quick_import_progress.is_none() {
                    // Cancelled while reading: drop the flight.
                    self.status = s.msg_quick_import_cancelled();
                    return;
                }
                self.quick_import = Some(flight);
                ctx.request_repaint();
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("the import worker died")),
        };
        if self.quick_import_progress.is_none() {
            self.status = s.msg_quick_import_cancelled();
            return;
        }
        // A live text edit is a pending document change: it commits
        // first — the house rule for every operation that touches
        // the document (the refresh's own landing discipline).
        if self.text_edit.is_some() {
            self.end_text_edit(true);
        }
        if self.version != flight.version {
            self.quick_import_progress = None;
            self.status = s.msg_quick_import_stale();
            return;
        }
        let planned = self
            .ed()
            .ok_or_else(|| anyhow::anyhow!("no document open"))
            .and_then(|ed| match &read {
                Ok(parts) => dc_core::datalink::import(&ed.doc, parts),
                Err(e) => Err(anyhow::anyhow!("{e:#}")),
            });
        match planned {
            Ok(cmd) => {
                let summary = read.as_ref().ok().map(|parts| {
                    let rs = &parts.recordsets[0];
                    let rows = parts
                        .caches
                        .iter()
                        .find(|c| Some(&c.part) == rs.cache_part.as_ref())
                        .map(|c| c.rows.len())
                        .unwrap_or(0);
                    (
                        rs.name.clone().unwrap_or_else(|| "(unnamed)".into()),
                        rows as i64,
                    )
                });
                if self.apply(cmd) {
                    if let Some((name, rows)) = summary {
                        self.status = s.msg_quick_import_done(name, rows);
                    }
                    // The source selection belongs to the recordset
                    // INSTANCE, not its ID: a fresh standalone
                    // authoring numbers its recordset 1, so an
                    // undone-then-replaced import reuses the ID, and a
                    // source named for the FIRST instance would have
                    // the replacement reading a file its author never
                    // chose for it. The landing drops any inherited
                    // entry — the snapshot contract asks again
                    // (CodeRabbit architecture round on PR #614).
                    let landed: Vec<i64> = self
                        .ed()
                        .and_then(|ed| ed.doc.data_parts.as_ref())
                        .map(|parts| parts.recordsets.iter().map(|rs| rs.id).collect())
                        .unwrap_or_default();
                    for id in landed {
                        self.external_data_sources.remove(&id);
                    }
                    // The window opens on the new recordset, the way
                    // the reference's import does. The view reset the
                    // landing owes would take the processing dialog
                    // with it, so the dialog stands back up, its two
                    // engine-backed stages ticked.
                    let file = self
                        .quick_import_progress
                        .as_ref()
                        .map(|(_, f)| f.clone())
                        .unwrap_or_default();
                    self.reset_external_data_view();
                    self.external_data_open = true;
                    self.quick_import_progress = Some(([true, true, false, false], file));
                } else {
                    // The engine's apply-gate refusal, in its words.
                    let e = std::mem::take(&mut self.status);
                    self.quick_import_progress = None;
                    self.status = s.msg_quick_import_failed_e(e);
                }
            }
            Err(e) => {
                self.quick_import_progress = None;
                self.status = s.msg_quick_import_failed_e(format!("{e:#}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The footer's states per page — the contract with the reference
    /// (see [`wizard_buttons`]): Back and the last page's Finish are
    /// navigation and match it; every Next or Finish that would read
    /// a workbook or run the import is off.
    #[test]
    fn wizard_buttons_follow_the_pages() {
        let m = DataSelectorModel::default();
        assert_eq!(
            wizard_buttons(WizardPage::SourceKind, &m),
            (false, false, false)
        );
        assert_eq!(
            wizard_buttons(WizardPage::Workbook, &m),
            (true, false, false)
        );
        assert_eq!(
            wizard_buttons(WizardPage::Worksheet, &m),
            (true, false, false)
        );
        assert_eq!(
            wizard_buttons(WizardPage::ColumnsRows, &m),
            (true, true, false)
        );
        assert_eq!(
            wizard_buttons(WizardPage::UniqueId, &m),
            (true, false, false)
        );
        assert_eq!(
            wizard_buttons(WizardPage::Finished, &m),
            (true, false, true)
        );
    }

    /// No source kind has an engine yet, so none lights Next on the
    /// first page — whatever is chosen.
    #[test]
    fn no_source_kind_is_backed() {
        for kind in SourceKind::ALL {
            assert!(!kind.backed());
            let m = DataSelectorModel {
                source: Some(kind),
                ..DataSelectorModel::default()
            };
            assert_eq!(
                wizard_buttons(WizardPage::SourceKind, &m),
                (false, false, false)
            );
        }
    }

    /// Back walks the pages down to the first and stops; the one
    /// navigation Next is columns → unique id.
    #[test]
    fn wizard_pages_walk_in_order() {
        let mut page = WizardPage::Finished;
        for expect in [
            WizardPage::UniqueId,
            WizardPage::ColumnsRows,
            WizardPage::Worksheet,
            WizardPage::Workbook,
            WizardPage::SourceKind,
        ] {
            page = page.back().expect("a page above");
            assert_eq!(page, expect);
        }
        assert_eq!(page.back(), None);
        assert_eq!(WizardPage::ColumnsRows.next(), Some(WizardPage::UniqueId));
        for p in [
            WizardPage::SourceKind,
            WizardPage::Workbook,
            WizardPage::Worksheet,
            WizardPage::UniqueId,
            WizardPage::Finished,
        ] {
            assert_eq!(p.next(), None);
        }
    }

    /// The model opens as the reference does: Excel chosen, the first
    /// row taken as headings, the key by columns.
    #[test]
    fn model_defaults_match_the_reference() {
        let m = DataSelectorModel::default();
        assert_eq!(m.source, Some(SourceKind::Excel));
        assert!(m.first_row_headings);
        assert!(!m.key_by_row_order);
    }
}
