//! Tracked-corpus round-trip regression (#97 §6 item 9): every
//! rights-clean package committed to the repo — the blank starter
//! document plus the #87 built-in stencil catalog (Visio-derived
//! masters repackaged into synthetic `.vssx` groupings, per the owner
//! decision of 2026-10-25) — must survive parse → write → parse with
//! an unchanged model and an unchanged part inventory. This is the
//! in-repo subset of the full 679-file local corpus exercise (which
//! stays a manual run against the untracked `Sample/Office16`
//! install, save for the ruleset templates the ignored test below
//! pins): it catches "unmodeled real construct" escapes the
//! synthetic fixtures cannot, because these are repackaged real
//! masters.

use std::path::{Path, PathBuf};

fn corpus_files() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![root.join("../dc-core/assets/blank.vsdx")];
    let stencils = root.join("../dc-ui/assets/stencils");
    let mut vssx: Vec<_> = std::fs::read_dir(&stencils)
        .expect("stencil catalog directory")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "vssx"))
        .collect();
    vssx.sort();
    assert!(
        vssx.len() > 300,
        "expected the full #87 catalog, found {}",
        vssx.len()
    );
    files.extend(vssx);
    files
}

/// The always-green subset (#97 §6 item 9: "10–20 rights-clean
/// fixtures"): the blank starter plus a deterministic stride over the
/// #87 catalog — bounded runtime (~6 s) so it runs on every push.
fn subset_files() -> Vec<PathBuf> {
    let mut all = corpus_files();
    let stencils: Vec<PathBuf> = all
        .split_off(1) // blank.vsdx stays
        .into_iter()
        .step_by(19)
        .collect();
    all.extend(stencils);
    all
}

/// The full 374-stencil catalog run (≈112 s debug) — the release
/// recipe: `cargo test -p vsdx --release --test corpus -- --ignored`.
#[test]
#[ignore = "full-catalog twin (release recipe); the strided subset runs by default"]
fn full_catalog_round_trips_losslessly() {
    let tmp = tempfile::tempdir().unwrap();
    round_trip_all(&corpus_files(), tmp.path());
}

#[test]
fn tracked_corpus_subset_round_trips_losslessly() {
    let tmp = tempfile::tempdir().unwrap();
    round_trip_all(&subset_files(), tmp.path());
}

/// The ruleset templates of the LOCAL corpus (#470): the shipped
/// templates under `Sample/Office16` that carry `visio/validation.xml`
/// round-trip with the part modeled — re-serialized from the model and
/// canonically equal to the source, never copied. That install is not in
/// the repo, so this is a local recipe rather than a CI test:
/// `cargo test -p vsdx --test corpus shipped_ruleset -- --ignored`.
#[test]
#[ignore = "needs the untracked Sample/Office16 install (local recipe in the doc comment)"]
fn shipped_ruleset_templates_round_trip_as_modeled_parts() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let corpus = root.join("../../../Sample/Office16/Visio Content/1033");
    assert!(corpus.is_dir(), "corpus not found at {}", corpus.display());
    let files: Vec<PathBuf> = std::fs::read_dir(&corpus)
        .expect("corpus directory")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        // The install spells its extensions in upper case.
        .filter(|p| {
            p.extension().is_some_and(|e| {
                ["vstx", "vssx", "vsdx"]
                    .iter()
                    .any(|known| e.eq_ignore_ascii_case(*known))
            })
        })
        .filter(|p| carries_validation(p))
        .collect();
    assert!(
        !files.is_empty(),
        "no ruleset templates under {}",
        corpus.display()
    );
    let tmp = tempfile::tempdir().unwrap();
    // One file a slice, so `round_trip_all` always writes the first name.
    let out = tmp.path().join("rt-0.vsdx");
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy();
        // The model and the part inventory survive.
        round_trip_all(std::slice::from_ref(path), tmp.path());
        let doc = vsdx::parse::parse(path).unwrap();
        let validation = doc
            .validation
            .as_ref()
            .unwrap_or_else(|| panic!("corpus {name}: the validation part is not modeled"));
        assert!(
            vsdx::write::modeled_parts(&doc).contains(&validation.part),
            "corpus {name}: {} rides as a verbatim part",
            validation.part
        );
        let written = vsdx::Package::open(&out).unwrap();
        let (source, written) = (
            doc.package
                .as_ref()
                .unwrap()
                .part(&validation.part)
                .unwrap(),
            written.part(&validation.part).unwrap(),
        );
        assert_ne!(
            source, written,
            "corpus {name}: the validation part was copied, not re-serialized"
        );
        assert_eq!(
            vsdx::canonical_form(source),
            vsdx::canonical_form(written),
            "corpus {name}: canonical XML of the validation part differs"
        );
    }
    eprintln!(
        "{} ruleset templates round-trip with the part modeled",
        files.len()
    );
}

/// Whether the package carries a validation part, read off the archive
/// alone — cheaper than parsing every package to find the few that do.
fn carries_validation(path: &Path) -> bool {
    let file = std::fs::File::open(path).ok();
    let Some(mut archive) = file.and_then(|f| zip::ZipArchive::new(f).ok()) else {
        return false;
    };
    (0..archive.len()).any(|i| {
        archive.by_index(i).is_ok_and(|entry| {
            entry
                .name()
                .is_ok_and(|n| n.eq_ignore_ascii_case("visio/validation.xml"))
        })
    })
}

fn round_trip_all(files: &[PathBuf], dir: &std::path::Path) {
    for (i, path) in files.iter().enumerate() {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let doc = match vsdx::parse::parse(path) {
            Ok(d) => d,
            Err(e) => panic!("corpus {name}: parse failed: {e:#}"),
        };
        let out = dir.join(format!("rt-{i}.vsdx"));
        vsdx::write::save(&doc, &out)
            .unwrap_or_else(|e| panic!("corpus {name}: save failed: {e:#}"));
        let back = vsdx::parse::parse(&out)
            .unwrap_or_else(|e| panic!("corpus {name}: re-parse failed: {e:#}"));
        assert!(
            doc.same_model(&back),
            "corpus {name}: model changed across the round-trip"
        );
        let before: Vec<_> = doc
            .package
            .as_ref()
            .map(|p| p.part_names())
            .unwrap_or_default();
        let after: Vec<_> = back
            .package
            .as_ref()
            .map(|p| p.part_names())
            .unwrap_or_default();
        assert_eq!(before, after, "corpus {name}: part inventory changed");
    }
}
