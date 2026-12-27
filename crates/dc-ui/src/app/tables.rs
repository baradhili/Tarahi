//! Tables (GitHub #475, #135 wave 1): the app-side substrate with no
//! UI of its own — the ownership lookup every guard and later wave
//! resolves through, the plain insert the wave's tests commit through
//! (the Insert ▸ Table dialog is wave 2; the plain insert is the
//! commit half, with no Macro needed for one `AddShape`), and the
//! resize re-sync that keeps a scaled table's lane metadata in step
//! with its members (S9) — an effectively locked axis cancelling its
//! scale (S10).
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

    /// #475 S9: the corner-resize metadata re-sync. A group resize
    /// scales every member's literal Xform — a table's cells included —
    /// and the grid's lane rows must follow that scaling or the
    /// metadata describes a grid the drawing cannot match. The walk
    /// covers the resized shape itself and every table NESTED in its
    /// subtree (a table inside a resized ordinary group included),
    /// starting from that subtree only — never every table on the
    /// page. Every lane value is the GRID READER's — an absent lane
    /// row's documented default included: `SetRowCell` materializes
    /// the row on first edit, so the reader pins the scaled value
    /// instead of re-deriving the unscaled default — and each write
    /// addresses THE ROW THE READER RESOLVES, its actual name in its
    /// actual section (a `RowH.00` spelling or a document-first
    /// section with a nonzero IX is written where it is read, never
    /// shadowed by a canonical append beside it) — but a
    /// FORMULA-owned lane is skipped (`lane_formula_owned`): the
    /// author pinned the value and it is never ours to overwrite, so
    /// the row keeps evaluating while the other lanes scale, and a
    /// written lane always parses back POSITIVE (the six-decimal house
    /// form falls back to the shortest round-trip spelling when it
    /// would round a tiny lane to zero — the reader refuses a
    /// present-but-non-positive lane, and the re-sync must never
    /// write a grid it just synchronized into unreadability; a
    /// product that UNDERFLOWS the multiply to zero is skipped
    /// outright, its old value left readable). The
    /// writes ride the resize's own Macro — one undo step reverts
    /// frame, members and metadata together. A no-op axis (the
    /// frame's guarded axis, a same-size drag) writes nothing on
    /// that axis, the same per-axis gate `scale_group_members`
    /// applies; an unreadable grid has no lane values to recompute
    /// and is left as it is. An axis with an EFFECTIVE lock (S10 —
    /// `LockWidth` / `LockHeight` on the table, any of its members,
    /// or any group between the resized root and the table, local or
    /// inherited through the shape chain) applies the SAME
    /// ownership-aware growth member scaling applied to the geometry
    /// (S12 closing round, PR #659): a locked literal kept its size
    /// (1.0 — the lanes stay, summing to the size the lock held),
    /// and a locked formula-driven frame grew by its own ratio — the
    /// lanes total the size the geometry actually took, never a
    /// uniform scale the lock prevented.
    pub(super) fn table_resize_resync(
        &self,
        page_id: i64,
        root_id: i64,
        kx: f64,
        ky: f64,
    ) -> Vec<Box<dyn dc_core::Command>> {
        const NO_SCALE: f64 = 1e-9;
        if (kx - 1.0).abs() < NO_SCALE && (ky - 1.0).abs() < NO_SCALE {
            return Vec::new();
        }
        let Some(ed) = self.ed.as_ref() else {
            return Vec::new();
        };
        let Some(page) = ed.doc.pages.iter().find(|p| p.id == page_id) else {
            return Vec::new();
        };
        let Some(root) = vsdx::model::find_shape_by_id(&page.shapes, root_id) else {
            return Vec::new();
        };
        // The resized root's instance environments (#475 S12): the
        // same pair the member walk builds, so a locked group's
        // growth below means exactly what the walk applied to the
        // geometry (PR #659 round).
        let (env_old, env_new) = dc_core::commands::scale_envs(&ed.doc, root, kx, ky);
        let mut tables = Vec::new();
        if crate::table::is_table(root) {
            // The resized root itself (the selected table): its own
            // guarded axes already arrived as no-op factors — the
            // resize's per-axis guard cancelled them upstream.
            tables.push((root, kx, ky));
        }
        subtree_tables_resync(
            &ed.doc,
            page_id,
            root,
            root,
            kx,
            ky,
            env_old.as_ref(),
            env_new.as_ref(),
            &mut tables,
        );
        let mut cmds = Vec::new();
        for (t, tkx, tky) in tables {
            let Some(g) = crate::table::grid(t) else {
                // An unreadable grid (a present-but-invalid lane, a
                // bad count) has no lane values to recompute — nothing
                // to write, nothing to guess.
                continue;
            };
            // S10, the member half: a locked cell breaks the uniform
            // scale the lanes would write — the axis keeps them. (The
            // ancestor half already cancelled the carried factor.)
            let (x_locked, y_locked) = table_member_axis_locked(&ed.doc, page_id, t);
            if (tky - 1.0).abs() >= NO_SCALE && !y_locked {
                push_lanes(t, page_id, "RowH.", &g.row_h, tky, &mut cmds);
            }
            if (tkx - 1.0).abs() >= NO_SCALE && !x_locked {
                push_lanes(t, page_id, "ColW.", &g.col_w, tkx, &mut cmds);
            }
        }
        cmds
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

/// #475 S10, the member half of the cancellation: whether an
/// EFFECTIVE Protection lock on any direct member cancels a table's
/// axis — the grid owns every cell's size, so one locked cell makes
/// the axis's uniform scale impossible and the frame, the members
/// and the lanes keep it together (the resize treats the table
/// exactly as if its own sheet carried the lock). Only the cells the
/// lanes describe participate: a direct child WITHOUT `User.Pos` (an
/// imported table can carry one) is not a grid cell, and its locks
/// are its own, never the grid's (PR #652 review).
pub(super) fn table_member_axis_locked(
    doc: &vsdx::model::Document,
    page_id: i64,
    t: &Shape,
) -> (bool, bool) {
    let (mut x, mut y) = (false, false);
    for sh in t.sub_shapes.iter() {
        if crate::table::member_pos(sh).is_none() {
            continue; // not a grid cell — not the grid's lock
        }
        let Ok(chain) = shape_chain(doc, page_id, sh.id) else {
            continue;
        };
        x |= protection_flag(doc, sh, &chain, "LockWidth");
        y |= protection_flag(doc, sh, &chain, "LockHeight");
        if x && y {
            break;
        }
    }
    (x, y)
}

/// The re-sync's walk (S9/S10): every table in the resized subtree,
/// each with the PER-AXIS factors member scaling actually applies to
/// it — the SAME recursion `scale_members_of` runs, so an effective
/// lock on ANY group between the resized root and the table (the
/// table itself, an ordinary wrapper) applies the SAME ownership-aware
/// growth here: a locked literal frame kept its geometry (1.0), and
/// a locked formula-driven frame grew by its own ratio — the lanes
/// must total the size the geometry actually took, not the size the
/// lock would have preferred (PR #659 round; before the S12 closing
/// round every lock froze the lanes wholesale). A table nested in an
/// ordinary group rides the resize with its own frame; a table
/// inside another table (an edge the builder never makes) resolves
/// innermost like the ownership walk does. The virtual (member) lock
/// rides the same growth rule for its DESCENDANT tables (S12 closing
/// round): member scaling treats a member-locked table as virtually
/// locked and grows its subtree by the same rule, so a nested table's
/// lanes follow the geometry that resulted.
#[allow(clippy::too_many_arguments)]
fn subtree_tables_resync<'a>(
    doc: &vsdx::model::Document,
    page_id: i64,
    root: &Shape,
    sh: &'a Shape,
    kx: f64,
    ky: f64,
    env_old: Option<&vsdx::formula::Env>,
    env_new: Option<&vsdx::formula::Env>,
    out: &mut Vec<(&'a Shape, f64, f64)>,
) {
    for m in &sh.sub_shapes {
        let group = m.type_.as_deref() == Some("Group");
        let (mkx, mky) = if group {
            let chain = shape_chain(doc, page_id, m.id).unwrap_or_default();
            // The same per-axis predicate the member walk resolves: a
            // Protection lock, or the table's own member lock (the
            // grid owns every cell's size — one locked cell makes the
            // axis's uniform scale impossible) — and, under it, the
            // same ownership-aware growth the member walk applied to
            // the geometry (a literal stays 1.0 by the rule itself).
            let (vx, vy) = if crate::table::is_table(m) {
                table_member_axis_locked(doc, page_id, m)
            } else {
                (false, false)
            };
            (
                if vx || protection_flag(doc, m, &chain, "LockWidth") {
                    dc_core::commands::locked_axis_growth(doc, root, m, env_old, env_new, "Width")
                } else {
                    kx
                },
                if vy || protection_flag(doc, m, &chain, "LockHeight") {
                    dc_core::commands::locked_axis_growth(doc, root, m, env_old, env_new, "Height")
                } else {
                    ky
                },
            )
        } else {
            (kx, ky)
        };
        if crate::table::is_table(m) {
            out.push((m, mkx, mky));
        }
        if group {
            subtree_tables_resync(doc, page_id, root, m, mkx, mky, env_old, env_new, out);
        }
    }
}

/// The re-sync writes for ONE axis's lanes (`prefix` carries its
/// dot — `"RowH."` / `"ColW."`): every lane the reader sees, each
/// written to THE ROW THE READER RESOLVES (`lane_row_address` — its
/// actual name in its actual section, so a `RowH.00` spelling or a
/// document-first section with a nonzero IX is written where the
/// reader reads it, never shadowed by a canonical append), except a
/// formula-owned row (never ours to overwrite) and a product that
/// is not a writable lane value — non-finite, or a positive lane
/// that underflows the multiply to zero (nothing resize_core's
/// clamps can produce for real lanes) — leaving the lane rather
/// than writing one the reader would refuse. An ABSENT lane
/// materializes the canonical name in the document-first section,
/// where a first-occurrence reader takes it.
fn push_lanes(
    t: &Shape,
    page: i64,
    prefix: &str,
    values: &[f64],
    k: f64,
    out: &mut Vec<Box<dyn dc_core::Command>>,
) {
    for (i, v) in values.iter().enumerate() {
        // The reader's first-occurrence rule is the write's
        // addressing rule too (PR review): resolve the row the grid
        // read its value from — or the canonical materialization
        // when the lane is absent.
        let (name, section_ix) = match crate::table::lane_row_address(t, prefix, i) {
            Some((ix, name)) => (name, ix),
            None => (
                format!("{prefix}{i}"),
                crate::table::user_section_ix(t).unwrap_or(0),
            ),
        };
        if crate::table::lane_formula_owned(t, &name) {
            continue;
        }
        // A writable product is positive AND finite: a non-finite
        // product is nothing resize_core's clamps can produce, and a
        // positive lane that UNDERFLOWS the multiply to zero (a
        // subnormal scaled down — finite, so a finite-only guard
        // would pass it and write "0", a present-but-non-positive
        // lane the grid reader refuses) leaves the lane unwritten,
        // its old value readable (round-2 review).
        let scaled = v * k;
        if !scaled.is_finite() || scaled <= 0.0 {
            continue;
        }
        out.push(lane_resync_cmd(page, t.id, section_ix, &name, scaled));
    }
}

/// One lane-row write for the re-sync: `SetRowCell` on the table
/// group's `User` section, addressed by the RESOLVED row's section IX
/// and its ACTUAL name (the reader's first-occurrence rule — see
/// `push_lanes`), so a missing or locally deleted lane row
/// materializes on first edit carrying the scaled value (#293's
/// un-delete semantics included).
fn lane_resync_cmd(
    page: i64,
    shape: i64,
    section_ix: i64,
    name: &str,
    v: f64,
) -> Box<dyn dc_core::Command> {
    Box::new(dc_core::SetRowCell::new(
        dc_core::Scope::Shape { page, shape },
        "User",
        section_ix,
        dc_core::commands::RowSel::Named(name.to_string()),
        "Value",
        vsdx::model::Cell::value(lane_value_string(v)),
    ))
}

/// The lane write's value string: the house six-decimal form, falling
/// back to the shortest round-trip form when six decimals would
/// round a positive lane to zero — a present-but-non-positive lane
/// is exactly the grid reader's refusal case, and the re-sync must
/// never write a grid the reader would reject (round-1 review).
fn lane_value_string(v: f64) -> String {
    let fixed = format!("{v:.6}");
    if fixed.parse::<f64>().is_ok_and(|p| p > 0.0) {
        fixed
    } else {
        // Only a positive lane rounding to zero lands here; Display
        // round-trips the value exactly (no exponent form).
        format!("{v}")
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

    /// #475 S12 closing round, CodeRabbit round 2 (the tables
    /// question): can a member-locked table grow by a formula under
    /// a wrapper resize while its lanes keep? A builder table's
    /// frame is a LOCAL LITERAL and it carries no master of its own
    /// — the growth derives from that ownership (1.0) even where the
    /// wrapper's master tree ACCIDENTALLY resolves a source for the
    /// table (the NameU-base fallback: a master sub named "Group"
    /// collides with the builder's "Group.N" naming) — so the frame
    /// and its lanes keep together.
    #[test]
    fn a_member_locked_table_keeps_its_lanes_under_a_master_backed_wrapper() {
        // The wrapper's master: a sub GROUP named "Group" whose
        // Width stretches with the master root — the formula the
        // growth must NOT follow once the table's own literal frame
        // owns the size.
        let mut mroot = vsdx::model::Shape {
            id: 1,
            type_: Some("Group".into()),
            ..vsdx::model::Shape::default()
        };
        mroot.sheet.set_cell("Width", vsdx::model::Cell::value("4"));
        mroot
            .sheet
            .set_cell("Height", vsdx::model::Cell::value("2"));
        let mut msub = vsdx::model::Shape {
            id: 2,
            type_: Some("Group".into()),
            name_u: Some("Group".into()),
            ..vsdx::model::Shape::default()
        };
        let mut stretch = vsdx::model::Cell::value("2");
        stretch.f = Some("Sheet.1!Width*0.5".into());
        msub.sheet.set_cell("Width", stretch);
        mroot.sub_shapes.push(msub);

        // The wrapper instance (master 0, 2×1) containing a builder
        // table (1 row × 2 lanes of 0.9) whose first cell locks its
        // Width — the member (virtual) lock.
        let mut iroot = vsdx::model::Shape {
            id: 10,
            type_: Some("Group".into()),
            master: Some(0),
            ..vsdx::model::Shape::default()
        };
        iroot.sheet.set_cell("Width", vsdx::model::Cell::value("2"));
        iroot
            .sheet
            .set_cell("Height", vsdx::model::Cell::value("1"));
        let mut t = crate::table::table_shape(
            20,
            1,
            2,
            (0.0, 0.0),
            (0.9, 0.35),
            crate::table::CellDefaults::default(),
        );
        t.sub_shapes[0]
            .sheet
            .set_cell("LockWidth", vsdx::model::Cell::value("1"));
        iroot.sub_shapes.push(t);
        let doc = vsdx::model::Document {
            pages: vec![vsdx::model::Page {
                id: 0,
                name: "P1".into(),
                shapes: vec![iroot],
                ..vsdx::model::Page::default()
            }],
            masters: vec![vsdx::model::Master {
                id: 0,
                name_u: Some("WrapperG".into()),
                shapes: vec![mroot],
                ..vsdx::model::Master::default()
            }],
            ..vsdx::model::Document::default()
        };

        // The wrapper's width doubles — the same virtual-lock
        // predicate the resize rides.
        let cmds = dc_core::scale_group_members_with(&doc, 0, 10, 2.0, 1.0, &|d, s| {
            if crate::table::is_table(s) {
                table_member_axis_locked(d, 0, s)
            } else {
                (false, false)
            }
        });
        let mut ed = dc_core::Editor::new(doc);
        ed.apply(dc_core::Macro::new("resize wrapper", cmds))
            .unwrap();
        let num = |sid: i64, n: &str| {
            vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, sid)
                .unwrap()
                .sheet
                .cell(n)
                .and_then(|c| c.numeric())
                .unwrap()
        };
        // The table's literal frame keeps: the walk never writes it.
        assert_eq!(num(20, "Width"), 1.8, "the literal frame keeps");
        // The lanes keep with it — every member's place and size on
        // the locked axis, not the master formula's doubling.
        assert_eq!(num(21, "PinX"), 0.0);
        assert_eq!(num(21, "Width"), 0.9);
        assert_eq!(
            num(22, "PinX"),
            0.9,
            "the second lane keeps its offset — the frame's own growth, not the master's"
        );
        assert_eq!(num(22, "Width"), 0.9);
        // The grid's lane rows are the walk's never-to-write surface
        // either way — the re-sync owns them, and it cancels under
        // the same lock.
        let table = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 20).unwrap();
        let colw1 = table
            .sheet
            .children
            .iter()
            .filter_map(|c| match c {
                vsdx::model::SheetChild::Section(s) if s.name == "User" => Some(s),
                _ => None,
            })
            .flat_map(|s| s.rows.iter())
            .find(|r| r.n.as_deref() == Some("ColW.1"))
            .and_then(|r| r.cell("Value"))
            .and_then(|c| c.numeric());
        assert_eq!(colw1, Some(0.9), "the grid row keeps its lane");
    }

    /// PR #659 round: the growth twin of the test above — the locked
    /// group's size is the master's INHERITED stretch formula (not the
    /// table's own literal), so the wrapper's doubling grows the
    /// locked frame by its formula's ratio (S12), and the lanes must
    /// total the size the geometry actually took: frame 3.6, lanes
    /// 1.8+1.8. The pre-#659 walk froze every locked axis's lanes at
    /// 1.0 — a 3.6 frame over lanes summing 1.8.
    #[test]
    fn resync_follows_a_locked_formula_groups_growth_into_the_lanes() {
        // The wrapper's master: a sub GROUP whose Width stretches with
        // the master root (Sheet.1!Width*0.5) — the locked group below
        // inherits it as its size.
        let mut mroot = vsdx::model::Shape {
            id: 1,
            type_: Some("Group".into()),
            ..vsdx::model::Shape::default()
        };
        mroot.sheet.set_cell("Width", vsdx::model::Cell::value("4"));
        mroot
            .sheet
            .set_cell("Height", vsdx::model::Cell::value("2"));
        let mut msub = vsdx::model::Shape {
            id: 2,
            type_: Some("Group".into()),
            ..vsdx::model::Shape::default()
        };
        let mut stretch = vsdx::model::Cell::value("2");
        stretch.f = Some("Sheet.1!Width*0.5".into());
        msub.sheet.set_cell("Width", stretch);
        msub.sheet.set_cell("Height", vsdx::model::Cell::value("1"));
        mroot.sub_shapes.push(msub);

        // The wrapper instance (master 0, 2×1) containing the LOCKED
        // group — inherited `F='Inh'` snapshots and a LockWidth, the
        // S12 case where the master's formula still grows the size —
        // and, inside it, a plain builder table (1 row × 2 lanes of
        // 0.9, no member lock of its own).
        let mut iroot = vsdx::model::Shape {
            id: 10,
            type_: Some("Group".into()),
            master: Some(0),
            ..vsdx::model::Shape::default()
        };
        iroot.sheet.set_cell("Width", vsdx::model::Cell::value("2"));
        iroot
            .sheet
            .set_cell("Height", vsdx::model::Cell::value("1"));
        let mut ilocked = vsdx::model::Shape {
            id: 15,
            type_: Some("Group".into()),
            master: Some(0),
            master_shape: Some(2),
            ..vsdx::model::Shape::default()
        };
        for n in ["PinX", "PinY", "Width", "Height", "LocPinX", "LocPinY"] {
            let mut c = vsdx::model::Cell::value("1");
            c.f = Some("Inh".into());
            ilocked.sheet.set_cell(n, c);
        }
        ilocked
            .sheet
            .set_cell("LockWidth", vsdx::model::Cell::value("1"));
        let t = crate::table::table_shape(
            20,
            1,
            2,
            (0.0, 0.0),
            (0.9, 0.35),
            crate::table::CellDefaults::default(),
        );
        ilocked.sub_shapes.push(t);
        iroot.sub_shapes.push(ilocked);
        let doc = vsdx::model::Document {
            pages: vec![vsdx::model::Page {
                id: 0,
                name: "P1".into(),
                shapes: vec![iroot],
                ..vsdx::model::Page::default()
            }],
            masters: vec![vsdx::model::Master {
                id: 0,
                name_u: Some("WrapperG".into()),
                shapes: vec![mroot],
                ..vsdx::model::Master::default()
            }],
            ..vsdx::model::Document::default()
        };
        let ed = dc_core::Editor::new(doc);
        let page_id = ed.doc.pages[0].id;
        let mut app = App::with_doc_opt(None);
        app.ed = Some(ed);
        app.page_idx = 0;

        // The wrapper's width doubles — the same pair of command sets
        // the resize commit rides in one Macro: member scaling first,
        // then the lane re-sync.
        let virtually = |d: &vsdx::model::Document, s: &vsdx::model::Shape| {
            if crate::table::is_table(s) {
                table_member_axis_locked(d, 0, s)
            } else {
                (false, false)
            }
        };
        let mut cmds = dc_core::scale_group_members_with(
            &app.ed.as_ref().unwrap().doc,
            0,
            10,
            2.0,
            1.0,
            &virtually,
        );
        cmds.extend(app.table_resize_resync(page_id, 10, 2.0, 1.0));
        app.ed
            .as_mut()
            .unwrap()
            .apply(dc_core::Macro::new("resize wrapper", cmds))
            .unwrap();

        // The locked frame doubled by its inherited formula (1 → 2),
        // and the member walk scaled the table's literal frame with
        // it: 1.8 → 3.6.
        assert!((num(&app, page_id, 20, "Width") - 3.6).abs() < 1e-9);
        assert!((num(&app, page_id, 22, "PinX") - 1.8).abs() < 1e-9);
        // The regression: the lanes total the frame the growth
        // produced — 1.8 + 1.8 = 3.6 — not the 0.9 + 0.9 the frozen
        // pre-#659 walk left behind.
        let (_, colw) = lanes(&app, page_id, 20);
        assert_eq!(colw.len(), 2);
        assert!(
            (colw[0] - 1.8).abs() < 1e-9 && (colw[1] - 1.8).abs() < 1e-9,
            "the lanes follow the locked group's growth: {colw:?}"
        );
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

    // ---- S9: corner-resize metadata re-sync ----

    /// One shape by id, at any depth (the resize reads nested members).
    fn shape_at(app: &App, page_id: i64, sid: i64) -> &Shape {
        let page = app
            .ed
            .as_ref()
            .unwrap()
            .doc
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .unwrap();
        vsdx::model::find_shape_by_id(&page.shapes, sid)
            .unwrap_or_else(|| panic!("shape {sid} on page {page_id}"))
    }

    fn num(app: &App, page_id: i64, sid: i64, name: &str) -> f64 {
        shape_at(app, page_id, sid)
            .sheet
            .cell(name)
            .and_then(|c| c.numeric())
            .unwrap_or_else(|| panic!("cell {name} on shape {sid}"))
    }

    /// A table's grid lanes: (row heights, column widths).
    fn lanes(app: &App, page_id: i64, sid: i64) -> (Vec<f64>, Vec<f64>) {
        let g = crate::table::grid(shape_at(app, page_id, sid)).expect("the grid reads");
        (g.row_h, g.col_w)
    }

    /// Mark one of a TOP-LEVEL table's `User` rows locally deleted
    /// (#293) — the absent-lane lever, straight on the model (test
    /// setup, not a command under test).
    fn del_user_row(app: &mut App, page_id: i64, sid: i64, name: &str) {
        let ed = app.ed.as_mut().expect("editor");
        let page = ed
            .doc
            .pages
            .iter_mut()
            .find(|p| p.id == page_id)
            .expect("page");
        let sh = page
            .shapes
            .iter_mut()
            .find(|s| s.id == sid)
            .expect("the top-level table");
        for c in sh.sheet.children.iter_mut() {
            if let vsdx::model::SheetChild::Section(sec) = c {
                if sec.name == "User" {
                    for r in sec.rows.iter_mut() {
                        if r.n.as_deref() == Some(name) {
                            r.attrs.push(("Del".into(), "1".into()));
                            return;
                        }
                    }
                }
            }
        }
        panic!("no User.{name} row on shape {sid}");
    }

    #[test]
    fn resize_resync_scales_lanes_in_the_resized_subtree_only() {
        // S9 core: the resize commit re-syncs every table in the
        // RESIZED subtree and nothing else — a second table on the
        // same page keeps its lanes verbatim (the spec's "never every
        // table on the page"), and one undo reverts frame, members
        // and metadata together.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, a) = app.sel.expect("the insert selects table A");
        app.insert_table(4, 2);
        let (_, b) = app.sel.expect("the insert selects table B");
        let member = a + 1;
        let (aw0, ah0, mw0, mh0) = (
            num(&app, page_id, a, "Width"),
            num(&app, page_id, a, "Height"),
            num(&app, page_id, member, "Width"),
            num(&app, page_id, member, "Height"),
        );
        let (bw0, bh0) = (
            num(&app, page_id, b, "Width"),
            num(&app, page_id, b, "Height"),
        );
        let (arh0, acw0) = lanes(&app, page_id, a);
        let (brh0, bcw0) = lanes(&app, page_id, b);
        let undo0 = app.debug_undo_len();

        app.set_selection(Some((page_id, a)));
        app.resize_core(|w, h| (w * 2.0, h * 1.5), None);

        assert!((num(&app, page_id, a, "Width") - aw0 * 2.0).abs() < 1e-9);
        assert!((num(&app, page_id, a, "Height") - ah0 * 1.5).abs() < 1e-9);
        assert!(
            (num(&app, page_id, member, "Width") - mw0 * 2.0).abs() < 1e-9
                && (num(&app, page_id, member, "Height") - mh0 * 1.5).abs() < 1e-9,
            "the members scaled with the frame"
        );
        let (arh1, acw1) = lanes(&app, page_id, a);
        for (v0, v1) in arh0.iter().zip(&arh1) {
            assert!(
                (v1 - v0 * 1.5).abs() < 1e-9,
                "RowH follows ky: {v0} -> {v1}"
            );
        }
        for (v0, v1) in acw0.iter().zip(&acw1) {
            assert!(
                (v1 - v0 * 2.0).abs() < 1e-9,
                "ColW follows kx: {v0} -> {v1}"
            );
        }
        // The page's other table is OUTSIDE the resized subtree —
        // frame and lanes verbatim.
        assert_eq!(
            (
                num(&app, page_id, b, "Width"),
                num(&app, page_id, b, "Height")
            ),
            (bw0, bh0)
        );
        assert_eq!(lanes(&app, page_id, b), (brh0, bcw0));
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");

        // One undo reverts frame, members AND metadata together.
        app.do_undo();
        assert!((num(&app, page_id, a, "Width") - aw0).abs() < 1e-9);
        assert!((num(&app, page_id, member, "Width") - mw0).abs() < 1e-9);
        assert_eq!(lanes(&app, page_id, a), (arh0, acw0));
    }

    #[test]
    fn resize_resync_pins_absent_lanes_and_skips_a_noop_axis() {
        // The lane values are the GRID READER's: an absent lane (a
        // locally deleted row — the reader substitutes the documented
        // default) materializes at the SCALED value, so the grid
        // stays in step with the scaled members instead of re-deriving
        // the unscaled default. A no-op axis (the width kept) writes
        // nothing on that axis — an absent ColW row stays absent.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        del_user_row(&mut app, page_id, t, "RowH.0");
        del_user_row(&mut app, page_id, t, "ColW.0");
        let (rh0, cw0) = lanes(&app, page_id, t);
        assert_eq!(
            rh0,
            vec![
                crate::table::DEFAULT_ROW_H_IN,
                crate::table::DEFAULT_ROW_H_IN
            ]
        );
        assert_eq!(
            cw0,
            vec![
                crate::table::DEFAULT_COL_W_IN,
                crate::table::DEFAULT_COL_W_IN,
                crate::table::DEFAULT_COL_W_IN
            ]
        );
        let undo0 = app.debug_undo_len();

        app.resize_core(|w, h| (w, h * 2.0), None);

        // The height axis scaled: the absent lane materialized at the
        // scaled default, the present one at its scaled value.
        let (rh1, cw1) = lanes(&app, page_id, t);
        assert_eq!(
            rh1,
            vec![
                crate::table::DEFAULT_ROW_H_IN * 2.0,
                crate::table::DEFAULT_ROW_H_IN * 2.0
            ],
            "both row lanes read the scaled height"
        );
        // The width axis is a no-op: the column lanes keep reading the
        // default — nothing was materialized on that axis.
        assert_eq!(cw1, cw0);
        // PR review nitpick: the value-only assert above cannot tell
        // a materialized default from a truly untouched row — pin
        // that the deleted ColW.0 row is STILL locally deleted, so
        // the reader's absent-lane default stays live for it.
        assert!(
            user_rows(&app, page_id, t)
                .into_iter()
                .find(|(_, n, _)| n.as_deref() == Some("ColW.0"))
                .is_some_and(|(_, _, del)| del),
            "ColW.0 stays locally deleted — the unchanged axis writes nothing"
        );
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");

        // Undo restores the PRE-resize view: the materialized lane row
        // goes back to locally deleted, the frame to its old height.
        app.do_undo();
        assert_eq!(lanes(&app, page_id, t), (rh0, cw0));
    }

    /// Pin a lane row's Value cell with a formula (its cached V stays
    /// — the reader keeps reading it) — the formula-owned-lane lever,
    /// straight on the model (test setup, not a command under test).
    fn set_lane_formula(app: &mut App, page_id: i64, sid: i64, name: &str, f: &str) {
        let ed = app.ed.as_mut().expect("editor");
        let page = ed
            .doc
            .pages
            .iter_mut()
            .find(|p| p.id == page_id)
            .expect("page");
        let sh = page
            .shapes
            .iter_mut()
            .find(|s| s.id == sid)
            .expect("the top-level table");
        for c in sh.sheet.children.iter_mut() {
            if let vsdx::model::SheetChild::Section(sec) = c {
                if sec.name == "User" {
                    for r in sec.rows.iter_mut() {
                        if r.n.as_deref() == Some(name) && !r.is_deleted() {
                            for (n, cell) in r.cells.iter_mut() {
                                if n == "Value" {
                                    cell.f = Some(f.to_string());
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
        panic!("no User.{name} row on shape {sid}");
    }

    #[test]
    fn resize_resync_leaves_formula_owned_lanes_alone() {
        // Round-1 review finding, fixed: a lane row whose Value cell
        // carries a real formula (readable through its cached V) is
        // never the re-sync's to overwrite — `set_row_cell` replaces
        // the slot wholesale, so a write would destroy the formula
        // silently. The guarded lane keeps its pinned value; the
        // other lanes scale; the resize itself commits (the lane is
        // SKIPPED, not written — a refused macro child would abort
        // the whole resize, #172).
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        set_lane_formula(&mut app, page_id, t, "RowH.0", "GUARD(0.35 in)");
        let h0 = num(&app, page_id, t, "Height");
        let (_, cw0) = lanes(&app, page_id, t);
        let undo0 = app.debug_undo_len();

        app.resize_core(|w, h| (w * 1.5, h * 2.0), None);

        assert!(
            (num(&app, page_id, t, "Height") - h0 * 2.0).abs() < 1e-9,
            "the resize itself commits — nothing is refused"
        );
        let (rh1, cw1) = lanes(&app, page_id, t);
        assert_eq!(
            rh1[0], 0.35,
            "the formula-owned lane keeps its pinned value"
        );
        assert!(
            (rh1[1] - 0.35 * 2.0).abs() < 1e-9,
            "the free lane scales: {} -> {}",
            0.35,
            rh1[1]
        );
        for (v0, v1) in cw0.iter().zip(&cw1) {
            assert!((v1 - v0 * 1.5).abs() < 1e-9, "the column lanes scale");
        }
        assert!(
            crate::table::lane_formula_owned(shape_at(&app, page_id, t), "RowH.0"),
            "the formula survives verbatim"
        );
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");
        // Undo restores the free lane; the guarded lane was never
        // written.
        app.do_undo();
        assert_eq!(lanes(&app, page_id, t).0, vec![0.35, 0.35]);
    }

    /// Overwrite a lane row's Value cell text — the tiny-lane lever,
    /// straight on the model (test setup, not a command under test).
    fn set_lane_value(app: &mut App, page_id: i64, sid: i64, name: &str, v: &str) {
        let ed = app.ed.as_mut().expect("editor");
        let page = ed
            .doc
            .pages
            .iter_mut()
            .find(|p| p.id == page_id)
            .expect("page");
        let sh = page
            .shapes
            .iter_mut()
            .find(|s| s.id == sid)
            .expect("the top-level table");
        for c in sh.sheet.children.iter_mut() {
            if let vsdx::model::SheetChild::Section(sec) = c {
                if sec.name == "User" {
                    for r in sec.rows.iter_mut() {
                        if r.n.as_deref() == Some(name) && !r.is_deleted() {
                            for (n, cell) in r.cells.iter_mut() {
                                if n == "Value" {
                                    cell.v = Some(v.to_string());
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
        panic!("no User.{name} row on shape {sid}");
    }

    #[test]
    fn resize_resync_never_rounds_a_lane_to_zero() {
        // Round-1b review finding, fixed: a tiny positive lane scaled
        // by a deep shrink would have formatted to "0.000000" — a
        // present-but-non-positive lane, the grid reader's refusal
        // case, poisoning the very grid the re-sync exists to keep
        // readable. The write falls back to a precision that keeps
        // the lane positive.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        set_lane_value(&mut app, page_id, t, "ColW.0", "0.000001");
        let w0 = num(&app, page_id, t, "Width");
        let undo0 = app.debug_undo_len();

        // Shrink to the resize's floor: kx = 0.05 / w0.
        app.resize_core(|_w, h| (0.05, h), None);

        // The grid still reads — without the fix, the ColW.0 write
        // rounded the scaled tiny lane to zero and refused the grid.
        let (_, cw1) = lanes(&app, page_id, t);
        assert!(
            cw1[0] > 0.0 && (cw1[0] / 1e-6 - 0.05 / w0).abs() < 1e-3,
            "the tiny lane stays positive and scaled: {}",
            cw1[0]
        );
        // The ordinary lanes keep positive six-decimal values.
        for v in &cw1[1..] {
            assert!(*v > 0.0, "an ordinary lane stays positive: {v}");
        }
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");
    }

    #[test]
    fn resize_resync_skips_a_lane_that_underflows_to_zero() {
        // Round-2 review finding, fixed: a subnormal lane scaled by a
        // shrink UNDERFLOWS the multiply to exactly zero — finite, so
        // a finite-only guard would schedule the write and produce
        // "0", a present-but-non-positive lane the grid reader
        // refuses. The product must be positive: an underflowing lane
        // is skipped and keeps its old, readable value.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        let tiny = f64::from_bits(1); // the smallest positive f64
        set_lane_value(&mut app, page_id, t, "ColW.0", &format!("{tiny:e}"));
        let (_, cw0) = lanes(&app, page_id, t);
        assert_eq!(cw0[0], tiny, "the subnormal lane reads");
        let undo0 = app.debug_undo_len();

        // Halve the frame: 2.7 -> 1.35, kx = 0.5 exactly — tiny * 0.5
        // sits on the round-to-even midpoint below the smallest
        // subnormal and underflows to zero; the ordinary lanes scale
        // exactly.
        app.resize_core(|_w, h| (1.35, h), None);

        let (_, cw1) = lanes(&app, page_id, t);
        assert_eq!(
            cw1[0], tiny,
            "the underflowing lane keeps its old readable value"
        );
        for (v0, v1) in cw0[1..].iter().zip(&cw1[1..]) {
            assert!((v1 - v0 * 0.5).abs() < 1e-9, "the ordinary lanes scale");
        }
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");
    }

    /// Every User row as (section IX, row name, locally deleted), in
    /// document order — the addressing assertions' reader.
    fn user_rows(app: &App, page_id: i64, sid: i64) -> Vec<(i64, Option<String>, bool)> {
        shape_at(app, page_id, sid)
            .sheet
            .children
            .iter()
            .filter_map(|c| match c {
                vsdx::model::SheetChild::Section(s) if s.name == "User" => Some(
                    s.rows
                        .iter()
                        .map(|r| (s.ix, r.n.clone(), r.is_deleted()))
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .flatten()
            .collect()
    }

    /// Rename a User row — the reader's lenient lane spelling lever
    /// (`RowH.00` parses as lane zero).
    fn rename_user_row(app: &mut App, page_id: i64, sid: i64, from: &str, to: &str) {
        let ed = app.ed.as_mut().expect("editor");
        let page = ed
            .doc
            .pages
            .iter_mut()
            .find(|p| p.id == page_id)
            .expect("page");
        let sh = page
            .shapes
            .iter_mut()
            .find(|s| s.id == sid)
            .expect("the top-level table");
        for c in sh.sheet.children.iter_mut() {
            if let vsdx::model::SheetChild::Section(sec) = c {
                if sec.name == "User" {
                    for r in sec.rows.iter_mut() {
                        if r.n.as_deref() == Some(from) && !r.is_deleted() {
                            r.n = Some(to.to_string());
                            return;
                        }
                    }
                }
            }
        }
        panic!("no User.{from} row on shape {sid}");
    }

    /// The S2 multi-section shape as a lever: the document-FIRST User
    /// section takes a NONZERO IX, and an EMPTY User section takes
    /// IX 0 after it. The reader resolves from the document-first
    /// section whatever its IX.
    fn demote_user_section_ix(app: &mut App, page_id: i64, sid: i64) {
        let ed = app.ed.as_mut().expect("editor");
        let page = ed
            .doc
            .pages
            .iter_mut()
            .find(|p| p.id == page_id)
            .expect("page");
        let sh = page
            .shapes
            .iter_mut()
            .find(|s| s.id == sid)
            .expect("the top-level table");
        for c in sh.sheet.children.iter_mut() {
            if let vsdx::model::SheetChild::Section(sec) = c {
                if sec.name == "User" {
                    sec.ix = 1;
                    break;
                }
            }
        }
        sh.sheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: "User".into(),
                ix: 0,
                ..vsdx::model::Section::default()
            }));
    }

    #[test]
    fn resize_resync_writes_the_row_the_reader_resolves() {
        // PR review finding, fixed: the reader's suffix parse is
        // lenient — `RowH.00` is lane zero — so the write must target
        // the row under its OWN spelling. The first cut wrote the
        // canonical `RowH.0` name: SetRowCell would append a second
        // row the reader never takes (first occurrence wins), and the
        // metadata would silently fail to follow the resize.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        rename_user_row(&mut app, page_id, t, "RowH.0", "RowH.00");
        let undo0 = app.debug_undo_len();

        app.resize_core(|w, h| (w, h * 2.0), None);

        // The write took effect on the RENAMED row — the reader now
        // sees the scaled value (with the shadow-append bug it would
        // still read 0.35).
        let (rh1, _) = lanes(&app, page_id, t);
        assert_eq!(rh1, vec![0.7, 0.7], "the reader's row carries the scale");
        // And nothing was appended under the canonical spelling.
        assert!(
            !user_rows(&app, page_id, t)
                .iter()
                .any(|(_, n, _)| n.as_deref() == Some("RowH.0")),
            "no canonical RowH.0 shadow row beside RowH.00"
        );
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");
    }

    #[test]
    fn resize_resync_writes_the_section_the_reader_resolves() {
        // PR review finding (its "unverified" half confirmed against
        // the S2 suite's own multi-section shape): the reader takes
        // the document-FIRST User section whatever its IX — the first
        // cut hardcoded IX 0, so with the real rows in a doc-first
        // IX=1 section the write landed in the empty IX=0 section (a
        // row the reader never takes), and the formula check
        // inspected a different row than the write hit.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        demote_user_section_ix(&mut app, page_id, t);
        // A formula on the doc-first section's RowH.1: the ownership
        // check must inspect THAT row and skip it, whatever IX the
        // write would target.
        set_lane_formula(&mut app, page_id, t, "RowH.1", "GUARD(0.35 in)");
        let undo0 = app.debug_undo_len();

        app.resize_core(|w, h| (w, h * 2.0), None);

        // Lane 0 scaled through the doc-first section; the
        // formula-owned lane 1 keeps its pinned value.
        let (rh1, _) = lanes(&app, page_id, t);
        assert_eq!(
            rh1,
            vec![0.7, 0.35],
            "the free lane scaled in the reader's section, the guarded one untouched"
        );
        // The empty IX=0 section gained nothing — no shadow row, no
        // materialized anything.
        assert!(
            user_rows(&app, page_id, t)
                .iter()
                .all(|(ix, _, _)| *ix == 1),
            "every User row still lives in the doc-first IX=1 section"
        );
        // The formula survived on the row the reader takes.
        assert!(crate::table::lane_formula_owned(
            shape_at(&app, page_id, t),
            "RowH.1"
        ));
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");
    }

    // ---- S10: effective-lock axis cancellation ----

    #[test]
    fn resize_resync_cancels_a_locked_axis() {
        // S10: a table nested in a resized ordinary group, its width
        // effectively locked — member scaling keeps the locked frame's
        // Width, so scaled ColW lanes would describe a grid the
        // geometry cannot match. The locked axis keeps its lanes
        // verbatim (still summing to the size the lock held); the
        // free axis re-syncs.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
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
            app.apply(dc_core::commands::GroupShapes::new(page_id, vec![t, other])),
            "the wrapper groups the table and the plain shape"
        );
        app.set_protection_for_test(page_id, t, "LockWidth", true);
        let (tw0, th0) = (
            num(&app, page_id, t, "Width"),
            num(&app, page_id, t, "Height"),
        );
        let member = t + 1;
        let (mw0, mh0) = (
            num(&app, page_id, member, "Width"),
            num(&app, page_id, member, "Height"),
        );
        let (rh0, cw0) = lanes(&app, page_id, t);
        let undo0 = app.debug_undo_len();

        app.set_selection(Some((page_id, wrapper)));
        app.resize_core(|w, h| (w * 2.0, h * 1.5), None);

        // Member scaling kept the locked frame's Width; the free axis
        // scaled — the premise the cancellation keys on.
        assert_eq!(
            num(&app, page_id, t, "Width"),
            tw0,
            "the locked frame keeps its width"
        );
        assert!(
            (num(&app, page_id, t, "Height") - th0 * 1.5).abs() < 1e-9,
            "the free axis still scales"
        );
        // The axis cancels for the members too (the review round's
        // check): the locked frame's cells keep their widths while
        // their heights scale with the free axis — frame, members and
        // lanes all agree the axis never scaled.
        assert_eq!(
            num(&app, page_id, member, "Width"),
            mw0,
            "a cell of the locked frame keeps its width"
        );
        assert!((num(&app, page_id, member, "Height") - mh0 * 1.5).abs() < 1e-9);
        let (rh1, cw1) = lanes(&app, page_id, t);
        assert_eq!(cw1, cw0, "the locked axis keeps its lanes verbatim");
        for (v0, v1) in rh0.iter().zip(&rh1) {
            assert!((v1 - v0 * 1.5).abs() < 1e-9, "the free lanes scale");
        }
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");

        // Undo restores the scaled free axis (the locked one was
        // never written).
        app.do_undo();
        assert_eq!(lanes(&app, page_id, t), (rh0, cw0));
    }

    #[test]
    fn resize_resync_cancels_an_axis_a_member_locks() {
        // PR #652 review finding, fixed: a member lock cancels the
        // axis for the WHOLE table, not just its lane writes — the
        // grid owns every cell's size, so one locked cell makes the
        // axis's uniform scale impossible and the frame, the members
        // and the lanes keep it together (the first cut scaled the
        // frame and the unlocked cells while freezing the lanes,
        // leaving the metadata describing a grid that no longer
        // existed).
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        let member = t + 1;
        let free_member = t + 2;
        app.set_protection_for_test(page_id, member, "LockWidth", true);
        let (mw0, mh0) = (
            num(&app, page_id, member, "Width"),
            num(&app, page_id, member, "Height"),
        );
        let (fw0, fh0) = (
            num(&app, page_id, free_member, "Width"),
            num(&app, page_id, free_member, "Height"),
        );
        let (tw0, th0) = (
            num(&app, page_id, t, "Width"),
            num(&app, page_id, t, "Height"),
        );
        let (rh0, cw0) = lanes(&app, page_id, t);
        let undo0 = app.debug_undo_len();

        app.resize_core(|w, h| (w * 2.0, h * 1.5), None);

        // The locked axis cancels everywhere in the table: the frame
        // keeps its width, the LOCKED member and the FREE members
        // keep theirs — no mixed scaling — and the lanes match what
        // the geometry kept.
        assert_eq!(num(&app, page_id, t, "Width"), tw0, "the frame keeps width");
        assert_eq!(num(&app, page_id, member, "Width"), mw0);
        assert_eq!(
            num(&app, page_id, free_member, "Width"),
            fw0,
            "a free member keeps width too — the axis cancelled whole"
        );
        // The free axis scales everywhere: frame, members, lanes.
        assert!((num(&app, page_id, t, "Height") - th0 * 1.5).abs() < 1e-9);
        assert!((num(&app, page_id, member, "Height") - mh0 * 1.5).abs() < 1e-9);
        assert!((num(&app, page_id, free_member, "Height") - fh0 * 1.5).abs() < 1e-9);
        let (rh1, cw1) = lanes(&app, page_id, t);
        assert_eq!(cw1, cw0, "the member-locked axis keeps its lanes");
        for (v0, v1) in rh0.iter().zip(&rh1) {
            assert!((v1 - v0 * 1.5).abs() < 1e-9, "the free lanes scale");
        }
        // The kept lanes still sum to the kept frame — the coherence
        // the cancellation exists for.
        assert!(
            (cw1.iter().sum::<f64>() - num(&app, page_id, t, "Width")).abs() < 1e-6,
            "lanes and frame agree"
        );
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");
    }

    #[test]
    fn resize_resync_cancels_an_axis_a_nested_member_locks() {
        // PR #652 review, the nested half: a table inside a resized
        // ordinary group with ONE locked cell — the virtual-lock
        // predicate threads the member lock through the member walk,
        // so the nested table behaves exactly as if its own frame
        // carried the lock.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        app.set_protection_for_test(page_id, t + 1, "LockWidth", true);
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
            app.apply(dc_core::commands::GroupShapes::new(page_id, vec![t, other])),
            "the wrapper groups the table and the plain shape"
        );
        let free_member = t + 2;
        let (tw0, th0) = (
            num(&app, page_id, t, "Width"),
            num(&app, page_id, t, "Height"),
        );
        let (fw0, fh0) = (
            num(&app, page_id, free_member, "Width"),
            num(&app, page_id, free_member, "Height"),
        );
        let (ww0, wh0) = (
            num(&app, page_id, wrapper, "Width"),
            num(&app, page_id, wrapper, "Height"),
        );
        let (rh0, cw0) = lanes(&app, page_id, t);
        let undo0 = app.debug_undo_len();

        app.set_selection(Some((page_id, wrapper)));
        app.resize_core(|w, h| (w * 2.0, h * 1.5), None);

        // The wrapper scaled on both axes; the nested member-locked
        // table kept its whole horizontal geometry — frame, free
        // cells — and its lanes with it.
        assert!(
            (num(&app, page_id, wrapper, "Width") - ww0 * 2.0).abs() < 1e-6
                && (num(&app, page_id, wrapper, "Height") - wh0 * 1.5).abs() < 1e-6,
            "the wrapper grew on both axes"
        );
        assert_eq!(num(&app, page_id, t, "Width"), tw0, "the frame keeps width");
        assert_eq!(
            num(&app, page_id, free_member, "Width"),
            fw0,
            "a free member keeps width — the axis cancelled whole"
        );
        assert!((num(&app, page_id, t, "Height") - th0 * 1.5).abs() < 1e-9);
        assert!((num(&app, page_id, free_member, "Height") - fh0 * 1.5).abs() < 1e-9);
        let (rh1, cw1) = lanes(&app, page_id, t);
        assert_eq!(cw1, cw0, "the member-locked axis keeps its lanes");
        for (v0, v1) in rh0.iter().zip(&rh1) {
            assert!((v1 - v0 * 1.5).abs() < 1e-9, "the free lanes scale");
        }
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");
    }

    #[test]
    fn resize_resync_cancels_a_nested_tables_axis_a_member_locks() {
        // S12 closing round: the virtual (member) lock threads to the
        // tables NESTED in the locked one — member scaling treats a
        // member-locked table as virtually locked for its whole
        // subtree, and the lane walk must agree: a nested table's
        // lanes never scale out from under the geometry that kept.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        // A nested table U inside T (an edge the builder never makes —
        // the ownership walk resolves innermost, and so does this one).
        let u = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        let u_shape = crate::table::table_shape(
            u,
            2,
            2,
            (0.0, 0.0),
            (
                crate::table::DEFAULT_COL_W_IN,
                crate::table::DEFAULT_ROW_H_IN,
            ),
            crate::table::CellDefaults::default(),
        );
        assert!(
            app.apply(dc_core::AddShape {
                page: page_id,
                parent: Some(t),
                shape: u_shape,
            }),
            "the nested table lands inside T"
        );
        // ONE locked grid cell on T: the whole x axis is virtually
        // locked, T's subtree included.
        app.set_protection_for_test(page_id, t + 1, "LockWidth", true);
        // The resized root: an ordinary group around T and a free shape.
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
            app.apply(dc_core::commands::GroupShapes::new(page_id, vec![t, other])),
            "the wrapper groups the table and the plain shape"
        );
        let (tw0, uw0) = (
            num(&app, page_id, t, "Width"),
            num(&app, page_id, u, "Width"),
        );
        let (_, t_cw0) = lanes(&app, page_id, t);
        let (u_rh0, u_cw0) = lanes(&app, page_id, u);
        let undo0 = app.debug_undo_len();

        app.set_selection(Some((page_id, wrapper)));
        app.resize_core(|w, h| (w * 2.0, h * 1.5), None);

        // The nested table's whole horizontal geometry kept — frame
        // AND lanes together (the member half kept T's own lanes; the
        // ancestor half threads the virtual lock through to U).
        assert_eq!(num(&app, page_id, t, "Width"), tw0, "T's frame keeps width");
        assert_eq!(
            num(&app, page_id, u, "Width"),
            uw0,
            "the nested table keeps width"
        );
        let (_, t_cw1) = lanes(&app, page_id, t);
        assert_eq!(t_cw1, t_cw0, "T's own lanes keep (the member half)");
        let (u_rh1, u_cw1) = lanes(&app, page_id, u);
        assert_eq!(
            u_cw1, u_cw0,
            "the nested table's lanes keep — the walk cancels through the virtual lock"
        );
        for (v0, v1) in u_rh0.iter().zip(&u_rh1) {
            assert!(
                (v1 - v0 * 1.5).abs() < 1e-9,
                "the nested table's free lanes scale"
            );
        }
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");
    }

    #[test]
    fn resize_resync_cancels_an_axis_an_ancestor_locks() {
        // Round-2 review finding, fixed: the walk carries the SAME
        // per-axis factors member scaling applies — an effective lock
        // on an ordinary group BETWEEN the resized root and the table
        // cancels the axis for the table's lanes too (the first cut
        // re-applied the raw kx to every collected table, scaling
        // lanes against geometry the lock had kept).
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        // The locked intermediate group: {table, other1}.
        let other1 = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        app.apply(dc_core::AddShape {
            page: page_id,
            parent: None,
            shape: vsdx::model::Shape {
                id: other1,
                ..Default::default()
            },
        });
        let locked = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        assert!(
            app.apply(dc_core::commands::GroupShapes::new(
                page_id,
                vec![t, other1]
            )),
            "the locked group holds the table"
        );
        app.set_protection_for_test(page_id, locked, "LockWidth", true);
        // The resized wrapper: {locked group, other2}.
        let other2 = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        app.apply(dc_core::AddShape {
            page: page_id,
            parent: None,
            shape: vsdx::model::Shape {
                id: other2,
                ..Default::default()
            },
        });
        let wrapper = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        assert!(
            app.apply(dc_core::commands::GroupShapes::new(
                page_id,
                vec![locked, other2]
            )),
            "the wrapper holds the locked group"
        );
        let member = t + 1;
        let (mw0, mh0) = (
            num(&app, page_id, member, "Width"),
            num(&app, page_id, member, "Height"),
        );
        let (rh0, cw0) = lanes(&app, page_id, t);
        let undo0 = app.debug_undo_len();

        app.set_selection(Some((page_id, wrapper)));
        app.resize_core(|w, h| (w * 2.0, h * 1.5), None);

        // The premise: the ancestor lock kept the whole subtree's
        // horizontal geometry (frame and cells alike).
        assert_eq!(num(&app, page_id, member, "Width"), mw0);
        assert!((num(&app, page_id, member, "Height") - mh0 * 1.5).abs() < 1e-9);
        let (rh1, cw1) = lanes(&app, page_id, t);
        assert_eq!(
            cw1, cw0,
            "the ancestor-locked axis keeps its lanes — geometry and metadata agree"
        );
        for (v0, v1) in rh0.iter().zip(&rh1) {
            assert!((v1 - v0 * 1.5).abs() < 1e-9, "the free lanes scale");
        }
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");

        app.do_undo();
        assert_eq!(lanes(&app, page_id, t), (rh0, cw0));
    }

    /// Park a plain shape (no `User.Pos`) as a DIRECT child of a
    /// top-level shape — the imported-table non-cell-child lever,
    /// straight on the model (test setup, not a command under test).
    fn add_plain_child(app: &mut App, page_id: i64, parent: i64) -> i64 {
        let id = dc_core::commands::next_shape_id(&app.ed.as_ref().unwrap().doc, page_id);
        let ed = app.ed.as_mut().expect("editor");
        let page = ed
            .doc
            .pages
            .iter_mut()
            .find(|p| p.id == page_id)
            .expect("page");
        let sh = page
            .shapes
            .iter_mut()
            .find(|s| s.id == parent)
            .expect("the top-level parent");
        sh.sub_shapes.push(vsdx::model::Shape {
            id,
            ..Default::default()
        });
        id
    }

    #[test]
    fn a_non_cell_childs_lock_does_not_cancel_the_lanes() {
        // PR #652 review (minor), fixed: only the cells the lanes
        // describe — `User.Pos` carriers — participate in the
        // member-lock predicate. An imported table can carry a direct
        // child with no grid position; its lock is its own, never the
        // grid's, so the resize (and the lane re-sync with it) scales
        // right past it.
        let (mut app, page_id) = blank_app();
        app.insert_table(2, 3);
        let (_, t) = app.sel.expect("the insert selects the table");
        let child = add_plain_child(&mut app, page_id, t);
        assert!(
            crate::table::member_pos(shape_at(&app, page_id, child)).is_none(),
            "the plain child carries no grid position"
        );
        app.set_protection_for_test(page_id, child, "LockWidth", true);
        let (tw0, th0) = (
            num(&app, page_id, t, "Width"),
            num(&app, page_id, t, "Height"),
        );
        let (rh0, cw0) = lanes(&app, page_id, t);
        let undo0 = app.debug_undo_len();

        app.resize_core(|w, h| (w * 2.0, h), None);

        assert!(
            (num(&app, page_id, t, "Width") - tw0 * 2.0).abs() < 1e-9,
            "the frame scales — the non-cell lock never cancelled it"
        );
        assert_eq!(
            num(&app, page_id, t, "Height"),
            th0,
            "the y axis was a no-op"
        );
        let (rh1, cw1) = lanes(&app, page_id, t);
        assert_eq!(rh1, rh0, "the no-op axis writes nothing");
        for (v0, v1) in cw0.iter().zip(&cw1) {
            assert!(
                (v1 - v0 * 2.0).abs() < 1e-9,
                "the lanes scale past the lock"
            );
        }
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");
    }
}
