//! #452 A14 (DS-023): the combo widget tier — value box + caret
//! opening a plain-row list. The commit payload lives here: a picked
//! row's value is a `String`, which cannot ride the `Copy`
//! [`Action`](super::Action), so it rides [`ComboPick`] through the
//! `on_combo` channel [`content_row`](super::content_row) threads.

use super::Action;

/// What a combo commit carries: the command the combo serves (its
/// nominal `Action` names which control picked) and the picked
/// row's value (today the row's label — the family name, the size
/// text, …).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComboPick {
    /// The combo's nominal action — identifies WHICH combo picked.
    pub action: Action,
    /// The picked row's value.
    pub value: String,
}

/// A combo's inline-edit validator (#452 A15): the two shipped laws.
/// [`Self::check`] returns the committed value or the localized
/// status-note text for the invalid input ("status note, nothing
/// committed").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComboValidate {
    /// A font family name: non-empty after trimming.
    NonEmpty,
    /// A size in points inside the app's clamp (`app/format.rs`'s
    /// `CHAR_SIZE_PT` — the nudge path's existing law).
    SizePt,
}

impl ComboValidate {
    pub fn check(&self, raw: &str) -> Result<String, String> {
        match self {
            ComboValidate::NonEmpty => {
                let v = raw.trim();
                if v.is_empty() {
                    Err(crate::i18n::strs().msg_combo_name_invalid())
                } else {
                    Ok(v.to_string())
                }
            }
            ComboValidate::SizePt => match raw.trim().parse::<f64>() {
                Ok(pt)
                    if (crate::app::CHAR_SIZE_PT.0..=crate::app::CHAR_SIZE_PT.1).contains(&pt) =>
                {
                    Ok(format!("{pt}"))
                }
                _ => Err(crate::i18n::strs().msg_combo_size_invalid()),
            },
        }
    }
}

/// The combo's retained inline-edit state (#452 A15), persisted per
/// control id: the typed buffer and the one-frame focus request the
/// arm hands the TextEdit.
#[derive(Clone, Debug, Default)]
pub(crate) struct ComboEdit {
    pub buffer: String,
    pub focus_pending: bool,
}

/// #452 A16: the font combo's rows from the enumeration state — a
/// single disabled loading row until the background task answers,
/// then one row per canonical family (the pick carries the family
/// name as its value). #453 B10: `current` marks the selection's
/// uniform family (DS-024's current-value mark).
pub fn font_family_rows(
    loading: bool,
    families: &[String],
    current: Option<&str>,
) -> Vec<super::MenuEntry> {
    if loading {
        return vec![super::MenuEntry::new(
            crate::i18n::strs().msg_fonts_loading(),
            false,
            super::Action::Macros,
        )];
    }
    families
        .iter()
        .map(|name| {
            let mut e = super::MenuEntry::new(name.clone(), true, super::Action::Macros);
            if current.is_some_and(|c| c.eq_ignore_ascii_case(name)) {
                e = e.current();
            }
            e
        })
        .collect()
}

/// #453 B11: the size combo's list — Office's standard point sizes
/// (the pick carries the pt text as its value); `current_pt` marks
/// the selection's uniform size.
pub fn standard_size_rows(current_pt: Option<f64>) -> Vec<super::MenuEntry> {
    /// Office's standard size list (Visio 2016's own dropdown).
    const SIZES: [f64; 16] = [
        8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 36.0, 48.0,
        72.0,
    ];
    // A whole-point size lands in the cell as its 6-decimal inch
    // text (11 pt → "0.152778") and reads back a hair off
    // (11.000016 pt), so the current mark matches within a small
    // tolerance — well inside the half-point gap between rows.
    const PT_TOLERANCE: f64 = 0.01;
    SIZES
        .iter()
        .map(|&pt| {
            let mut e = super::MenuEntry::new(size_text(pt), true, super::Action::Macros);
            if current_pt.is_some_and(|c| (c - pt).abs() < PT_TOLERANCE) {
                e = e.current();
            }
            e
        })
        .collect()
}

/// A size in the box/list form: whole points bare, halves with one
/// decimal.
pub fn size_text(pt: f64) -> String {
    if (pt.fract()).abs() < 1e-9 {
        format!("{}", pt as i64)
    } else {
        format!("{pt:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ribbon::{Action, Icon, RibbonButton};
    use egui_kittest::kittest::Queryable;
    use std::cell::RefCell;

    /// #452 A16's interaction gate: before the background answer the
    /// font combo's list carries the disabled loading row; once it
    /// lands the families are the rows and a pick carries the family
    /// name.
    #[test]
    fn font_combo_rows_track_the_enumeration() {
        use crate::app::fonts::FontFamilies;
        crate::i18n::pin_english();
        let (tx, rx) = std::sync::mpsc::channel::<Vec<String>>();
        let mut fonts = FontFamilies::from_channel(rx);
        let picked: std::rc::Rc<RefCell<Vec<String>>> = std::rc::Rc::new(RefCell::new(Vec::new()));
        let mut h = egui_kittest::Harness::new_ui({
            let picked = picked.clone();
            move |ui| {
                crate::theme::install(ui.ctx());
                fonts.poll();
                let b = RibbonButton::new(Icon::FontA, "Font", Action::Macros)
                    .combo()
                    .value("Carlito")
                    .menu(font_family_rows(
                        fonts.ready().is_none(),
                        fonts.ready().unwrap_or(&[]),
                        None,
                    ));
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_| {},
                    &mut |pick| {
                        picked.borrow_mut().push(pick.value);
                    },
                    &mut |_| {},
                );
            }
        });
        h.run();
        // Before the answer: the caret opens the list with the
        // disabled loading row — no family rows yet.
        h.get_all_by_label_contains("(dropdown)")
            .next()
            .unwrap()
            .click();
        h.run();
        h.run();
        assert!(
            h.query_by_label("Loading fonts…").is_some(),
            "the loading row shows before the enumeration answers"
        );
        assert!(h.query_by_label("Arial").is_none(), "no family rows yet");
        // The answer lands: the next frame's rows are the families.
        tx.send(vec!["Arial".to_string(), "Carlito".to_string()])
            .unwrap();
        h.run();
        assert!(
            h.query_by_label("Arial").is_some(),
            "the family rows replace the loading row"
        );
        h.get_by_label("Arial").click();
        h.run();
        assert_eq!(picked.borrow().len(), 1, "the family pick committed");
        assert_eq!(picked.borrow()[0], "Arial");
    }

    /// The loading row is a single disabled entry; the ready rows are
    /// the families themselves; `current` marks the uniform family
    /// (case-insensitive — the sheet may carry any casing).
    #[test]
    fn font_family_rows_shape() {
        crate::i18n::pin_english();
        let loading = font_family_rows(true, &[], None);
        assert_eq!(loading.len(), 1);
        assert!(!loading[0].enabled, "the loading row is disabled");
        let ready = font_family_rows(
            false,
            &["Arial".to_string(), "Carlito".to_string()],
            Some("carlito"),
        );
        assert_eq!(ready.len(), 2);
        assert_eq!(ready[0].label, "Arial");
        assert!(ready.iter().all(|e| e.enabled));
        assert!(!ready[0].current, "the non-current family is unmarked");
        assert!(
            ready[1].current,
            "the uniform family carries the current mark"
        );
    }

    /// #453 B11: the size list is Office's standard sizes with the
    /// uniform size marked; `size_text` renders whole points bare and
    /// halves with one decimal.
    #[test]
    fn standard_size_rows_shape() {
        crate::i18n::pin_english();
        let rows = standard_size_rows(Some(11.0));
        assert_eq!(rows.len(), 16);
        assert_eq!(rows[0].label, "8");
        assert_eq!(rows[3].label, "11");
        assert!(rows[3].current, "the uniform size carries the current mark");
        assert!(rows.iter().filter(|e| e.current).count() == 1);
        assert_eq!(size_text(9.0), "9");
        assert_eq!(size_text(9.5), "9.5");
        // A size off the standard list marks nothing.
        let none = standard_size_rows(Some(13.0));
        assert!(none.iter().all(|e| !e.current));
        // A whole-point size written through the cell's 6-decimal
        // inch text reads back a hair off (11 pt → 0.152778 in →
        // 11.000016 pt) and still marks its row (CodeRabbit, PR
        // #716).
        let round_tripped = standard_size_rows(Some(11.000016));
        assert!(
            round_tripped[3].current,
            "the round-tripped size still marks its row"
        );
        assert!(round_tripped.iter().filter(|e| e.current).count() == 1);
    }
}
