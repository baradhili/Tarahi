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
