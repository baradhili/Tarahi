//! Tables (GitHub #475, #135 wave 1): the app-side substrate with no
//! UI of its own — the ownership lookup every guard and later wave
//! resolves through, and the plain insert the wave's tests commit
//! through (the Insert ▸ Table dialog is wave 2; the plain insert is
//! the commit half, with no Macro needed for one `AddShape`).
//!
//! `table_member_group` is THE membership predicate: it walks every
//! group tree on the page, so a table nested inside an ordinary group
//! keeps its guards — membership never depends on the member being a
//! direct child of the table. The table group itself is not its own
//! member (moving / resizing the whole table stays ordinary group
//! semantics), and a shape inside a nested subgroup still resolves to
//! its enclosing table — the nearest enclosing table wins.

use super::*;

impl App {
    /// #475 S7: the container drag's carry set, partitioned — the
    /// members a container move may carry, and how many grid-owned
    /// table cells the carry set held. A cell's position belongs to
    /// its grid, so it never rides a container move: the caller moves
    /// the rest and reports the skips (the note survives the move's
    /// own apply label). Membership resolves through the one
    /// predicate, at any nesting depth; the table group itself is not
    /// its own member, so a table in the carry set moves whole.
    pub(super) fn container_drag_movers(
        &self,
        page_id: i64,
        member_ids: &[i64],
    ) -> (Vec<i64>, usize) {
        let mut movers = Vec::with_capacity(member_ids.len());
        let mut skipped = 0usize;
        for &sid in member_ids {
            if self.table_member_group(page_id, sid).is_some() {
                skipped += 1;
            } else {
                movers.push(sid);
            }
        }
        (movers, skipped)
    }

    /// The owning table of shape `sid` at ANY depth: the nearest
    /// enclosing table in `page_id`'s shape trees, `None` for a shape
    /// outside every table — including the tables themselves (moving,
    /// resizing or deleting the whole table is ordinary group
    /// semantics; only MEMBERS are grid-owned). A table inside a
    /// nested ordinary group keeps its guards, because the walk
    /// descends through groups of any depth; a table inside another
    /// table (an edge the builder never makes) resolves to the
    /// innermost one.
    #[doc(hidden)]
    #[cfg_attr(not(test), allow(dead_code))] // consumed by the guards (S4–S8) and every later wave
    pub(super) fn table_member_group(&self, page_id: i64, sid: i64) -> Option<i64> {
        let page = self.ed()?.doc.pages.iter().find(|p| p.id == page_id)?;
        fn walk(shapes: &[Shape], sid: i64, owner: Option<i64>) -> Option<i64> {
            for s in shapes {
                if s.id == sid {
                    // Found: membership is decided by the enclosing
                    // tables on the way down, not by `s` itself.
                    return owner;
                }
                let enc = if crate::table::is_table(s) {
                    Some(s.id)
                } else {
                    owner
                };
                if let Some(t) = walk(&s.sub_shapes, sid, enc) {
                    return Some(t);
                }
            }
            None
        }
        walk(&page.shapes, sid, None)
    }

    /// The plain insert (the commit half of Insert ▸ Table — the
    /// dialog is wave 2): build the group at the page's next free id
    /// block, centre its frame on the page, commit ONE `AddShape` as
    /// a single undo step (no Macro — one command is one step), and
    /// select the new table like any placement. Lanes take the
    /// documented defaults (`DEFAULT_COL_W_IN` × `DEFAULT_ROW_H_IN`),
    /// so a dropped lane row still re-derives exactly what was drawn.
    #[doc(hidden)]
    #[cfg_attr(not(test), allow(dead_code))] // the wave-2 dialog and this wave's kittest suites call it
    pub(super) fn insert_table(&mut self, rows: usize, cols: usize) {
        let Some(page_id) = self.page_id() else {
            return;
        };
        let geom = self.page_geom();
        let Some(ed) = self.ed.as_ref() else { return };
        let id = dc_core::commands::next_shape_id(&ed.doc, page_id);
        let cell_size = (
            crate::table::DEFAULT_COL_W_IN,
            crate::table::DEFAULT_ROW_H_IN,
        );
        let w = cell_size.0 * cols as f64;
        let h = cell_size.1 * rows as f64;
        // The frame's bottom-left corner for a centred placement —
        // `LocPin` is the bottom-left (the `GroupShapes` convention).
        let origin = ((geom.w_in - w) / 2.0, (geom.h_in - h) / 2.0);
        let shape = crate::table::table_shape(
            id,
            rows,
            cols,
            origin,
            cell_size,
            crate::table::CellDefaults::default(),
        );
        self.apply(dc_core::AddShape {
            page: page_id,
            parent: None,
            shape,
        });
        self.set_selection(Some((page_id, id)));
        self.sel_set = vec![(page_id, id)];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A headless app on a blank document, with the page id at hand.
    fn blank_app() -> (App, i64) {
        let ed = dc_core::Editor::new_blank();
        let page_id = ed.doc.pages[0].id;
        let mut app = App::with_doc_opt(None);
        app.ed = Some(ed);
        app.page_idx = 0;
        (app, page_id)
    }

    #[test]
    fn ownership_resolves_at_any_depth() {
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        // The inserted table is selected; its members are id+1..id+7.
        let Some((_, tid)) = app.sel else {
            panic!("the plain insert selects the new table");
        };
        let table = app
            .ed
            .as_ref()
            .unwrap()
            .doc
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .unwrap()
            .shapes
            .iter()
            .find(|s| s.id == tid)
            .unwrap()
            .clone();
        assert!(crate::table::is_table(&table), "the insert lands a table");
        assert_eq!(table.sub_shapes.len(), 6);

        // A direct member resolves to the table…
        assert_eq!(
            app.table_member_group(page_id, table.sub_shapes[0].id),
            Some(tid)
        );
        // …the table itself does NOT (whole-table moves stay group
        // semantics)…
        assert_eq!(app.table_member_group(page_id, tid), None);
        // …and neither does an id nobody carries.
        assert_eq!(app.table_member_group(page_id, 99_999), None);

        // A table nested inside an ordinary group keeps its guards:
        // group the table with a plain shape — top-level grouping
        // needs TWO members (a lone group is a no-op that fails the
        // apply), so a single-member wrap would silently leave the
        // table top-level and the assertions below would pass through
        // the table itself, never exercising the walk.
        let other = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        app.apply(dc_core::AddShape {
            page: page_id,
            parent: None,
            shape: vsdx::model::Shape {
                id: other,
                ..Default::default()
            },
        });
        let wrapper = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        assert!(
            app.apply(dc_core::commands::GroupShapes::new(
                page_id,
                vec![tid, other]
            )),
            "the wrapper groups the table and the plain shape"
        );
        let page = app
            .ed
            .as_ref()
            .unwrap()
            .doc
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .unwrap()
            .clone();
        let mut wrapped: Vec<i64> = page
            .shapes
            .iter()
            .find(|s| s.id == wrapper)
            .unwrap()
            .sub_shapes
            .iter()
            .map(|s| s.id)
            .collect();
        wrapped.sort_unstable();
        assert_eq!(
            wrapped,
            vec![other.min(tid), other.max(tid)],
            "the wrapper really contains the table"
        );
        assert_eq!(
            app.table_member_group(page_id, table.sub_shapes[3].id),
            Some(tid),
            "membership walks through the enclosing ordinary group"
        );
        // The nested table itself is still not a member of anything.
        assert_eq!(app.table_member_group(page_id, tid), None);
        // The wrapping group is not a table and its own id is nobody's
        // member either.
        assert_eq!(app.table_member_group(page_id, wrapper), None);
    }

    #[test]
    fn container_drag_partition_skips_grid_owned_members() {
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let Some((_, tid)) = app.sel else {
            panic!("the plain insert selects the new table");
        };
        // Members id+1..id+6: the carry partition skips exactly those,
        // through the one predicate (at any depth — these are direct
        // children, but the predicate is depth-free).
        let cells = [tid + 1, tid + 2, tid + 3];
        let (movers, skipped) = app.container_drag_movers(page_id, &cells);
        assert!(movers.is_empty(), "no cell rides a container move");
        assert_eq!(skipped, 3, "every cell is reported as skipped");

        // The table group itself is NOT grid-owned: a table in a
        // carry set moves whole (ordinary group semantics).
        let (movers, skipped) = app.container_drag_movers(page_id, &[tid, cells[0]]);
        assert_eq!(movers, vec![tid], "the table moves whole");
        assert_eq!(skipped, 1, "only its member was skipped");

        // Shapes outside every table pass through untouched, and
        // order is preserved for the move's own command build.
        let other = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        app.apply(dc_core::AddShape {
            page: page_id,
            parent: None,
            shape: vsdx::model::Shape {
                id: other,
                ..Default::default()
            },
        });
        let (movers, skipped) = app.container_drag_movers(page_id, &[other, cells[1], other]);
        assert_eq!(movers, vec![other, other], "non-members keep their order");
        assert_eq!(skipped, 1);
    }

    #[test]
    fn plain_insert_lands_centred_selected_and_one_undo_step() {
        let (mut app, page_id) = blank_app();
        let geom = app.page_geom();
        app.insert_table(2, 3);
        let Some((_, tid)) = app.sel else {
            panic!("the insert selects the new table");
        };
        assert!(app.sel_set == vec![(page_id, tid)], "single-selection");
        let page = app
            .ed
            .as_ref()
            .unwrap()
            .doc
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .unwrap();
        assert_eq!(
            page.shapes.iter().filter(|s| s.id == tid).count(),
            1,
            "the table lands top-level (parent: None)"
        );
        let g = |name: &str| {
            page.shapes
                .iter()
                .find(|s| s.id == tid)
                .unwrap()
                .sheet
                .cell(name)
                .and_then(|c| c.numeric())
                .unwrap()
        };
        // 3 × 0.9 × 2 lanes, centred: (8.5 − 2.7)/2, (11 − 0.7)/2 on
        // the blank page — computed from the LIVE page geom, not the
        // letter defaults.
        let w = crate::table::DEFAULT_COL_W_IN * 3.0;
        let h = crate::table::DEFAULT_ROW_H_IN * 2.0;
        assert_eq!(g("Width"), w);
        assert_eq!(g("Height"), h);
        assert_eq!(g("PinX"), (geom.w_in - w) / 2.0);
        assert_eq!(g("PinY"), (geom.h_in - h) / 2.0);
        // Lane metadata reads back exactly what was drawn (the
        // documented defaults).
        let grid = crate::table::grid(page.shapes.iter().find(|s| s.id == tid).unwrap())
            .expect("the inserted table's grid reads");
        assert_eq!(grid.row_h, vec![crate::table::DEFAULT_ROW_H_IN; 2]);
        assert_eq!(grid.col_w, vec![crate::table::DEFAULT_COL_W_IN; 3]);

        // ONE undo step: undo removes the whole table — group and all
        // six members — in a single step (no Macro, nothing half-way).
        let before = app.version;
        app.do_undo();
        let ed = app.ed.as_ref().unwrap();
        assert!(app.version != before, "the undo applied");
        let page = &ed.doc.pages.iter().find(|p| p.id == page_id).unwrap();
        assert!(
            page.shapes.iter().all(|s| s.id != tid),
            "one undo removes the whole table"
        );
        assert!(
            page.shapes
                .iter()
                .all(|s| s.sub_shapes.iter().all(|m| m.id != tid + 1)),
            "no member survives"
        );
    }

    #[test]
    fn ungroup_selection_of_a_table_reports_the_one_way_note() {
        // S8, the Arrange ▸ Ungroup arm of the break
        // (`ungroup_selection` in containers.rs): a table in the
        // selection flattens through the same `UngroupShape` — one
        // Macro step — and the one-way note rides after the apply
        // label. The context-menu arm has the kittest case in
        // tests/tables.rs; kittest does not reach the ribbon button,
        // so this arm's coverage lives here.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let Some((_, tid)) = app.sel else {
            panic!("the plain insert selects the table");
        };
        let undo0 = app.debug_undo_len();

        app.ungroup_selection();

        let status = app.debug_status().to_string();
        assert!(
            status.contains("table ungrouped"),
            "the one-way note reports the flatten: {status}"
        );
        let page = app
            .ed
            .as_ref()
            .unwrap()
            .doc
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .unwrap();
        assert!(
            page.shapes.iter().all(|s| s.id != tid),
            "the table group is gone — its grid rows with it"
        );
        for c in tid + 1..=tid + 6 {
            assert!(
                page.shapes.iter().any(|s| s.id == c),
                "cell {c} survives as a top-level rectangle"
            );
        }
        assert_eq!(
            app.debug_undo_len(),
            undo0 + 1,
            "the break is one undo step"
        );

        // Negative control: an ordinary group ungroups with the plain
        // Macro label — no table note. The restored table sits on the
        // same page, so the note's predicate is about the ungrouped
        // shape, never about the page.
        app.do_undo();
        let r1 = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        assert!(app.apply(dc_core::AddShape {
            page: page_id,
            parent: None,
            shape: vsdx::model::Shape {
                id: r1,
                ..Default::default()
            },
        }));
        let r2 = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        assert!(app.apply(dc_core::AddShape {
            page: page_id,
            parent: None,
            shape: vsdx::model::Shape {
                id: r2,
                ..Default::default()
            },
        }));
        let gid = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        assert!(
            app.apply(dc_core::commands::GroupShapes::new(page_id, vec![r1, r2])),
            "the ordinary group lands"
        );
        app.set_selection(Some((page_id, gid)));
        app.ungroup_selection();
        let status = app.debug_status().to_string();
        assert!(
            !status.contains("table ungrouped"),
            "an ordinary group breaks with its plain label: {status}"
        );
    }
}
