//! #452 A16 (DS-023): installed font families, enumerated OFF the UI
//! thread. `dc::raster::font_db()` is a lazy `OnceLock` whose first
//! call loads every system font — that first call must never sit on
//! a UI frame, so the enumeration runs once on a background thread
//! and the app polls its answer per frame.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, OnceLock};

/// Sort, dedupe, and canonically order a family-name stream — the
/// pure core behind the enumeration (unit-tested hermetically; the
/// thread just feeds it the database's face families).
pub(crate) fn canonical_families<I: IntoIterator<Item = String>>(names: I) -> Vec<String> {
    let mut out: Vec<String> = names.into_iter().collect();
    out.sort();
    out.dedup();
    out
}

/// The process-wide enumeration ANSWER: whoever drains the channel
/// first parks the result here, so every [`FontFamilies`] instance —
/// and every instance created after a dropped app — reads the same
/// completion instead of a consumed channel (CodeRabbit on #452).
fn shared_answer() -> &'static Mutex<Option<Vec<String>>> {
    static ANSWER: OnceLock<Mutex<Option<Vec<String>>>> = OnceLock::new();
    ANSWER.get_or_init(|| Mutex::new(None))
}

/// The process-wide enumeration channel: ONE detached thread, started
/// by the first [`FontFamilies`] construction (an app instance — or
/// a test harness — never pays for a second). Native targets only:
/// wasm32 has no threads (and no system-font walk to offload) — the
/// browser build constructs and simply stays Loading rather than
/// panicking on `thread::spawn` (CodeRabbit on #452).
#[cfg(not(target_arch = "wasm32"))]
fn enumerated() -> &'static Mutex<Receiver<Vec<String>>> {
    static RX: OnceLock<Mutex<Receiver<Vec<String>>>> = OnceLock::new();
    RX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("dc-font-enumeration".into())
            .spawn(move || {
                // The vendored complex-script faces must reach the
                // pending list BEFORE the database's one-time build:
                // this thread can beat the UI side's theme setup to
                // the first `font_db()` call, and a database built
                // without them never sees them again (the OnceLock
                // reads pending faces only once — CodeRabbit on
                // #452). Idempotent, so the theme's own call stacks
                // nothing.
                dc::register_complex_script_faces();
                // The ONE first touch of the font database — off the
                // UI thread by construction.
                let db = dc::raster::font_db();
                let names: Vec<String> = db
                    .faces()
                    .flat_map(|face| face.families.iter().map(|(n, _)| n.clone()))
                    .collect();
                let _ = tx.send(canonical_families(names));
            })
            .expect("spawn the font enumeration thread");
        Mutex::new(rx)
    })
}

/// Drain the background answer into the shared slot — one
/// non-blocking try_recv per frame.
#[cfg(not(target_arch = "wasm32"))]
fn drain_answer() {
    if shared_answer().lock().unwrap().is_some() {
        return;
    }
    if let Ok(names) = enumerated().lock().unwrap().try_recv() {
        *shared_answer().lock().unwrap() = Some(names);
    }
}

#[cfg(target_arch = "wasm32")]
fn drain_answer() {}

/// The enumeration's state machine: `Loading` until the background
/// task's answer arrives, then `Ready` with the canonical names. The
/// answer is an `Arc` so the per-frame [`TabCtx`](crate::ribbon::TabCtx)
/// snapshot carries it by reference (#453 B10), never a copy.
pub(crate) struct FontFamilies {
    state: Option<Arc<Vec<String>>>,
    /// The test seam's channel; `None` reads the process-global one.
    rx: Option<Receiver<Vec<String>>>,
}

impl FontFamilies {
    /// Attach to the ONE background enumeration.
    pub(crate) fn spawn() -> Self {
        // No threads and no system-font walk on wasm (see
        // `enumerated`) — and a machine that stayed Loading forever
        // would leave the combo empty and reject EVERY typed name
        // (CodeRabbit on PR #716). The wasm "installed" set is the
        // vendored database itself, so enumerate it synchronously:
        // a handful of embedded faces, no directory walk. The
        // vendored complex-script drop registers the same way the
        // native thread does, BEFORE the database's one-time build.
        #[cfg(target_arch = "wasm32")]
        {
            dc::register_complex_script_faces();
            let db = dc::raster::font_db();
            let names: Vec<String> = db
                .faces()
                .flat_map(|face| face.families.iter().map(|(n, _)| n.clone()))
                .collect();
            return Self {
                state: Some(Arc::new(canonical_families(names))),
                rx: None,
            };
        }
        // Attaching runs the get_or_init — the thread starts here,
        // after the app is up, never on the first frame's critical
        // path.
        #[cfg(not(target_arch = "wasm32"))]
        let _ = enumerated();
        Self {
            state: None,
            rx: None,
        }
    }

    /// Test seam: a machine fed by an explicit channel.
    #[cfg_attr(not(test), allow(dead_code))] // only the A16 interaction test feeds it directly
    pub(crate) fn from_channel(rx: Receiver<Vec<String>>) -> Self {
        Self {
            state: None,
            rx: Some(rx),
        }
    }

    /// Drain the answer if it has arrived — one non-blocking try_recv
    /// per frame.
    pub(crate) fn poll(&mut self) {
        if self.state.is_some() {
            return;
        }
        let answer = match &self.rx {
            Some(rx) => rx.try_recv().ok(),
            None => {
                drain_answer();
                shared_answer().lock().unwrap().clone()
            }
        };
        if let Some(names) = answer {
            self.state = Some(Arc::new(names));
        }
    }

    /// The families once the enumeration answered; `None` = Loading.
    pub(crate) fn ready(&self) -> Option<&[String]> {
        self.state.as_ref().map(|a| a.as_slice())
    }

    /// #453 B10: the shared answer for the per-frame `TabCtx`
    /// snapshot — a cheap Arc clone, `None` while Loading.
    pub(crate) fn ready_arc(&self) -> Option<Arc<Vec<String>>> {
        self.state.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loading until the answer arrives, Ready after — exactly once.
    #[test]
    fn loading_then_ready() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut f = FontFamilies::from_channel(rx);
        f.poll();
        assert!(f.ready().is_none(), "no answer yet: still loading");
        // The thread canonicalizes; the machine passes the answer
        // through verbatim.
        tx.send(vec!["Alpha".to_string(), "Zeta".to_string()])
            .unwrap();
        f.poll();
        let want: Vec<String> = ["Alpha", "Zeta"].iter().map(|s| s.to_string()).collect();
        assert_eq!(f.ready(), Some(want.as_slice()), "sorted answer");
        // A late second message never replaces the first (there is
        // no second — but the drain stays closed either way).
        f.poll();
        assert_eq!(f.ready(), Some(want.as_slice()));
    }

    /// The pure core: sorted, deduped, case preserved (canonical
    /// spellings from the database, not lowercased collisions).
    #[test]
    fn canonical_families_sort_and_dedupe() {
        let out = canonical_families(vec![
            "Liberation Sans".to_string(),
            "Carlito".to_string(),
            "Carlito".to_string(),
            "Arial".to_string(),
        ]);
        assert_eq!(out, vec!["Arial", "Carlito", "Liberation Sans"]);
        assert!(canonical_families(Vec::<String>::new()).is_empty());
    }
}
