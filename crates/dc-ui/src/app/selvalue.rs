//! #452 A13 (DS-023): the uniform/mixed/none read across the
//! selection — the classification the ribbon's Mixed chips (#453's
//! live toggles) and #454's slashed current-value bars paint from.

/// One selection-derived value's state.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SelValue<T> {
    /// Nothing selected — or no selected shape could answer the
    /// read at all ("unreadable"; a shape that CAN answer maps its
    /// absence inside the read, e.g. no cell reads as not-bold).
    None,
    /// Every selected shape that could answer read the same value.
    Uniform(T),
    /// The selected shapes disagree.
    Mixed,
}

impl<T: PartialEq> SelValue<T> {
    /// Classify `read` over `items`: zero items → [`SelValue::None`];
    /// otherwise the first successful read seeds the uniform
    /// candidate and any later disagreement (with it or between
    /// others) is [`SelValue::Mixed`]; a read that fails for every
    /// item stays [`SelValue::None`].
    pub(crate) fn classify<I, S, F>(items: I, mut read: F) -> Self
    where
        I: IntoIterator<Item = S>,
        F: FnMut(&S) -> Option<T>,
    {
        let mut items = items.into_iter().peekable();
        if items.peek().is_none() {
            return SelValue::None;
        }
        // The first shape that can answer seeds the uniform
        // candidate; a total failure (nobody answers) reads as None.
        let uniform = loop {
            let Some(item) = items.next() else {
                return SelValue::None;
            };
            if let Some(v) = read(&item) {
                break v;
            }
        };
        Self::rest_agree(uniform, items, read)
    }

    fn rest_agree<I, S, F>(uniform: T, rest: I, mut read: F) -> Self
    where
        I: Iterator<Item = S>,
        F: FnMut(&S) -> Option<T>,
    {
        for item in rest {
            if let Some(v) = read(&item) {
                if v != uniform {
                    return SelValue::Mixed;
                }
            }
        }
        SelValue::Uniform(uniform)
    }
}

/// The `selection_value` memo key — the document version (bumped by
/// every edit, undo, redo and open) and the selection set: a
/// caller's cached [`SelValue`] is stale exactly when this moves
/// (the same invalidation law `jump_fx_cache` and the find sessions
/// use). The value itself lives at the caller — one App field
/// cannot hold a generic T (monomorphization), so #453's toggles
/// and #454's bar each hold their slot against this key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SelKey {
    pub version: u64,
    pub selection: Vec<(i64, i64)>,
}

impl super::App {
    /// #452 A13 (DS-023): classify a per-shape read across the
    /// selection — [`SelValue::None`] when nothing is selected or no
    /// selected shape could answer, [`SelValue::Uniform`] when they
    /// agree, [`SelValue::Mixed`] when they disagree. `read`
    /// receives every selected shape on the current page (the same
    /// walk `selection_has_group` uses). The substrate for #453's
    /// live toggles and #454's current-value bar; cache the result
    /// against [`SelKey`] (see `sel_value_key`).
    // No caller until #453/#454 land their controls (A13 ships the
    // substrate); the allow is unconditional because the unit tests
    // below exercise `classify`, not the App walk.
    #[allow(dead_code)]
    pub(super) fn selection_value<T: PartialEq>(
        &self,
        read: &mut dyn FnMut(&vsdx::model::Shape) -> Option<T>,
    ) -> SelValue<T> {
        let Some(ed) = self.ed.as_ref() else {
            return SelValue::None;
        };
        let Some(page_id) = self.page_id() else {
            return SelValue::None;
        };
        let Some(page) = ed.doc.pages.iter().find(|p| p.id == page_id) else {
            return SelValue::None;
        };
        let shapes: Vec<&vsdx::model::Shape> = self
            .sel_set
            .iter()
            .filter(|(p, _)| *p == page_id)
            .filter_map(|(_, sid)| vsdx::model::find_shape_by_id(&page.shapes, *sid))
            .collect();
        SelValue::classify(shapes, |sh| read(sh))
    }

    /// The [`SelKey`] a cached `selection_value` result is valid
    /// for: the document version and the selection set, compared
    /// whole (a re-selection of the same shapes is the same key).
    #[allow(dead_code)] // same wave as selection_value above
    pub(super) fn sel_value_key(&self) -> SelKey {
        SelKey {
            version: self.version,
            selection: self.sel_set.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(read: impl Fn(&i32) -> Option<i32>) -> SelValue<i32> {
        SelValue::classify(Vec::new(), read)
    }

    /// 0 selected: None.
    #[test]
    fn empty_selection_reads_none() {
        assert_eq!(of(|_| Some(1)), SelValue::None);
    }

    /// 1 selected: its value, even None → None (unreadable single).
    #[test]
    fn single_selection_reads_its_value() {
        assert_eq!(
            SelValue::classify(vec![7], |v: &i32| Some(*v)),
            SelValue::Uniform(7)
        );
        assert_eq!(
            SelValue::<i32>::classify(vec![7], |_: &i32| None),
            SelValue::None,
            "unreadable single shape reads None"
        );
    }

    /// Many uniform: Uniform — failed readers among them do not
    /// break the agreement (the read maps absence itself).
    #[test]
    fn uniform_many_reads_uniform() {
        assert_eq!(
            SelValue::classify(vec![3, 3, 3], |v: &i32| Some(*v)),
            SelValue::Uniform(3)
        );
        // The middle shape cannot answer; the others agree.
        assert_eq!(
            SelValue::classify(vec![3, 0, 3], |v: &i32| (*v != 0).then_some(*v)),
            SelValue::Uniform(3)
        );
    }

    /// Any disagreement: Mixed — including one past a leading
    /// unreadable shape.
    #[test]
    fn disagreement_reads_mixed() {
        assert_eq!(
            SelValue::classify(vec![3, 4, 3], |v: &i32| Some(*v)),
            SelValue::Mixed
        );
        assert_eq!(
            SelValue::classify(vec![0, 3, 4], |v: &i32| (*v != 0).then_some(*v)),
            SelValue::Mixed,
            "mixed is reached even after an unreadable lead"
        );
    }

    /// Every shape unreadable: None.
    #[test]
    fn unreadable_everywhere_reads_none() {
        assert_eq!(
            SelValue::<i32>::classify(vec![1, 2, 3], |_: &i32| None),
            SelValue::None
        );
    }

    /// The memo key moves on either axis.
    #[test]
    fn the_key_tracks_version_and_selection() {
        let a = SelKey {
            version: 4,
            selection: vec![(1, 10)],
        };
        let same = SelKey {
            version: 4,
            selection: vec![(1, 10)],
        };
        let edited = SelKey {
            version: 5,
            selection: vec![(1, 10)],
        };
        let reselected = SelKey {
            version: 4,
            selection: vec![(1, 11)],
        };
        assert_eq!(a, same);
        assert_ne!(a, edited, "an edit invalidates");
        assert_ne!(a, reselected, "a selection change invalidates");
    }
}
