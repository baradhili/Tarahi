//! Headless render-path bench (GitHub #89): drives the full shell over
//! synthetic documents and prints the per-stage cost split recorded by
//! `dc_ui::perf` — serialize, font resolve, parse, render, upload, and
//! whole frames — for the scenarios that matter on #66: document open,
//! idle cached frames, a plain shape drag, a resize-handle drag (both
//! preview-only during the gesture; the commit frame after release
//! pays the full-page re-raster), and a fresh raster at a higher zoom
//! bucket.
//!
//! Informational, not a pass/fail gate: run with
//! `cargo test -p dc-ui --release --test render_perf -- --ignored --nocapture`.
//! Fixtures are generated in code (repo policy: no Microsoft content).
//! Fonts are NOT pinned to the embedded set here — the bench measures
//! the production path, whose font-chain resolve scans installed
//! families; numbers are host-specific.

use dc_ui::app::App;
use dc_ui::perf::{self, Stat};
use egui_kittest::Harness;
use std::time::Instant;

mod common;
use common::many_shape_fixture;

fn mount(app: App) -> Harness<'static, App> {
    // Sync rasters (fonts NOT pinned — the bench measures the
    // production font path): stage attribution stays deterministic,
    // and `idle_frames_skip_the_page_pipeline` never depends on
    // worker timing (#92).
    dc_ui::svgimg::force_sync_raster_for_tests();
    common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        )
}

/// Print one scenario's stage deltas as a fixed-width table row block.
fn report(label: &str, d: &[Stat], wall: std::time::Duration) {
    let frames = d
        .iter()
        .find(|s| s.stage == "frame")
        .map(|s| s.count)
        .unwrap_or(0);
    println!("-- {label} (frames: {frames}, wall: {wall:.0?})");
    for s in d {
        if s.count == 0 || s.stage == "frame" {
            continue;
        }
        let per_call_us = s.ns as f64 / s.count as f64 / 1000.0;
        let per_frame_us = if frames > 0 {
            s.ns as f64 / frames as f64 / 1000.0
        } else {
            0.0
        };
        println!(
            "   {:<14} n={:<4} total={:>9.1}ms  per-call={:>8.1}µs  per-frame={:>8.1}µs",
            s.stage,
            s.count,
            s.ns as f64 / 1e6,
            per_call_us,
            per_frame_us
        );
    }
}

fn press(h: &mut Harness<'_, App>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
}

fn release(h: &mut Harness<'_, App>, pos: egui::Pos2) {
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
}

/// Pump frames until the whole render pipeline goes quiet — six
/// consecutive frames with zero work on ANY stage (page fills and
/// re-buckets, thumbnails, icons; only the always-incrementing frame
/// counter is ignored). A fixed frame count cannot serve as the
/// warm-up: under the sync seam the per-frame post cap does not
/// apply, but kittest's run() drains repaint requests into a varying
/// number of draws, and at n=2000 the first-fill wave outlasts any
/// small count. Six, not two, because of the #124 item 6.2 settle
/// gate: a deferred re-bucket fires on the third stable frame, so a
/// shorter quiet streak can exit while it is still pending. And the
/// check spans every stage because page-quiet frames can still carry
/// stencil-thumbnail landings whose layout shifts re-fit the zoom —
/// a late fit nudge re-buckets the page and would bleed into the
/// measured window.
fn pump_settled(h: &mut Harness<'_, App>) {
    const QUIET_FRAMES: usize = 6;
    let mut quiet = 0;
    let mut frames = 0;
    while quiet < QUIET_FRAMES {
        let before = perf::snapshot();
        h.run();
        frames += 1;
        let d = perf::diff(&before, &perf::snapshot());
        let busy = d.iter().any(|s| s.stage != "frame" && s.count > 0);
        quiet = if busy { 0 } else { quiet + 1 };
        assert!(
            frames < 400,
            "the fill/settle never went quiet ({frames} frames)"
        );
    }
}

#[test]
#[ignore = "informational perf bench (GitHub #89); run with --release --ignored --nocapture"]
fn render_perf_stage_split() {
    let host = std::env::var("HOSTNAME").unwrap_or_else(|_| "unknown".into());
    println!("== render-path stage split (GitHub #89) — host: {host} ==");

    for &n in &[500usize, 2000] {
        println!("\n===== {n} shapes =====");
        let tmp = tempfile::tempdir().unwrap();
        let path = many_shape_fixture(tmp.path(), n, 6);

        // --- open: first frames pay page raster + thumbnail warm-up;
        //     since #124 item 6.2 the fit-settle re-bucket waits for a
        //     stable bucket, so settle needs ~6 frames, not 2 ---
        perf::reset();
        let mut h = mount(App::with_doc(&path));
        let t = Instant::now();
        for _ in 0..6 {
            h.run();
        }
        let open = perf::snapshot();
        report("open + fit-settle (6 frames)", &open, t.elapsed());

        // --- idle cached frames: nothing changes ---
        let base = perf::snapshot();
        let t = Instant::now();
        for _ in 0..20 {
            h.run();
        }
        report(
            "idle x20",
            &perf::diff(&base, &perf::snapshot()),
            t.elapsed(),
        );

        // --- plain shape drag: preview-only move frames + one
        //     mutation frame on release ---
        let center = h.state().debug_canvas_rect().center();
        press(&mut h, center); // press on the center shape arms a move-drag
        let base = perf::snapshot();
        let t = Instant::now();
        for k in 1..=8u32 {
            h.hover_at(center + egui::vec2(k as f32 * 4.0, -(k as f32 * 3.0)));
            h.run();
        }
        let mid = perf::snapshot();
        report(
            "shape drag x8 (preview frames)",
            &perf::diff(&base, &mid),
            t.elapsed(),
        );
        let t = Instant::now();
        release(&mut h, center + egui::vec2(32.0, -24.0)); // commits MoveShape
        report(
            "drag release (mutation frame)",
            &perf::diff(&mid, &perf::snapshot()),
            t.elapsed(),
        );

        // --- resize-handle drag: preview-only move frames (the resize
        //     commits once on release, like the move drag — verified
        //     against the handle_drag_done handler), then the commit
        //     frame pays the full-page re-raster ---
        h.state().debug_sel().expect("shape selected after drag");
        let corners = h
            .state()
            .debug_sel_corners()
            .expect("handles for selection");
        press(&mut h, corners[1]); // top-right corner
        let base = perf::snapshot();
        let t = Instant::now();
        for k in 1..=4u32 {
            h.hover_at(corners[1] + egui::vec2(k as f32 * 8.0, -(k as f32 * 5.0)));
            h.run();
        }
        let mid = perf::snapshot();
        report(
            "resize-handle drag x4 (preview frames)",
            &perf::diff(&base, &mid),
            t.elapsed(),
        );
        let t = Instant::now();
        release(&mut h, corners[1] + egui::vec2(32.0, -20.0));
        report(
            "resize commit (mutation frame)",
            &perf::diff(&mid, &perf::snapshot()),
            t.elapsed(),
        );

        // --- zoom bucket: a fresh harness mounted at 200% pays the new
        //     bucket's raster (same work a mid-session bucket change
        //     pays: same version, new bucket → render+upload only, the
        //     parsed tree is reused) ---
        let mut app = App::with_doc(&path);
        app.set_zoom_for_test(2.0);
        perf::reset();
        let mut h2 = mount(app);
        let t = Instant::now();
        for _ in 0..6 {
            h2.run();
        }
        report(
            "open at 200% zoom (new bucket raster)",
            &perf::snapshot(),
            t.elapsed(),
        );

        // --- zoom sweep (#91/#93/#124): one harness, several bucket
        //     crossings without a model change — layers re-RENDER at
        //     the new width from the retained parse (#124 item 6.3:
        //     zero re-serializes, zero re-parses) after the bucket
        //     holds for SETTLE_FRAMES frames (item 6.2: four runs per
        //     step — the changed frame counts settle=0, the fourth
        //     posts) ---
        let app = App::with_doc(&path);
        let mut h3 = mount(app);
        for _ in 0..6 {
            h3.run(); // warm the tree at the fit zoom
        }
        let base = perf::snapshot();
        let t = Instant::now();
        for &z in &[1.25f32, 1.5, 1.75, 2.0] {
            h3.state_mut().set_zoom_for_test(z);
            // The changed frame counts settle=0; the re-bucket posts on
            // the fourth frame (settle = SETTLE_FRAMES).
            for _ in 0..4 {
                h3.run();
            }
        }
        report(
            "zoom sweep x4 buckets (tree reuse)",
            &perf::diff(&base, &perf::snapshot()),
            t.elapsed(),
        );
    }
    println!("\n(done)");
}

/// #90 + #93 regression, in one sequential fn (the perf counters are
/// process-global — parallel test threads would smear them): idle
/// The per-n leg of the flatness gate: a committed MOVE re-renders
/// nothing and a resize-handle commit re-renders exactly one layer
/// (n=1 per stage).
fn move_and_resize_commits_are_flat(n: usize, tmp: &std::path::Path) {
    let path = many_shape_fixture(tmp, n, 4);
    let mut h = mount(App::with_doc(&path));
    // Fill + settle (sync seam: everything lands inline). Pumped until
    // quiet, not a fixed count: since #124 item 6.2 the fit-settle's
    // bucket crossing waits for SETTLE_FRAMES stable frames, and the
    // first-fill wave scales with the page (a fixed count bled
    // trailing work into the move window at n=2000).
    pump_settled(&mut h);

    // --- move commit: O(0) ---
    let center = h.state().debug_canvas_rect().center();
    press(&mut h, center);
    let base = perf::snapshot();
    h.hover_at(center + egui::vec2(24.0, -18.0));
    h.run();
    release(&mut h, center + egui::vec2(24.0, -18.0));
    let d = perf::diff(&base, &perf::snapshot());
    for s in &d {
        if s.stage.starts_with("page/") {
            assert_eq!(
                s.count, 0,
                "{} ran {}× for a move (n={})",
                s.stage, s.count, n
            );
        }
    }

    // --- resize commit: exactly one layer ---
    h.state().debug_sel().expect("shape selected after move");
    let corners = h.state().debug_sel_corners().expect("handles");
    press(&mut h, corners[1]);
    let base = perf::snapshot();
    h.hover_at(corners[1] + egui::vec2(16.0, -12.0));
    h.run();
    release(&mut h, corners[1] + egui::vec2(16.0, -12.0));
    let d = perf::diff(&base, &perf::snapshot());
    for s in &d {
        for stage in [
            "page/svg",
            "page/resolve",
            "page/parse",
            "page/render",
            "page/upload",
        ] {
            if s.stage == stage {
                assert_eq!(
                    s.count, 1,
                    "{} ran {}× for a one-shape resize (n={}) — must be flat in page size",
                    s.stage, s.count, n
                );
            }
        }
    }
}

/// #90/#93 acceptance gate: idle cached frames add ZERO page work, a
/// drag-release MOVE re-renders nothing (the layer texture is
/// translation-invariant), and a resize-handle commit re-renders
/// exactly ONE layer (n=1 per stage) — the flatness #93's verification
/// asks for, guarded headlessly under the sync seam. Runs at n=500 in
/// the default (debug) suite; the n=2000 leg is the ignored twin below
/// (debug builds pay superlinearly for the 4× shapes — #97 §4 split).
#[test]
fn idle_frames_are_free_and_commits_scale_with_the_shape() {
    // --- #90: idle frames skip the page pipeline entirely ---
    {
        let tmp = tempfile::tempdir().unwrap();
        let path = many_shape_fixture(tmp.path(), 40, 4);
        let mut h = mount(App::with_doc(&path));
        // Fill + settle — pumped until quiet (see move_and_resize leg).
        pump_settled(&mut h);
        let base = perf::snapshot();
        for _ in 0..20 {
            h.run();
        }
        let d = perf::diff(&base, &perf::snapshot());
        for s in &d {
            if s.stage.starts_with("page/") {
                assert_eq!(
                    s.count, 0,
                    "{} ran {}× across 20 idle cached frames",
                    s.stage, s.count
                );
            }
        }
        let frames = d
            .iter()
            .find(|s| s.stage == "frame")
            .map(|s| s.count)
            .unwrap();
        assert_eq!(frames, 20);
    }

    // --- #124 items 6.2+6.3: the fit-settle parses each shape ONCE —
    //     frame one's first fills parse at the pre-fit bucket, and the
    //     settled re-bucket re-renders the retained trees instead of
    //     re-parsing (the #93-era behavior re-parsed the visible set
    //     at every bucket the fit hysteresis crossed). The fixture is
    //     the THICK-line variant (0.04 in, above every stroke floor
    //     these zooms reach): its layers are device-INDEPENDENT, so
    //     this gate measures bucket-change reuse alone. The thin
    //     default's fit-settle legitimately re-parses once per floor
    //     class it crosses (#355) — that cost is pinned by the
    //     hairline-class gate below. ---
    {
        let tmp = tempfile::tempdir().unwrap();
        let path = common::many_shape_fixture_lw(tmp.path(), 40, 4, Some(0.04));
        perf::reset();
        let mut h = mount(App::with_doc(&path));
        pump_settled(&mut h); // first fills + the whole fit-settle
        let d = perf::snapshot();
        let count = |stage: &str| {
            d.iter()
                .find(|s| s.stage == stage)
                .map(|s| s.count)
                .unwrap_or(0)
        };
        assert_eq!(
            count("page/parse"),
            40,
            "each visible shape parses exactly once across the fit-settle"
        );
        assert!(
            count("page/render") >= 40,
            "the settled re-bucket re-renders (from trees), not re-parses"
        );
        assert_eq!(
            count("page/render"),
            count("page/upload"),
            "every settled re-render lands as a texture"
        );
    }

    // --- #124 item 6.3: a zoom sweep across 4 buckets NEVER
    //     re-parses — every crossing re-renders the retained parse.
    //     A change that silently reverts bucket changes to re-serializing
    //     fails here with page/parse > 0. Thick-line fixture for the
    //     same #355 reason as the fit-settle gate above (the sweep
    //     crosses floor classes 13→14→15, where thin strokes would
    //     rightly re-parse). (Render counts are not pinned:
    //     higher zooms cull off-viewport shapes, so exact counts vary
    //     with the pan — the parse-zero property is the invariant.) ---
    {
        let tmp = tempfile::tempdir().unwrap();
        let path = common::many_shape_fixture_lw(tmp.path(), 40, 4, Some(0.04));
        perf::reset();
        let mut h = mount(App::with_doc(&path));
        pump_settled(&mut h); // settle the fit bucket's cache
        let base = perf::snapshot();
        for &z in &[1.25f32, 1.5, 1.75, 2.0] {
            h.state_mut().set_zoom_for_test(z);
            // The changed frame counts settle=0; the post lands on the
            // fourth frame (settle = SETTLE_FRAMES).
            for _ in 0..4 {
                h.run();
            }
        }
        let d = perf::diff(&base, &perf::snapshot());
        let count = |stage: &str| {
            d.iter()
                .find(|s| s.stage == stage)
                .map(|s| s.count)
                .unwrap_or(0)
        };
        assert_eq!(
            count("page/parse"),
            0,
            "a 4-bucket zoom sweep must re-render trees, never re-parse"
        );
        let (renders, uploads) = (count("page/render"), count("page/upload"));
        assert!(renders > 0, "the sweep re-renders at each settled bucket");
        assert_eq!(renders, uploads, "every sweep render lands as a texture");
    }

    // --- #355: the canvas stroke floor's re-parse cost is bounded by
    //     the half-octave classes. On the THIN default fixture (the
    //     1/96-in hairline every real diagram carries): a settled
    //     zoom step that stays inside one floor class re-parses
    //     NOTHING (bucket change, tree reuse), and a step that
    //     crosses a class boundary re-serializes and re-parses each
    //     visible layer exactly ONCE — every parse lands as a render
    //     and a texture. A regression to re-parsing per BUCKET (not
    //     per class) fails the same-class window; a regression that
    //     never refreshes the floor fails the crossing window. ---
    {
        let tmp = tempfile::tempdir().unwrap();
        let path = many_shape_fixture(tmp.path(), 40, 4);
        let mut h = mount(App::with_doc(&path));
        // Park at a known class: zoom 1.0 → 96 ppi, class 13
        // (floor 0.01105 in, above the 0.01042 hairline).
        h.state_mut().set_zoom_for_test(1.0);
        pump_settled(&mut h);
        // Same class (1.2 → 115.2 ppi, still class 13): bucket change
        // alone — renders from the retained trees, zero parses.
        let base = perf::snapshot();
        h.state_mut().set_zoom_for_test(1.2);
        for _ in 0..6 {
            h.run();
        }
        let d = perf::diff(&base, &perf::snapshot());
        let count = |d: &[perf::Stat], stage: &str| {
            d.iter()
                .find(|s| s.stage == stage)
                .map(|s| s.count)
                .unwrap_or(0)
        };
        assert_eq!(
            count(&d, "page/parse"),
            0,
            "a same-class zoom step re-renders trees, never re-parses"
        );
        let (renders, uploads) = (count(&d, "page/render"), count(&d, "page/upload"));
        assert!(
            renders > 0,
            "the same-class step is a real bucket change — it must re-render"
        );
        assert_eq!(
            renders, uploads,
            "the same-class step re-renders every visible layer from its tree"
        );
        // Class crossing (1.5 → 144 ppi, class 14): the floor changes,
        // so each visible layer re-serializes and re-parses once.
        let base = perf::snapshot();
        h.state_mut().set_zoom_for_test(1.5);
        for _ in 0..6 {
            h.run();
        }
        let d = perf::diff(&base, &perf::snapshot());
        let (parses, renders, uploads) = (
            count(&d, "page/parse"),
            count(&d, "page/render"),
            count(&d, "page/upload"),
        );
        assert!(
            parses > 0,
            "a floor-class crossing must re-serialize (the floor changed)"
        );
        assert_eq!(
            parses, renders,
            "the crossing re-renders every re-parsed layer once"
        );
        assert_eq!(renders, uploads, "every crossing render lands");
    }

    let tmp = tempfile::tempdir().unwrap();
    move_and_resize_commits_are_flat(500, tmp.path());
}

/// The n=2000 leg of the flatness gate — same asserts, off the default
/// path. Run with the release recipe (alongside the stage-split bench):
/// `cargo test -p dc-ui --release --test render_perf -- --ignored
/// --nocapture`.
#[test]
#[ignore = "n=2000 twin of the flatness gate (release recipe; the n=500 leg runs by default)"]
fn commits_scale_with_the_shape_at_2000() {
    let tmp = tempfile::tempdir().unwrap();
    move_and_resize_commits_are_flat(2000, tmp.path());
}
