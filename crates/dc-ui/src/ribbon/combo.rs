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
                Ok(pt) if (crate::app::CHAR_SIZE_PT.0..=crate::app::CHAR_SIZE_PT.1).contains(&pt) =>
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
