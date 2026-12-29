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
/// name as its value).
#[cfg_attr(not(test), allow(dead_code))] // no caller until #453's B-wave; the A16 interaction test drives it
pub fn font_family_rows(loading: bool, families: &[String]) -> Vec<super::MenuEntry> {
    if loading {
        vec![super::MenuEntry::new(
            crate::i18n::strs().msg_fonts_loading(),
            false,
            super::Action::Macros,
        )]
    } else {
        families
            .iter()
            .map(|name| super::MenuEntry::new(name.clone(), true, super::Action::Macros))
            .collect()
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
    /// the families themselves.
    #[test]
    fn font_family_rows_shape() {
        crate::i18n::pin_english();
        let loading = font_family_rows(true, &[]);
        assert_eq!(loading.len(), 1);
        assert!(!loading[0].enabled, "the loading row is disabled");
        let ready = font_family_rows(false, &["Arial".to_string(), "Carlito".to_string()]);
        assert_eq!(ready.len(), 2);
        assert_eq!(ready[0].label, "Arial");
        assert!(ready.iter().all(|e| e.enabled));
    }
}
