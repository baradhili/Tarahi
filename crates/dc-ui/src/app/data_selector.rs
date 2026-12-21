//! The Data Selector (#32 W2.8): Visio's two import fronts on the Data
//! tab — Quick Import's single page and the Custom Import wizard —
//! with Quick Import's processing dialog.
//!
//! BUILT, NOT WIRED. The owner's ruling on the reference screenshots
//! (#32, "images for w2.8"): build everything pictured on the UI
//! side, and leave disabled whatever has nothing behind it. Nothing
//! does yet — Excel workbooks are the tier-2 exchange's (#605) and
//! the other sources the graph/SQL engine's (#606) — so the ribbon's
//! Quick Import and Custom Import entries are disabled, every control
//! that would read a workbook or run an import is disabled, and only
//! what needs no engine is live: choosing a source kind, the heading
//! toggle and the key mode (plain dialog state), Back, Cancel, the ✕,
//! and the two sub-dialogs. The surfaces open only through the
//! kittest seams until an engine lands.
//!
//! The pages follow the reference's six wizard pages, its two
//! sub-dialogs and the processing dialog's four ticks. The wizard's
//! orange banner artwork is Microsoft's and is not reproduced
//! (the cleanroom policy). Chrome rides the Options dialog's idiom
//! (#396): an in-frame title bar with a disabled Help (?), and a
//! footer with the actions at the trailing edge.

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
/// Nothing reads it yet: it is the model the pages bind to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DataSelectorModel {
    /// The chosen source kind (the reference opens with Excel).
    pub source: Option<SourceKind>,
    pub workbook: String,
    pub worksheet: String,
    pub first_row_headings: bool,
    /// The key mode: `false` = named columns, `true` = the row order.
    pub key_by_row_order: bool,
}

impl Default for DataSelectorModel {
    fn default() -> Self {
        DataSelectorModel {
            source: Some(SourceKind::Excel),
            workbook: String::new(),
            worksheet: String::new(),
            first_row_headings: true,
            key_by_row_order: false,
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
struct Actions {
    /// Cancel, the ✕, Done, or Esc — close the surface.
    close: bool,
    went: Option<WizardMove>,
    open_sub: Option<SubDialog>,
}

/// The direction that pins a footer's or title bar's trailing group
/// (`row_rev`'s flip, for a scope nested in a `row`).
fn end_dir() -> egui::Layout {
    if crate::i18n::rtl() {
        egui::Layout::left_to_right(egui::Align::Center)
    } else {
        egui::Layout::right_to_left(egui::Align::Center)
    }
}

/// A footer/title-bar button: its face is its accessible name, and a
/// disabled one cannot fire.
fn action_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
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
fn title_bar(ui: &mut egui::Ui, title: &str, help: bool, on: &mut Actions) {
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
fn heading_band(ui: &mut egui::Ui, heading: &str, sub: Option<&str>) {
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

/// Quick Import's page and the wizard's workbook page share this
/// body: the workbook question, its (engine-fed) combo and Browse…,
/// and the SharePoint note.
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
                    // Done runs the import — nothing behind it yet.
                    if action_button(ui, &s.msg_ds_done(), false) {
                        on.close = true;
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

    /// Whether any Data Selector surface is up.
    pub(super) fn data_selector_is_open(&self) -> bool {
        self.data_selector.is_some() || self.quick_import_progress.is_some()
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
                        workbook_question(ui);
                    }
                    DataSelector::Wizard(page) => wizard_page(ui, page, &mut model, &mut on),
                }
                selector_footer(ui, surface, &model, &mut on);
            });
        });
        // (Esc is Cancel — the reference's — and arrives through
        // `close_front_data_selector`, before this frame's windows.)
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
    /// a tick beside each as it lands. Cancel shows while a stage is
    /// still running and gives way to Done when all four are ticked
    /// (the reference's button states); both close it.
    fn quick_import_progress_window(&mut self, ctx: &egui::Context) {
        let s = crate::i18n::strs();
        let Some((ticks, file)) = self.quick_import_progress.clone() else {
            return;
        };
        let all = ticks.iter().all(|t| *t);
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
                    if action_button(ui, &s.msg_ds_done(), all) {
                        on.close = true;
                    }
                    if action_button(ui, &s.msg_cancel(), !all) {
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
