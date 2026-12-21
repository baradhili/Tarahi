//! Refresh Data… (#604 W2.9d): the Refresh All menu's chooser — the
//! reference's Refresh Data dialog. The document's recordsets are
//! listed with a checkbox each (all checked on open — the
//! reference's default) beside the source Refresh would re-read, and
//! Refresh runs the checked ones through the W2.8 flight
//! ([`App::start_data_refresh`]): a worker reads the named sources,
//! one undoable batch each, the report in the External Data window's
//! note and the status bar.
//!
//! NO control here sets the conflict mode — the issue's own stance:
//! no pictured control does. The recordset's stored
//! `RefreshOverwriteAll` governs (W2.7; the CLI's `--overwrite-all`
//! persists it). The chooser is a modal of the Data Selector's tier
//! (Options-tier, #304): application and document shortcuts stand
//! down behind it, and Esc is Cancel — the draft goes with it.

use super::data_selector::{action_button, end_dir, heading_band, title_bar, Actions};
use super::*;

/// The chooser's draft — which recordsets Refresh runs over.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct RefreshDataDraft {
    /// The recordsets checked for refresh, all of them on open.
    selected: Vec<i64>,
}

// The flight this drives reads sources through dc-data (no wasm32
// build): the whole surface is native-only.
#[cfg(not(target_arch = "wasm32"))]
impl App {
    /// Open the Refresh Data… chooser on a fresh draft: every
    /// recordset checked (the reference's default). A document with
    /// no recordset does not get an empty chooser — the status says
    /// so, the ribbon's own words for the case.
    pub(super) fn open_refresh_data(&mut self) {
        let s = crate::i18n::strs();
        let ids: Vec<i64> = self
            .ed()
            .map(|ed| &ed.doc)
            .and_then(|doc| doc.data_parts.as_ref())
            .map(|parts| parts.recordsets.iter().map(|rs| rs.id).collect())
            .unwrap_or_default();
        if ids.is_empty() {
            let text = s.msg_data_no_recordsets();
            self.status = text.clone();
            self.external_data_note = text;
            return;
        }
        self.refresh_data = Some(RefreshDataDraft { selected: ids });
    }

    /// The chooser, on the Data Selector's modal pattern: one row per
    /// recordset — checkbox, name, the source Refresh would re-read
    /// (or the note that none is named) — and Refresh/Cancel at the
    /// end. Refresh with nothing checked is inert.
    pub(super) fn refresh_data_window(&mut self, ctx: &egui::Context) {
        let s = crate::i18n::strs();
        let mut draft = self.refresh_data.clone().unwrap_or_default();
        let mut on = Actions::default();
        let mut run = false;
        egui::Modal::new(egui::Id::unique("dc-refresh-data")).show(ctx, |ui| {
            ui.set_min_width(520.0);
            ui.with_layout(dialog_dir(), |ui| {
                title_bar(ui, &s.msg_refresh_data_title(), false, &mut on);
                heading_band(ui, &s.msg_refresh_data_choose(), None);
                ui.add_space(16.0);
                let rows: Vec<(i64, String, String)> = self
                    .ed
                    .as_ref()
                    .and_then(|ed| ed.doc.data_parts.as_ref())
                    .map(|parts| {
                        parts
                            .recordsets
                            .iter()
                            .map(|rs| {
                                let src = self
                                    .external_data_sources
                                    .get(&rs.id)
                                    .cloned()
                                    .unwrap_or_default();
                                let shown = if src.is_empty() {
                                    s.msg_refresh_data_no_source()
                                } else {
                                    src.read_path().display().to_string()
                                };
                                (rs.id, super::external_data::recordset_name(rs), shown)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                // The recordset list is bounded: a document with many
                // recordsets scrolls inside the modal, title and
                // footer pinned (CodeRabbit round on PR #614 — a
                // `Modal` does not scroll its own body).
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for (id, name, shown) in &rows {
                            let mut checked = draft.selected.contains(id);
                            crate::app::row(ui, |ui| {
                                if ui.checkbox(&mut checked, name).changed() {
                                    if checked && !draft.selected.contains(id) {
                                        draft.selected.push(*id);
                                    } else if !checked {
                                        draft.selected.retain(|i| i != id);
                                    }
                                }
                                ui.label(egui::RichText::new(shown).weak());
                            });
                        }
                    });
                ui.add_space(12.0);
                ui.separator();
                crate::app::row(ui, |ui| {
                    ui.with_layout(end_dir(), |ui| {
                        // A refresh already reading stands: submitting
                        // now would be refused and lose the selection —
                        // the button waits, the draft stays up
                        // (CodeRabbit round on PR #614).
                        let ready = !draft.selected.is_empty() && self.data_refresh.is_none();
                        if action_button(ui, &s.msg_refresh_data(), ready) {
                            run = true;
                        }
                        if action_button(ui, &s.msg_cancel(), true) {
                            on.close = true;
                        }
                    });
                });
            });
        });
        if run {
            // Refresh runs the checked recordsets — in document order,
            // the order the engine diffs them in — each with its name
            // (the report's own) and its named source; one without is
            // the flight's skip, never an error.
            let targets: Vec<super::external_data::RefreshTarget> = self
                .ed
                .as_ref()
                .and_then(|ed| ed.doc.data_parts.as_ref())
                .map(|parts| {
                    parts
                        .recordsets
                        .iter()
                        .filter(|rs| draft.selected.contains(&rs.id))
                        .map(|rs| super::external_data::RefreshTarget {
                            id: rs.id,
                            name: Some(super::external_data::recordset_name(rs)),
                            src: self
                                .external_data_sources
                                .get(&rs.id)
                                .cloned()
                                .unwrap_or_default(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.refresh_data = None;
            self.start_data_refresh(targets);
            return;
        }
        if on.close {
            self.refresh_data = None;
            return;
        }
        self.refresh_data = Some(draft);
    }
}
