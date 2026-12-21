//! Link Data to Shapes (#604 W2.9b): the Data tab's key-based link
//! flow — a small modal over the W2.4/W2.5 binding engine. The
//! author picks the recordset (when the document carries more than
//! one) and the SHAPE-DATA FIELD to match by (the CLI's `--match`
//! row name, defaulting to the recordset's key column), and Link
//! applies `auto_link`'s one undoable batch: every shape whose
//! `<field>` value keys exactly one cached row is linked — the W2.4
//! anatomy, `RowMap` + `_VisDM_` rows — in one undo step.
//!
//! Unmatched shapes are REPORTED, never guessed (the issue's own
//! stance): the status bar carries the count line, the External Data
//! window's note lists each unmatched shape with the value it read.
//! The dialog is a modal of the Data Selector's tier (Options-tier,
//! #304): application and document shortcuts stand down behind it,
//! and Esc is Cancel — the draft goes with it.

use super::data_selector::{action_button, end_dir, heading_band, title_bar, Actions};
use super::*;

/// The dialog's draft — what Link runs on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct LinkDataDraft {
    /// The recordset the link runs over.
    pub recordset: i64,
    /// The shape-data field whose values match the recordset's key
    /// (the CLI's `--match ROW`).
    pub field: String,
}

impl App {
    /// Open the Link Data to Shapes dialog on a fresh draft: the
    /// document's sole recordset (the engine's own default — an
    /// ambiguous count lists candidates, the CLI's rule) and the
    /// key column as the match field.
    pub(super) fn open_link_data(&mut self) {
        let Some(draft) = self.link_data_draft() else {
            return;
        };
        self.link_data = Some(draft);
    }

    /// The fresh draft off the open document: `None` where no
    /// recordset stands (the ribbon's own enablement already gates
    /// that, but the keyboard path lands here too).
    fn link_data_draft(&self) -> Option<LinkDataDraft> {
        let parts = self.ed()?.doc.data_parts.as_ref()?;
        let rs = parts.recordsets.first()?;
        let field = rs
            .primary_key
            .as_ref()
            .and_then(|k| k.column_name_id.clone())
            .unwrap_or_default();
        Some(LinkDataDraft {
            recordset: rs.id,
            field,
        })
    }

    /// The dialog, on the Data Selector's modal pattern.
    pub(super) fn link_data_window(&mut self, ctx: &egui::Context) {
        let s = crate::i18n::strs();
        let mut draft = self.link_data.clone().unwrap_or_default();
        let mut on = Actions::default();
        let mut run = false;
        egui::Modal::new(egui::Id::unique("dc-link-data")).show(ctx, |ui| {
            ui.set_min_width(480.0);
            ui.with_layout(dialog_dir(), |ui| {
                title_bar(ui, &s.msg_link_data_to_shapes(), false, &mut on);
                heading_band(ui, &s.msg_link_data_heading(), None);
                ui.add_space(16.0);
                // The recordset row: the document's recordsets by
                // name, the draft's selected.
                let names: Vec<(i64, String)> = self
                    .ed
                    .as_ref()
                    .and_then(|ed| ed.doc.data_parts.as_ref())
                    .map(|parts| {
                        parts
                            .recordsets
                            .iter()
                            .map(|rs| (rs.id, super::external_data::recordset_name(rs)))
                            .collect()
                    })
                    .unwrap_or_default();
                crate::app::row(ui, |ui| {
                    ui.label(s.msg_link_data_recordset());
                    let selected = names
                        .iter()
                        .find(|(id, _)| *id == draft.recordset)
                        .map(|(_, n)| n.as_str())
                        .unwrap_or("");
                    let face = format!("{selected}  ›");
                    let r = ui.add_enabled(
                        names.len() > 1,
                        egui::Button::new(face).min_size(egui::vec2(240.0, 24.0)),
                    );
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::ComboBox,
                            names.len() > 1,
                            s.msg_link_data_recordset(),
                        )
                    });
                    if r.clicked() {
                        // Cycle to the next recordset — the functional
                        // combo is #452's; the pick still works.
                        if let Some(pos) = names.iter().position(|(id, _)| *id == draft.recordset) {
                            let next = &names[(pos + 1) % names.len()];
                            draft.recordset = next.0;
                            draft.field = self.link_data_key_column(next.0).unwrap_or_default();
                        }
                    }
                });
                ui.add_space(8.0);
                crate::app::row(ui, |ui| {
                    let label = s.msg_link_data_match_by();
                    ui.label(label.as_str());
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut draft.field)
                            .desired_width(240.0)
                            .hint_text(s.msg_link_data_match_hint()),
                    );
                    edit.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, label.as_str())
                    });
                });
                ui.add_space(12.0);
                ui.separator();
                crate::app::row(ui, |ui| {
                    ui.with_layout(end_dir(), |ui| {
                        if action_button(ui, &s.msg_link_data_run(), !draft.field.trim().is_empty())
                        {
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
            self.run_link_data(&draft);
            self.link_data = None;
            return;
        }
        if on.close {
            self.link_data = None;
            return;
        }
        self.link_data = Some(draft);
    }

    /// Automatically Link (#604 W2.9c): the one-shot command — no
    /// picks. Every recordset is matched by its OWN key column's name
    /// against the shapes' same-named shape-data rows (the Automatic
    /// Link analog: the key is the match, nothing is asked), all
    /// bindings applied in ONE undoable batch, unmatched shapes
    /// reported per recordset — never guessed. Pure model work, on
    /// the frame like the dialog's Link.
    pub(super) fn run_auto_link(&mut self) {
        let s = crate::i18n::strs();
        let recordsets: Vec<(i64, String, String, Vec<String>)> = self
            .ed()
            .map(|ed| &ed.doc)
            .and_then(|doc| doc.data_parts.as_ref())
            .map(|parts| {
                parts
                    .recordsets
                    .iter()
                    .filter_map(|rs| {
                        let key = rs
                            .primary_key
                            .as_ref()
                            .and_then(|k| k.column_name_id.clone())?;
                        let columns: Vec<String> = rs
                            .columns
                            .as_ref()
                            .map(|cs| {
                                cs.columns
                                    .iter()
                                    .map(|c| c.column_name_id.clone())
                                    .collect()
                            })
                            .unwrap_or_default();
                        Some((
                            rs.id,
                            super::external_data::recordset_name(rs),
                            key,
                            columns,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if recordsets.is_empty() {
            let text = s.msg_data_no_recordsets();
            self.status = text.clone();
            self.external_data_note = text;
            return;
        }
        let mut cmds = Vec::new();
        let mut lines: Vec<String> = Vec::new();
        let mut rows_total = 0usize;
        // The keys, kept distinct in first-seen order: the ones that
        // linked name the report; the ones examined name the none
        // case (CodeRabbit round on PR #614 — a single last-field
        // mislabeled a multi-key run).
        let mut linked_keys: Vec<String> = Vec::new();
        let mut examined_keys: Vec<String> = Vec::new();
        let mut failures: Vec<(String, String)> = Vec::new();
        let mut hits: Vec<Vec<(i64, i64)>> = vec![Vec::new(); recordsets.len()];
        for (ix, (id, name, key, _)) in recordsets.iter().enumerate() {
            if !examined_keys.iter().any(|k| k == key) {
                examined_keys.push(key.clone());
            }
            match self
                .ed()
                .ok_or_else(|| anyhow::anyhow!("no document open"))
                .and_then(|ed| dc_core::datalink::auto_link(&ed.doc, *id, key))
            {
                Ok(plan) => {
                    hits[ix] = plan
                        .linked
                        .iter()
                        .map(|hit| (hit.page, hit.shape))
                        .collect();
                    let linked = plan.linked.len();
                    let total = linked + plan.unmatched.len();
                    rows_total += linked;
                    if linked > 0 {
                        if !linked_keys.iter().any(|k| k == key) {
                            linked_keys.push(key.clone());
                        }
                        cmds.push(Box::new(plan.cmd) as Box<dyn dc_core::Command>);
                    }
                    // Every recordset gets its own block — counts by
                    // ITS key, then the unmatched detail — so a
                    // multi-recordset run reports per recordset, never
                    // one field's name over another's matches.
                    lines.push(s.msg_auto_link_recordset(
                        name.clone(),
                        linked as i64,
                        total as i64,
                        key.clone(),
                    ));
                    if !plan.unmatched.is_empty() {
                        lines.push(s.msg_link_data_unmatched(plan.unmatched.len() as i64));
                        for (page, shape, value) in &plan.unmatched {
                            lines.push(match value {
                                Some(v) if !v.is_empty() => {
                                    s.msg_link_data_unmatched_value(*page, *shape, v.clone())
                                }
                                _ => s.msg_link_data_unmatched_no_value(*page, *shape, key.clone()),
                            });
                        }
                    }
                }
                Err(e) => {
                    // A recordset the engine refuses is its own block —
                    // the successful ones still link, and the failure
                    // rides the SAME report instead of vanishing under
                    // a done status (CodeRabbit round on PR #614).
                    let e = format!("{e:#}");
                    lines.push(s.msg_auto_link_failed_recordset_e(name.clone(), e.clone()));
                    failures.push((name.clone(), e));
                }
            }
        }
        // The one batch's one hazard: two recordsets minting the
        // SAME-NAMED `_VisDM_` row on one shape — both bindings
        // stand, but the row is one, the later link's values are
        // what land on it, and a refresh (name-keyed) cannot tell
        // the writers apart. Detected and said, never silently
        // delivered (CodeRabbit architecture round on PR #614).
        let columns: Vec<Vec<String>> = recordsets.iter().map(|(_, _, _, cs)| cs.clone()).collect();
        for (page, shape, cols) in shared_minted_rows(&columns, &hits) {
            lines.push(s.msg_auto_link_shared(page, shape, cols.join(", ")));
        }
        let keys = linked_keys.join(", ");
        if cmds.is_empty() {
            let text = if failures.is_empty() {
                s.msg_auto_link_none(examined_keys.join(", "))
            } else {
                s.msg_link_data_failed_e(failures[0].1.clone())
            };
            self.status = text.clone();
            self.external_data_note = lines.join("\n");
            return;
        }
        let label = format!("automatically link by key ({keys})");
        let batch = dc_core::Macro::new(label, cmds);
        if self.apply(batch) {
            self.status = s.msg_auto_link_done(rows_total as i64, keys);
            self.external_data_note = format!("{}\n{}", self.status, lines.join("\n"));
        } else {
            let e = std::mem::take(&mut self.status);
            self.status = s.msg_link_data_failed_e(e);
        }
    }

    /// One recordset's key column name, for the match field's default.
    fn link_data_key_column(&self, recordset: i64) -> Option<String> {
        self.ed
            .as_ref()?
            .doc
            .data_parts
            .as_ref()?
            .recordsets
            .iter()
            .find(|rs| rs.id == recordset)?
            .primary_key
            .as_ref()?
            .column_name_id
            .clone()
    }

    /// Link: run `auto_link` over the draft and apply its batch —
    /// one undo step — reporting matched and unmatched alike. Runs
    /// on the frame (the engine is pure model work; the CLI runs it
    /// synchronously too).
    fn run_link_data(&mut self, draft: &LinkDataDraft) {
        let s = crate::i18n::strs();
        let field = draft.field.trim().to_string();
        let planned = self
            .ed()
            .ok_or_else(|| anyhow::anyhow!("no document open"))
            .and_then(|ed| dc_core::datalink::auto_link(&ed.doc, draft.recordset, &field));
        match planned {
            Ok(plan) => {
                let total = plan.linked.len() + plan.unmatched.len();
                let linked = plan.linked.len();
                let unmatched = plan.unmatched.clone();
                // The unmatched detail lines, built for both arms —
                // the reporting contract does not stop at "nothing
                // linked" (CodeRabbit round on W2.9b).
                let mut details = String::new();
                if !unmatched.is_empty() {
                    details.push('\n');
                    details.push_str(&s.msg_link_data_unmatched(unmatched.len() as i64));
                    for (page, shape, value) in unmatched {
                        details.push('\n');
                        details.push_str(&match value {
                            Some(v) if !v.is_empty() => {
                                s.msg_link_data_unmatched_value(page, shape, v.clone())
                            }
                            _ => s.msg_link_data_unmatched_no_value(page, shape, field.clone()),
                        });
                    }
                }
                if plan.linked.is_empty() {
                    let text = s.msg_link_data_none(field.clone());
                    self.status = text.clone();
                    self.external_data_note = text + &details;
                    return;
                }
                if self.apply(plan.cmd) {
                    self.status = s.msg_link_data_done(linked as i64, total as i64, field.clone());
                    self.external_data_note = self.status.clone() + &details;
                } else {
                    let e = std::mem::take(&mut self.status);
                    self.status = s.msg_link_data_failed_e(e);
                }
            }
            Err(e) => {
                self.status = s.msg_link_data_failed_e(format!("{e:#}"));
            }
        }
    }
}

/// The `_VisDM_` rows more than one recordset would mint on the same
/// shape: every column name two or more of the shape's linking
/// recordsets share, per shape — the one-shot's shared destinations.
/// Deterministic: shapes in (page, shape) order, names sorted.
fn shared_minted_rows(
    columns: &[Vec<String>],
    hits: &[Vec<(i64, i64)>],
) -> Vec<(i64, i64, Vec<String>)> {
    let mut by_shape: std::collections::BTreeMap<(i64, i64), Vec<usize>> =
        std::collections::BTreeMap::new();
    for (ix, shapes) in hits.iter().enumerate() {
        for shape in shapes {
            by_shape.entry(*shape).or_default().push(ix);
        }
    }
    by_shape
        .into_iter()
        .filter_map(|(shape, writers)| {
            if writers.len() < 2 {
                return None;
            }
            let mut shared: Vec<String> = Vec::new();
            for col in columns.iter().flatten() {
                let count = writers
                    .iter()
                    .filter(|w| columns.get(**w).is_some_and(|cs| cs.contains(col)))
                    .count();
                if count >= 2 && !shared.contains(col) {
                    shared.push(col.clone());
                }
            }
            shared.sort();
            (!shared.is_empty()).then_some((shape.0, shape.1, shared))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::shared_minted_rows;

    /// Two recordsets sharing a column name and a shape collide on
    /// exactly that row; disjoint column sets on the same shape do
    /// not; a shape one recordset binds is nobody's collision.
    #[test]
    fn shared_rows_flag_only_the_colliding_columns() {
        let columns = vec![
            vec!["Step_ID".into(), "Owner".into()],
            vec!["AssetID".into(), "Owner".into()],
            vec!["Step_ID".into(), "Status".into()],
        ];
        let hits = vec![vec![(0, 1), (0, 2)], vec![(0, 1)], vec![(0, 3)]];
        assert_eq!(
            shared_minted_rows(&columns, &hits),
            vec![(0, 1, vec!["Owner".to_string()])],
            "shape 1 is bound by recordsets 0 and 1, sharing only Owner"
        );
    }

    #[test]
    fn shared_rows_stay_silent_without_a_collision() {
        // Same shape, disjoint columns.
        let columns = vec![vec!["A".into()], vec!["B".into()]];
        let hits = vec![vec![(0, 7)], vec![(0, 7)]];
        assert!(shared_minted_rows(&columns, &hits).is_empty());
        // One writer.
        let columns = vec![vec!["A".into()], vec!["A".into()]];
        let hits = vec![vec![(0, 7)], vec![(1, 9)]];
        assert!(shared_minted_rows(&columns, &hits).is_empty());
    }
}
