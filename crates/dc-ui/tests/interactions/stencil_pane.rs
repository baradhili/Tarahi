//! The stencil pane: multiple open stencils, more-shapes, master-drop import, thumbnails, search, the builtin catalog, and quick shapes.

use super::*;

fn synth_stencil(dir: &std::path::Path, stem: &str, masters: &[(&str, i64)]) -> std::path::PathBuf {
    synth_stencil_opts(dir, stem, masters, &[])
}

/// Scroll the stencil pane until `key`'s cell is on screen, returning
/// its current rect (#143: deep grids — the document entry's full set,
/// a stencil's non-head masters — sit below the fold).
fn reveal_stencil_cell(
    h: &mut egui_kittest::Harness<'_, App>,
    key: (dc_ui::stencil::StencilId, i64),
) -> egui::Rect {
    let mut wheels = 0;
    loop {
        let cell = h
            .state()
            .debug_master_cells()
            .into_iter()
            .find(|(k, _)| *k == key)
            .map(|(_, r)| r)
            .unwrap_or_else(|| panic!("cell {key:?} in the stencil pane"));
        if cell.center().y < 760.0 {
            return cell;
        }
        wheels += 1;
        assert!(wheels < 80, "pane never scrolled {key:?} into view");
        h.hover_at(egui::pos2(80.0, 400.0));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run_steps(3);
    }
}

// ------------------------------------------------------------------
// GitHub #96: live drag feedback.

/// During a move drag the shape itself follows the cursor — live
/// layer ghosts, never a re-raster — replacing the old dashed-only
/// preview (which drew at inch coordinates as pixels and was
/// invisible). The ghost must disappear when the release commits the
/// move exactly where the ghost showed.
#[test]
fn drag_moves_the_shape_live_under_the_cursor() {
    let mut h = harness_with_blank();
    h.run();
    let (master, _) = h.state().debug_master_cells()[0];
    let (page, shape) = place_master(&mut h, master.1);
    h.run();
    // Select the placed shape (placement may not carry selection).
    let r = h.state().debug_shape_screen_rect(shape).expect("placed");
    click_at(&mut h, r.center(), egui::PointerButton::Primary);
    assert_eq!(h.state().debug_sel(), Some((page, shape)));
    let from = r.center();
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(from);
    h.event(b(from, true));
    h.run(); // press frame arms the drag
    h.hover_at(from + egui::vec2(60.0, -40.0));
    h.run(); // mid-gesture frame
    assert_eq!(
        h.state().debug_drag_ghosts_for_test(),
        1,
        "the dragged shape must ghost live under the cursor (#96)"
    );
    // The ghost IS the live preview (snap included) — remember where
    // it showed, the release must land exactly there (#96; #283
    // review: the raw-pixel-delta form drifted when the scrollbar
    // bands moved the fit bucket and the drag's snap aligned).
    let ghost = h
        .state()
        .debug_drag_ghost_rect_for_test()
        .expect("ghost rect");
    ctx_menu_snapshot(&mut h, "dc_ui_drag_live_feedback");
    h.event(b(from + egui::vec2(60.0, -40.0), false));
    h.run();
    assert_eq!(
        h.state().debug_drag_ghosts_for_test(),
        0,
        "ghosts vanish once the release commits"
    );
    let r2 = h
        .state()
        .debug_shape_screen_rect(shape)
        .expect("after move");
    assert!(
        (r2.center().x - ghost.center().x).abs() <= 1.5
            && (r2.center().y - ghost.center().y).abs() <= 1.5,
        "the shape must land where the ghost showed: {:?} vs {:?}",
        r2.center(),
        ghost.center()
    );
}

#[test]
fn stencil_pane_lists_multiple_open_stencils_independently() {
    use dc_ui::stencil::StencilId;
    let mut h = harness_with_blank();
    h.run();
    let doc_cells = h.state().debug_master_cells().len();
    assert!(doc_cells > 0, "blank template exposes starter masters");
    let tmp = tempfile::tempdir().unwrap();
    // Two synthetic stencils whose master ids deliberately collide —
    // pane identity must be (stencil, master), never a bare id (#82).
    let a = synth_stencil(tmp.path(), "alpha", &[("Square", 1), ("Circle", 2)]);
    let b = synth_stencil(tmp.path(), "beta", &[("Star", 1), ("Arrow", 2)]);
    h.state_mut().open_stencil_for_test(&a);
    h.state_mut().open_stencil_for_test(&b);
    h.run();

    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries.len(), 2, "two open stencils listed");
    assert_eq!(entries[0], ("alpha".to_string(), true), "opened expanded");
    assert_eq!(
        entries[1],
        ("beta".to_string(), true),
        "second entry below the first"
    );

    let count = |h: &Harness<'_, App>, which: StencilId| {
        h.state()
            .debug_master_cells()
            .iter()
            .filter(|(k, _)| k.0 == which)
            .count()
    };
    // Quick Shapes (#88) leads the pane and — with the document entry
    // unpinned (#102) — is the only place the document's masters
    // appear: its head masters, once. Each synth stencil is under the
    // per-source cap, so its whole set joins quick as well as its
    // own entry.
    assert_eq!(
        count(&h, StencilId::Document),
        6,
        "doc head masters in Quick Shapes only (no pinned document entry, #102)"
    );
    assert_eq!(
        count(&h, StencilId::Open(0)),
        4,
        "alpha twice (quick + entry)"
    );
    assert_eq!(
        count(&h, StencilId::Open(1)),
        4,
        "beta twice (quick + entry)"
    );

    // Collapse the first open stencil via its entry header: only its
    // grid disappears; the document entry and the other stencil stay.
    let header = h
        .state()
        .debug_stencil_entry_rects()
        .into_iter()
        .find(|(id, _)| *id == StencilId::Open(0))
        .expect("alpha header laid out")
        .1;
    click_at(&mut h, header.center(), egui::PointerButton::Primary);
    let entries = h.state().debug_stencil_entries();
    assert!(!entries[0].1, "alpha collapsed by its own header");
    assert!(entries[1].1, "beta's expansion is independent");
    assert_eq!(
        count(&h, StencilId::Open(0)),
        2,
        "collapsed entry hides its grid (Quick Shapes still shows its heads)"
    );
    assert_eq!(count(&h, StencilId::Open(1)), 4);
    assert_eq!(
        count(&h, StencilId::Document),
        6,
        "document head masters untouched by a stencil collapse"
    );

    // Re-expand, then a canvas interaction leaves the entries
    // unchanged. The collapse re-wrapped the pane (the scrollbar
    // appeared, the doc grid re-wrapped one row longer), so the
    // header moved — always click the FRESH rect.
    let header2 = h
        .state()
        .debug_stencil_entry_rects()
        .into_iter()
        .find(|(id, _)| *id == StencilId::Open(0))
        .expect("alpha header laid out")
        .1;
    click_at(&mut h, header2.center(), egui::PointerButton::Primary);
    let canvas_center = h.state().debug_canvas_rect().center();
    click_at(&mut h, canvas_center, egui::PointerButton::Primary);
    assert_eq!(
        count(&h, StencilId::Open(0)),
        4,
        "entries survive a canvas interaction unchanged"
    );
}

// ---------------------------------------------------------------------------
// Opening .vssx stencils into the pane (GitHub #83, #63 sub-issue 2)
// ---------------------------------------------------------------------------

#[test]
fn more_shapes_menu_opens_a_stencil_into_the_pane() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    let s = synth_stencil(tmp.path(), "gamma", &[("Box", 3)]);
    // The dialog-worker test seam answers the native dialog (never
    // opens rfd under kittest).
    h.state_mut().preset_save_as_for_test(Some(s.clone()));
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Open Existing Stencil...").click();
    h.run();
    wait_for_stencil_entry(&mut h);
    let entries = h.state().debug_stencil_entries();
    assert_eq!(
        entries,
        vec![("gamma".to_string(), true)],
        "stencil opened expanded"
    );
    assert!(
        h.state()
            .debug_master_cells()
            .iter()
            .any(|(k, _)| matches!(k.0, dc_ui::stencil::StencilId::Open(0))),
        "its masters are listed"
    );
    assert!(h.state().debug_status().contains("opened stencil"));

    // Re-opening the same path dedupes: expands the entry, adds nothing.
    h.state_mut().open_stencil_for_test(&s);
    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries.len(), 1, "re-open dedupes by source path");
}

#[test]
fn file_open_of_a_stencil_lands_in_the_pane_not_the_editor() {
    let mut h = harness_with_blank();
    h.run();
    let shapes_before = h.state().debug_shape_count();
    let tmp = tempfile::tempdir().unwrap();
    let s = synth_stencil(tmp.path(), "delta", &[("Blob", 5)]);
    // File→Open through the real dialog-worker seam, preset-answered.
    h.state_mut().open_file_for_test(s);
    h.run();
    wait_for_stencil_entry(&mut h);
    assert_eq!(
        h.state().debug_stencil_entries().len(),
        1,
        "the .vssx opened into the Shapes pane"
    );
    assert!(
        h.state()
            .debug_master_cells()
            .iter()
            .any(|(k, _)| matches!(k.0, dc_ui::stencil::StencilId::Open(0))),
        "its masters are listed"
    );
    assert_eq!(
        h.state().debug_shape_count(),
        shapes_before,
        "the edited document is untouched by a stencil open"
    );
    assert!(
        h.state().debug_status().contains("opened stencil"),
        "status notes the stencil open: {}",
        h.state().debug_status()
    );
}

/// Dropping a master from an open stencil copies it into the drawing
/// and places the instance in one undo step (#84).
#[test]
fn stencil_master_drop_imports_and_places_as_one_undo() {
    use dc_ui::stencil::StencilId;
    let mut h = harness_with_blank();
    h.run();
    let masters_before = h.state().debug_doc_masters().len();
    let tmp = tempfile::tempdir().unwrap();
    // The stencil master's id (1) collides with nothing here, but its
    // BaseID identity is what the import dedupes on.
    let s = synth_stencil(tmp.path(), "kit", &[("Kite", 1)]);
    h.state_mut().open_stencil_for_test(&s);
    h.run();
    // The open-reveal scrolled the pane; come back to the top so the
    // Quick Shapes copy of the cell is fully in the viewport (its
    // clipped center can sit under the search box otherwise). Dragging
    // from the Quick Shapes copy exercises #88's promise: placing from
    // Quick Shapes imports exactly like the source entry.
    h.state_mut().scroll_pane_to_top_for_test();
    h.run();
    let from = h
        .state()
        .debug_master_cells()
        .into_iter()
        .find(|(k, _)| *k == (StencilId::Open(0), 1))
        .expect("kite master cell")
        .1
        .center();
    let to = h.state().debug_canvas_rect().center();

    // The drag-drop paradigm: press on the cell, cross the canvas,
    // release.
    h.hover_at(from);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(from + (to - from) * 0.5);
    h.run();
    h.hover_at(to);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();

    assert_eq!(h.state().debug_shape_count(), 1, "the drop placed a shape");
    let masters = h.state().debug_doc_masters();
    assert_eq!(
        masters.len(),
        masters_before + 1,
        "first use imported a copy into the drawing"
    );
    let imported_id = masters.last().unwrap().0;
    assert_eq!(
        masters.last().unwrap().1,
        "Kite",
        "the imported master keeps its name"
    );

    // One undo removes the shape AND the imported master together.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        0,
        "undo removed the instance"
    );
    assert_eq!(
        h.state().debug_doc_masters().len(),
        masters_before,
        "the same undo removed the imported master"
    );
    let _ = imported_id;
}

/// Thumbnails are cached by (stencil serial, master id) — never a bare
/// master id — and evicted when their stencil closes (#85).
#[test]
fn stencil_thumbnails_key_by_source_and_evict_on_close() {
    use dc_ui::stencil::StencilId;
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let doc_thumbs = h.state().debug_stencil_thumb_count_for_test();
    let tmp = tempfile::tempdir().unwrap();
    let a = synth_stencil(tmp.path(), "alpha", &[("Square", 1), ("Circle", 2)]);
    let b = synth_stencil(tmp.path(), "beta", &[("Star", 1), ("Arrow", 2)]);
    h.state_mut().open_stencil_for_test(&a);
    h.state_mut().open_stencil_for_test(&b);
    h.run();
    h.run();

    // Master id 1 exists in BOTH stencils — the two cells must never
    // share a texture.
    let a1 = h.state().debug_thumb_id_for_test(StencilId::Open(0), 1);
    let b1 = h.state().debug_thumb_id_for_test(StencilId::Open(1), 1);
    assert!(
        a1.is_some() && b1.is_some(),
        "both thumbnails landed (sync seam)"
    );
    assert_ne!(a1, b1, "colliding master ids never share a texture");
    assert_eq!(
        h.state().debug_stencil_thumb_count_for_test(),
        doc_thumbs + 4,
        "document set + both stencils cached independently"
    );

    // Golden: the pane with two stencils open, thumbnails rendered from
    // each stencil's own document.
    ctx_menu_snapshot(&mut h, "dc_ui_stencil_two_open");

    // Close alpha via its entry header's context menu.
    let header = h
        .state()
        .debug_stencil_entry_rects()
        .into_iter()
        .find(|(id, _)| *id == StencilId::Open(0))
        .expect("alpha header")
        .1;
    click_at(&mut h, header.center(), egui::PointerButton::Secondary);
    h.run();
    h.get_by_label("Close Stencil...").click();
    h.run();

    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries.len(), 1, "alpha closed");
    assert_eq!(
        entries[0].0, "beta",
        "the surviving entry keeps its identity"
    );
    assert_eq!(
        h.state().debug_stencil_thumb_count_for_test(),
        doc_thumbs + 2,
        "alpha's textures were evicted with its serial"
    );
    assert_eq!(
        h.state().debug_thumb_id_for_test(StencilId::Open(0), 1),
        Some(b1.unwrap()),
        "beta (now entry 0) kept its own art — not a stale alpha texture"
    );
}

/// #86: an active search replaces the entry list with one virtual
/// "Search Results" entry aggregating matches from the document set
/// and every open stencil (observed Visio 2016 behavior); clearing the
/// box restores the list with each entry's own expansion — search is a
/// view, never a state change.
#[test]
fn search_aggregates_matches_into_a_results_entry() {
    use dc_ui::stencil::StencilId;
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    // "r" matches Square/Circle (alpha), Star/Arrow (beta) and some of
    // the blank template's document masters; "square" is alpha-only.
    let a = synth_stencil(tmp.path(), "alpha", &[("Square", 1), ("Circle", 2)]);
    let b = synth_stencil(tmp.path(), "beta", &[("Star", 1), ("Arrow", 2)]);
    h.state_mut().open_stencil_for_test(&a);
    h.state_mut().open_stencil_for_test(&b);
    h.run();

    let keys = |h: &Harness<'_, App>| {
        h.state()
            .debug_master_cells()
            .iter()
            .map(|(k, _)| *k)
            .collect::<Vec<_>>()
    };
    let visible = |h: &Harness<'_, App>| h.state().debug_visible_entry_ids();
    let full_doc = {
        let doc: Vec<i64> = keys(&h)
            .into_iter()
            .filter(|k| k.0 == StencilId::Document)
            .map(|k| k.1)
            .collect();
        doc.len()
    };
    assert!(full_doc > 0, "blank template exposes starter masters");

    // One query matching masters in every source: the stencil entries
    // are replaced by a single aggregated results grid holding matches
    // from the document set, then each open stencil in pane order.
    h.state_mut().set_search_for_test("r");
    h.run();
    assert!(
        visible(&h).is_empty(),
        "no stencil entries under an active search"
    );
    let got = keys(&h);
    let srcs: Vec<dc_ui::stencil::StencilId> = {
        let mut v = Vec::new();
        for k in &got {
            if v.last() != Some(&k.0) {
                v.push(k.0);
            }
        }
        v
    };
    assert_eq!(
        srcs,
        vec![StencilId::Document, StencilId::Open(0), StencilId::Open(1)],
        "results aggregate the document set then each stencil in order"
    );
    let doc_hits = got.iter().filter(|k| k.0 == StencilId::Document).count();
    assert!(
        doc_hits > 0 && doc_hits < full_doc,
        "document matches narrowed: {doc_hits} of {full_doc}"
    );
    assert_eq!(
        got.iter()
            .filter(|k| k.0 == StencilId::Open(0) || k.0 == StencilId::Open(1))
            .count(),
        4,
        "both stencils' matching masters present"
    );

    // A stencil-only match still shows the results entry with just
    // that one master.
    h.state_mut().set_search_for_test("square");
    h.run();
    let got = keys(&h);
    assert_eq!(
        got,
        vec![(StencilId::Open(0), 1)],
        "the one matching master, addressed by its own source"
    );

    // Search is a view, never a state change: collapse an open
    // stencil entry, run a search (which must still surface its
    // matches), clear it — the entry list comes back exactly as it
    // was, alpha collapsed, beta expanded.
    h.state_mut().set_search_for_test("");
    h.run();
    let entries = h.state().debug_stencil_entry_rects();
    let alpha_rect = entries
        .iter()
        .find(|(id, _)| *id == StencilId::Open(0))
        .map(|(_, r)| *r)
        .expect("alpha entry restored");
    click_at(&mut h, alpha_rect.center(), egui::PointerButton::Primary);
    assert_eq!(
        visible(&h),
        vec![StencilId::Open(0), StencilId::Open(1)],
        "collapsed alpha keeps its header"
    );
    assert_eq!(
        keys(&h)
            .into_iter()
            .filter(|k| k.0 == StencilId::Open(0))
            .count(),
        2,
        "collapsed alpha hides its grid (Quick Shapes still shows its heads)"
    );

    h.state_mut().set_search_for_test("square");
    h.run();
    assert!(
        keys(&h).into_iter().any(|k| k.0 == StencilId::Open(0)),
        "the search still surfaces the collapsed entry's masters"
    );

    h.state_mut().set_search_for_test("");
    h.run();
    assert_eq!(
        visible(&h),
        vec![StencilId::Open(0), StencilId::Open(1)],
        "clearing restores every entry"
    );
    assert_eq!(
        keys(&h)
            .into_iter()
            .filter(|k| k.0 == StencilId::Open(0))
            .count(),
        2,
        "alpha is still collapsed — the flag survived the search (Quick Shapes keeps its heads)"
    );
    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries.len(), 2, "stencil expansion flags untouched");
    assert_eq!(
        entries[0],
        ("alpha".to_string(), false),
        "alpha still collapsed"
    );
    assert_eq!(
        entries[1],
        ("beta".to_string(), true),
        "beta still expanded"
    );
}

/// #87: the More Shapes menu lists the built-in catalog by category;
/// opening a built-in lands in the pane like a file stencil, and the
/// same menu path toggles it closed.
#[test]
fn builtin_catalog_menu_opens_and_toggles_stencils() {
    use dc_ui::stencil::StencilId;
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();

    // General ▸ Basic Shapes: 48 masters land as an expanded entry.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click();
    for _ in 0..4 {
        h.run(); // the pane request is handled on a later frame
    }
    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries, vec![("Basic Shapes".to_string(), true)]);
    assert_eq!(
        h.state()
            .debug_master_cells()
            .iter()
            .filter(|(k, _)| k.0 == StencilId::Open(0))
            .count(),
        48 + 6,
        "all 48 masters in the entry plus its head 6 in Quick Shapes (#88)"
    );
    assert!(h.state().debug_status().contains("opened Basic Shapes"));
    ctx_menu_snapshot(&mut h, "dc_ui_builtin_basic_shapes");

    // Accessories ▸ Containers: a second category, a second entry.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Accessories").click();
    h.run();
    h.get_by_label("Containers").click();
    for _ in 0..4 {
        h.run();
    }
    let entries = h.state().debug_stencil_entries();
    assert_eq!(
        entries,
        vec![
            ("Basic Shapes".to_string(), true),
            ("Containers".to_string(), true)
        ]
    );

    // The same menu path toggles: Basic Shapes closes (Containers
    // shifts down a pane position), the status names the close.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click();
    for _ in 0..4 {
        h.run();
    }
    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries, vec![("Containers".to_string(), true)]);
    assert!(strip_bidi(h.state().debug_status()).contains("closed Basic Shapes"));
    assert!(
        !h.state()
            .debug_master_cells()
            .iter()
            .any(|(k, _)| matches!(k.0, StencilId::Open(1))),
        "containers shifted to pane position 0 (no stale Open(1) cells)"
    );
    assert!(
        h.state()
            .debug_master_cells()
            .iter()
            .any(|(k, _)| k.0 == StencilId::Open(0)),
        "containers' masters are listed at pane position 0"
    );
}

/// #88: Quick Shapes — the pane's virtual first entry aggregating the
/// head masters of every source (document set first, then each open
/// stencil in pane order), hidden masters excluded. Placing from it
/// imports through the source identity exactly like the source entry,
/// and closing a stencil removes its contributions.
#[test]
fn quick_shapes_aggregates_places_and_tracks_closures() {
    use dc_ui::stencil::StencilId;
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    let a = synth_stencil_opts(
        tmp.path(),
        "alpha",
        &[("Square", 1), ("Circle", 2)],
        &[("Ghost", 3)],
    );
    let b = synth_stencil_opts(tmp.path(), "beta", &[("Star", 1)], &[]);
    h.state_mut().open_stencil_for_test(&a);
    h.state_mut().open_stencil_for_test(&b);
    h.run();

    // The first cells in the pane belong to Quick Shapes: the doc
    // set's masters first, then alpha's visible heads (Ghost hidden
    // masters never contribute), then beta's.
    let keys: Vec<(dc_ui::stencil::StencilId, i64)> = h
        .state()
        .debug_master_cells()
        .iter()
        .map(|(k, _)| *k)
        .collect();
    let doc_masters = h.state().debug_doc_masters().len();
    let mut expect: Vec<(dc_ui::stencil::StencilId, i64)> = h
        .state()
        .debug_doc_masters()
        .iter()
        .take(6)
        .map(|(id, _)| (StencilId::Document, *id))
        .collect();
    expect.extend([(StencilId::Open(0), 1), (StencilId::Open(0), 2)]);
    expect.push((StencilId::Open(1), 1));
    assert_eq!(
        &keys[..expect.len()],
        &expect[..],
        "Quick Shapes leads with every source's visible head masters"
    );
    assert!(
        !keys[..expect.len()].contains(&(StencilId::Open(0), 3)),
        "hidden masters never join Quick Shapes"
    );
    // #102: the document entry is not pinned — the document's masters
    // appear only as Quick Shapes' head cells.
    let quick_heads = 6.min(doc_masters);
    assert_eq!(
        keys.iter().filter(|k| k.0 == StencilId::Document).count(),
        quick_heads,
        "doc head masters appear in Quick Shapes only"
    );

    // Place from Quick Shapes: the Square cell (an open-stencil
    // master) imports + places in one undo (#84 path).
    let before = h.state().debug_doc_masters().len();
    let shapes_before = h.state().debug_shape_count();
    // A reveal-on-open may have scrolled the pane; come back to the
    // top so the Quick Shapes cells are in the viewport.
    h.state_mut().scroll_pane_to_top_for_test();
    h.run();
    let cell = h
        .state()
        .debug_master_cells()
        .into_iter()
        .find(|(k, _)| *k == (StencilId::Open(0), 1))
        .expect("Square cell in Quick Shapes")
        .1;
    click_at(&mut h, cell.center(), egui::PointerButton::Primary);
    h.run();
    let canvas = h.state().debug_canvas_rect().center();
    click_at(&mut h, canvas, egui::PointerButton::Primary);
    for _ in 0..2 {
        h.run();
    }
    assert_eq!(
        h.state().debug_shape_count(),
        shapes_before + 1,
        "shape placed"
    );
    assert_eq!(
        h.state().debug_doc_masters().len(),
        before + 1,
        "placing an open-stencil master from Quick Shapes imported it"
    );

    // Closing a stencil removes its contributions from Quick Shapes:
    // right-click alpha's entry header → Close Stencil...
    // Quick Shapes makes the pane content taller than the viewport —
    // wheel down to bring alpha's entry header into view.
    let mut wheels = 0;
    let alpha = loop {
        let entries = h.state().debug_stencil_entry_rects();
        let alpha = entries
            .iter()
            .find(|(id, _)| *id == StencilId::Open(0))
            .map(|(_, r)| *r)
            .expect("alpha entry listed");
        if alpha.center().y < 700.0 {
            break alpha;
        }
        wheels += 1;
        assert!(wheels < 40, "pane never scrolled alpha into view");
        h.hover_at(egui::pos2(80.0, 400.0));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        // Hovering pane cells arms tooltips (constant repaint), so
        // step instead of settling.
        h.run_steps(3);
    };
    click_at(&mut h, alpha.center(), egui::PointerButton::Secondary);
    h.run();
    h.get_by_label("Close Stencil...").click();
    for _ in 0..3 {
        h.run();
    }
    let keys: Vec<(dc_ui::stencil::StencilId, i64)> = h
        .state()
        .debug_master_cells()
        .iter()
        .map(|(k, _)| *k)
        .collect();
    // Alpha is gone; beta (one master, Star id 1 — colliding with
    // alpha's Square id, deliberately) shifted to pane position 0, so
    // the pane holds exactly beta's two cells: one in Quick Shapes,
    // one in beta's own entry.
    let open_cells: Vec<(dc_ui::stencil::StencilId, i64)> = keys
        .iter()
        .filter(|k| !matches!(k.0, StencilId::Document))
        .copied()
        .collect();
    assert_eq!(
        open_cells,
        vec![(StencilId::Open(0), 1), (StencilId::Open(0), 1)],
        "alpha's masters left the pane with the stencil; beta's Star is all that remains"
    );
}

/// #102: the drawing's own masters are not pinned as a pane entry —
/// Quick Shapes aggregates them for placement — and "More Shapes ▸
/// Document Stencil" reveals the entry for the session.
#[test]
fn document_stencil_entry_is_opt_in() {
    use dc_ui::stencil::StencilId;
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();

    // Default: no Document entry — Quick Shapes' head cells only.
    let entries = h.state().debug_stencil_entry_rects();
    assert!(
        entries.iter().all(|(id, _)| *id != StencilId::Document),
        "the document entry is not pinned (#102)"
    );
    let doc_cells = h
        .state()
        .debug_master_cells()
        .iter()
        .filter(|(k, _)| k.0 == StencilId::Document)
        .count();
    assert_eq!(doc_cells, 6, "its head masters live in Quick Shapes");

    // More Shapes ▸ Document Stencil reveals the entry with the full
    // document set.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Document Stencil").click();
    for _ in 0..3 {
        h.run();
    }
    let entries = h.state().debug_stencil_entry_rects();
    assert!(
        entries.iter().any(|(id, _)| *id == StencilId::Document),
        "the toggle reveals the document entry"
    );
    let doc_cells = h
        .state()
        .debug_master_cells()
        .iter()
        .filter(|(k, _)| k.0 == StencilId::Document)
        .count();
    assert_eq!(
        doc_cells,
        6 + 8,
        "Quick Shapes heads plus the full document set in the revealed entry"
    );

    // Untick: the entry leaves again; Quick Shapes is unaffected.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Document Stencil").click();
    for _ in 0..3 {
        h.run();
    }
    let entries = h.state().debug_stencil_entry_rects();
    assert!(
        entries.iter().all(|(id, _)| *id != StencilId::Document),
        "unticking hides the entry again"
    );
    let doc_cells = h
        .state()
        .debug_master_cells()
        .iter()
        .filter(|(k, _)| k.0 == StencilId::Document)
        .count();
    assert_eq!(doc_cells, 6, "Quick Shapes still aggregates the heads");
}

/// GitHub #143: per-user Quick Shapes membership, persisted app-side.
/// Add a non-head master from the revealed Document Stencil entry →
/// it joins Quick Shapes and places; a fresh app loading the same
/// store keeps it (the restart simulation); removing restores the
/// default membership. An open built-in's addition survives closing
/// and reopening the stencil (identity = its source path).
#[test]
fn quick_shapes_user_membership_persists_and_toggles() {
    use dc_ui::stencil::StencilId;
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("quickshapes.json");
    let mut h = harness_with_blank();
    h.state_mut().set_quick_shapes_store_for_test(&store);
    h.run();

    // Blank carries masters 2–9; the default head set is 2–7, so
    // master 8 (Cross) is not in Quick Shapes.
    let quick = |h: &egui_kittest::Harness<'_, App>| {
        h.state()
            .debug_quick_cells_for_test()
            .into_iter()
            .filter(|(id, _)| *id == StencilId::Document)
            .map(|(_, m)| m)
            .collect::<Vec<_>>()
    };
    assert_eq!(quick(&h), vec![2, 3, 4, 5, 6, 7], "the default head set");

    // Reveal the Document Stencil entry (the full master grid), then
    // right-click master 8's cell → Add to Quick Shapes.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Document Stencil").click();
    for _ in 0..3 {
        h.run();
    }
    let cell = reveal_stencil_cell(&mut h, (StencilId::Document, 8));
    click_at(&mut h, cell.center(), egui::PointerButton::Secondary);
    h.run();
    h.get_by_label("Add to Quick Shapes").click();
    h.run();
    assert_eq!(
        quick(&h),
        vec![2, 3, 4, 5, 6, 7, 8],
        "the addition joined Quick Shapes after the defaults"
    );
    assert_eq!(h.state().debug_status(), "added to Quick Shapes");

    // The added cell places through the normal quick-cell wiring
    // (its key is the source key, #88's placement path).
    let quick_cell = reveal_stencil_cell(&mut h, (StencilId::Document, 8));
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, quick_cell.center(), egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        1,
        "the added quick cell places like any other"
    );

    // Restart simulation: a fresh app loading the same store keeps
    // the addition.
    let mut h2 = harness_with_blank();
    h2.state_mut().set_quick_shapes_store_for_test(&store);
    h2.run();
    assert_eq!(
        quick(&h2),
        vec![2, 3, 4, 5, 6, 7, 8],
        "the addition survived the restart (config reload)"
    );

    // Removing the added master restores the default membership.
    let cell = reveal_stencil_cell(&mut h2, (StencilId::Document, 8));
    click_at(&mut h2, cell.center(), egui::PointerButton::Secondary);
    h2.run();
    h2.get_by_label("Remove from Quick Shapes").click();
    h2.run();
    assert_eq!(
        quick(&h2),
        vec![2, 3, 4, 5, 6, 7],
        "removing the addition restores the default membership"
    );

    // Removing a DEFAULT head works too, and re-adding restores it.
    let cell = reveal_stencil_cell(&mut h2, (StencilId::Document, 2));
    click_at(&mut h2, cell.center(), egui::PointerButton::Secondary);
    h2.run();
    h2.get_by_label("Remove from Quick Shapes").click();
    h2.run();
    assert_eq!(quick(&h2), vec![3, 4, 5, 6, 7], "a default head can leave");
    // Re-add through the Document Stencil entry (with 2 out of Quick
    // Shapes, its only cell lives in the full document grid).
    h2.get_by_label("More Shapes").click();
    h2.run();
    h2.get_by_label("Document Stencil").click();
    for _ in 0..3 {
        h2.run();
    }
    let cell = reveal_stencil_cell(&mut h2, (StencilId::Document, 2));
    click_at(&mut h2, cell.center(), egui::PointerButton::Secondary);
    h2.run();
    h2.get_by_label("Add to Quick Shapes").click();
    h2.run();
    assert_eq!(
        quick(&h2),
        vec![2, 3, 4, 5, 6, 7],
        "re-adding restores the default member (cells stay id-ordered)"
    );
}

/// #143: an open stencil's additions key by its source path, so they
/// survive closing and reopening the stencil (pane index shifts do
/// not matter).
#[test]
fn quick_shapes_additions_survive_stencil_close_and_reopen() {
    use dc_ui::stencil::StencilId;
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("quickshapes.json");
    let mut h = harness_with_blank();
    h.state_mut().set_quick_shapes_store_for_test(&store);
    h.run();

    // More Shapes ▸ General ▸ Basic Shapes opens a built-in stencil.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click();
    for _ in 0..4 {
        h.run();
    }
    // A non-head master of the stencil: its id is absent from Quick
    // Shapes' open-stencil cells (the default head set).
    let head_ids: Vec<i64> = h
        .state()
        .debug_quick_cells_for_test()
        .into_iter()
        .filter(|(id, _)| matches!(id, StencilId::Open(_)))
        .map(|(_, m)| m)
        .collect();
    let target = h
        .state()
        .debug_master_cells()
        .into_iter()
        .find(|(k, _)| matches!(k.0, StencilId::Open(_)) && !head_ids.contains(&k.1))
        .map(|(k, _)| k)
        .expect("a non-head master cell in the open stencil");
    let cell = reveal_stencil_cell(&mut h, target);
    click_at(&mut h, cell.center(), egui::PointerButton::Secondary);
    h.run();
    h.get_by_label("Add to Quick Shapes").click();
    h.run();
    let quick_has = |h: &egui_kittest::Harness<'_, App>| {
        h.state()
            .debug_quick_cells_for_test()
            .iter()
            .any(|k| k.1 == target.1 && matches!(k.0, StencilId::Open(_)))
    };
    assert!(quick_has(&h), "the stencil master joined Quick Shapes");

    // Close the stencil (the menu checkbox toggles it off), reopen
    // it — the addition must survive (identity is the source path,
    // not the pane slot).
    for _ in 0..2 {
        h.get_by_label("More Shapes").click();
        h.run();
        h.get_by_label("General").click();
        h.run();
        h.get_by_label("Basic Shapes").click();
        for _ in 0..4 {
            h.run();
        }
    }
    assert!(
        quick_has(&h),
        "the addition survived close and reopen (pane slot changed)"
    );
}

/// #85 follow-up: the More Shapes "Metric Stencils" session toggle —
/// built-ins open from their metric twins when ticked (the shipped U/M
/// pairs differ in master geometry only), and the status names the
/// variant.
#[test]
fn metric_toggle_opens_the_metric_variant() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();

    // Default: the US variant.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click();
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(
        h.state().debug_stencil_entries(),
        vec![("Basic Shapes".to_string(), true)]
    );
    assert_eq!(strip_bidi(h.state().debug_status()), "opened Basic Shapes");

    // Tick Metric Stencils, close, reopen: the metric twin opened.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Metric Stencils").click();
    for _ in 0..3 {
        h.run();
    }
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click(); // untick closes the US entry
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(
        h.state().debug_stencil_entries(),
        Vec::new(),
        "US entry closed"
    );
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click(); // reopen — now metric
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(
        h.state().debug_stencil_entries(),
        vec![("Basic Shapes".to_string(), true)]
    );
    assert_eq!(
        strip_bidi(h.state().debug_status()),
        "opened Basic Shapes (metric)",
        "the metric twin opened under the session preference"
    );
}
