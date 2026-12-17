//! Wall-clock budget harness (GitHub #221): the render_perf bench's
//! scenarios — open+settle, idle cached frames, a shape drag, a
//! resize-commit, a zoom sweep — timed median-of-K in WALL CLOCK
//! instead of stage counters, with `/proc/loadavg` noise detection.
//! The counter gates stay the CI contract; this layer reports
//! milliseconds and enforces budgets that are opt-in and RELATIVE to
//! a recorded baseline run — numbers are host-specific, so nothing
//! absolute is ever asserted (a DesignCraft-style flat 16 ms gate
//! does not transplant between machines).
//!
//! Under the sync seam like the counter bench (the shared `mount`
//! pins it): the same pipeline, and medians comparable across runs of
//! this harness. Informational by default; run with
//! `cargo test -p dc-ui --release --test perf_budget -- --ignored --nocapture`.
//!
//! ```text
//! record:  DC_PERF_SAVE_BASELINE=perf-gui.json cargo test -p dc-ui --release --test perf_budget -- --ignored --nocapture
//! drift:   DC_PERF_BASELINE=perf-gui.json      (same command — reports per-scenario deltas)
//! enforce: DC_PERF_BASELINE=perf-gui.json DC_PERF_STRICT=1   (same command — asserts)
//! ```
//!
//! `DC_PERF_RUNS` (default 5) tunes the runs per median,
//! `DC_PERF_MARGIN` (default 1.25) the budget multiplier, and
//! `DC_PERF_LOAD_THRESHOLD` (default 1.0, normalized by cpu count)
//! the noise gate. Record and enforce at the same fixture size (500
//! shapes below) — a baseline is only comparable to a run of the same
//! scenario set.

use dc::perf;
use dc_ui::app::App;

mod common;
use common::{many_shape_fixture, mount, press, pump_settled, release};

/// Read a numeric env override, or take the default; a value that
/// does not parse fails loudly rather than silently defaulting.
fn env_or<T: std::str::FromStr>(name: &str, default: T) -> T {
    match std::env::var(name) {
        Ok(raw) => raw
            .parse()
            .unwrap_or_else(|_| panic!("{name}={raw:?} does not parse")),
        Err(_) => default,
    }
}

#[test]
#[ignore = "wall-clock budget harness (#221); run with --release --ignored --nocapture; budgets via DC_PERF_BASELINE/DC_PERF_STRICT"]
fn wall_clock_scenarios_median_of_k_with_noise_detection() {
    let runs = env_or("DC_PERF_RUNS", 5usize);
    let load_threshold = env_or("DC_PERF_LOAD_THRESHOLD", 1.0f64);
    let margin = env_or("DC_PERF_MARGIN", 1.25f64);
    // The CLI's perf_cmd rejects these; a deliberate harness run
    // deserves the same refusal BEFORE minutes of measurement, not a
    // silently invalidated one — runs=0 reports zero while measuring
    // one, a NaN threshold disables noise detection entirely, and an
    // infinite margin admits any regression.
    assert!(runs >= 1, "DC_PERF_RUNS must be at least 1, got {runs}");
    assert!(
        load_threshold.is_finite() && load_threshold >= 0.0,
        "DC_PERF_LOAD_THRESHOLD must be a finite non-negative number, got {load_threshold}"
    );
    assert!(
        margin.is_finite() && margin > 0.0,
        "DC_PERF_MARGIN must be a finite positive number, got {margin}"
    );
    let bench = perf::Bench {
        runs,
        load_threshold,
    };

    let tmp = tempfile::tempdir().unwrap();
    // n=500, the flatness gate's default-suite leg size — per-frame
    // costs dominate noise, and the whole harness stays minutes-free
    // in release. The baseline must be recorded at the same n.
    const N_SHAPES: usize = 500;
    let path = many_shape_fixture(tmp.path(), N_SHAPES, 4);
    println!(
        "== wall-clock budgets (GitHub #221) — host: {}, {N_SHAPES} shapes, {} runs/scenario (+1 warm-up, untimed) ==",
        perf::hostname(),
        bench.runs
    );

    let mut samples = Vec::new();

    // --- open + fit-settle: the whole cold-open cost, a fresh
    //     harness per run (the closure IS the measured work) ---
    samples.push(
        perf::bench("open+settle", &bench, || {
            let mut h = mount(App::with_doc(&path));
            pump_settled(&mut h);
            Ok(())
        })
        .unwrap(),
    );

    // --- the interaction scenarios share one settled harness; each
    //     run times only its own window ---
    let mut h = mount(App::with_doc(&path));
    pump_settled(&mut h);

    samples.push(
        perf::bench("idle x20", &bench, || {
            for _ in 0..20 {
                h.run();
            }
            Ok(())
        })
        .unwrap(),
    );

    // --- drag: press, 8 preview moves, release (the commit frame
    //     included). Directions alternate run-to-run so the center
    //     shape stays under the canvas-center press forever — a MOVE
    //     commit re-renders nothing (#90), so the cost class is
    //     direction-invariant. ---
    let mut run_no = 0u32;
    samples.push(
        perf::bench("drag-move x8", &bench, || {
            run_no += 1;
            let sign = if run_no % 2 == 1 { 1.0 } else { -1.0 };
            let center = h.state().debug_canvas_rect().center();
            press(&mut h, center);
            for k in 1..=8u32 {
                h.hover_at(center + egui::vec2(k as f32 * 4.0 * sign, -(k as f32 * 3.0) * sign));
                h.run();
            }
            release(&mut h, center + egui::vec2(32.0 * sign, -24.0 * sign));
            Ok(())
        })
        .unwrap(),
    );

    // --- resize: the top-right handle, 4 preview moves, the release
    //     commit's full-page re-raster. Directions alternate
    //     run-to-run (the drag scenario's pattern): every grow is
    //     undone by the next shrink, so the shape oscillates between
    //     two bounded sizes — the measured work stays the same
    //     whatever DC_PERF_RUNS is, and the handle never leaves the
    //     canvas. Every sample asserts its commit through the stage
    //     counters (the flatness gate's own signal — one layer
    //     re-render per resize), so a sample that silently stopped
    //     resizing fails the run instead of timing hover-only frames.
    //     ---
    let mut resize_run_no = 0u32;
    samples.push(
        perf::bench("resize x4", &bench, || {
            resize_run_no += 1;
            let sign = if resize_run_no % 2 == 1 { 1.0 } else { -1.0 };
            h.state()
                .debug_sel()
                .expect("shape selected after the drag");
            let corners = h
                .state()
                .debug_sel_corners()
                .expect("handles for selection");
            let counters_before = dc_ui::perf::snapshot();
            press(&mut h, corners[1]);
            for k in 1..=4u32 {
                h.hover_at(
                    corners[1] + egui::vec2(k as f32 * 8.0 * sign, -(k as f32 * 5.0) * sign),
                );
                h.run();
            }
            release(&mut h, corners[1] + egui::vec2(32.0 * sign, -20.0 * sign));
            let renders = dc_ui::perf::diff(&counters_before, &dc_ui::perf::snapshot())
                .into_iter()
                .find(|s| s.stage == "page/render")
                .map(|s| s.count)
                .unwrap_or(0);
            assert_eq!(
                renders, 1,
                "every resize sample must commit its resize (one layer re-render)"
            );
            Ok(())
        })
        .unwrap(),
    );

    // --- zoom sweep: every run sweeps 2.0 → 1.25 → … → 2.0 (five
    //     settled crossings, tree reuse — the counter gate's
    //     parse-zero twin); the warm-up run leaves the harness at
    //     2.0, so every timed run starts from the same zoom. ---
    samples.push(
        perf::bench("zoom sweep x4", &bench, || {
            for &z in &[1.25f32, 1.5, 1.75, 2.0] {
                h.state_mut().set_zoom_for_test(z);
                // The changed frame counts settle=0; the re-bucket
                // posts on the fourth frame (settle = SETTLE_FRAMES).
                for _ in 0..4 {
                    h.run();
                }
            }
            Ok(())
        })
        .unwrap(),
    );

    // --- report ---
    for s in &samples {
        let noise = if s.noisy { "  NOISY" } else { "" };
        println!(
            "{:<16} median {:>9.1} ms  min {:>9.1} ms  max {:>9.1} ms{noise}",
            s.name, s.median_ms, s.min_ms, s.max_ms
        );
    }

    // The comparison baseline loads BEFORE the save, not after: a run
    // that records and enforces against the SAME file must compare
    // against the PREVIOUS run's medians, never against its own.
    let baseline = std::env::var("DC_PERF_BASELINE")
        .map(|base| {
            let baseline = perf::load_baseline(std::path::Path::new(&base)).unwrap();
            println!(
                "baseline: host {}, recorded {}",
                baseline.host,
                perf::unix_to_utc_string(baseline.recorded_unix)
            );
            baseline
        })
        .ok();

    if let Ok(out) = std::env::var("DC_PERF_SAVE_BASELINE") {
        perf::save_baseline(std::path::Path::new(&out), &samples).unwrap();
        println!("baseline written to {out} ({} scenarios)", samples.len());
    }

    let strict = std::env::var("DC_PERF_STRICT").is_ok_and(|v| v == "1");
    if strict && baseline.is_none() {
        panic!("DC_PERF_STRICT=1 requires DC_PERF_BASELINE — there is nothing to enforce without a recorded run (the CLI's --strict requires --baseline for the same reason)");
    }

    match baseline {
        Some(baseline) => {
            let budgets = perf::budgets(&samples, &baseline, margin);
            for b in &budgets {
                match (b.baseline_ms, b.over_pct()) {
                    (Some(base_ms), Some(pct)) => println!(
                        "{:<16} {:>9.1} ms vs baseline {:>9.1} ms — {pct:+.1}% OVER budget (×{})",
                        b.name, b.median_ms, base_ms, b.margin
                    ),
                    (Some(base_ms), None) => println!(
                        "{:<16} {:>9.1} ms vs baseline {:>9.1} ms — within ×{}",
                        b.name, b.median_ms, base_ms, b.margin
                    ),
                    (None, _) => println!(
                        "{:<16} {:>9.1} ms — no baseline entry (re-record over this scenario set)",
                        b.name, b.median_ms
                    ),
                }
            }
            if strict {
                let failures = perf::strict_failures(&budgets);
                assert!(
                    failures.is_empty(),
                    "wall-clock budget failures:\n  {}",
                    failures.join("\n  ")
                );
                println!("strict budgets: all scenarios within ×{margin} on a quiet machine");
            }
        }
        None => println!("no DC_PERF_BASELINE set — informational only"),
    }
}
