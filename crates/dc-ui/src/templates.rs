//! The New-from-template gallery's shipped index and on-demand fetch
//! (GitHub #111, owner decision 2026-11-10).
//!
//! The gallery pulls Microsoft's PUBLIC no-login template set at
//! runtime: the 42 direct CDN `.vstx`/`.vsdx` downloads behind the
//! "Featured Visio templates" support page, enumerated below as a
//! curated seed index (name / category / exact URL — refreshed per
//! release; the support page's HTML is never parsed). Downloads are
//! strictly user-initiated (a card click) and land in the app's
//! template folder under My Shapes, where the cached file becomes the
//! entry's identity — the #104 disk-first pattern. Previews are
//! rendered by our own renderer from the downloaded file; the
//! support-page PNGs are never hotlinked.
//!
//! Cleanroom: the end user's runtime download is not redistribution.
//! No Microsoft bytes live in this repo, its tests, or its release
//! artifacts — only the names, categories, and URLs of the public
//! index (facts, not content).

// #511: the reader trait rides the native-only download.
#[cfg(not(target_arch = "wasm32"))]
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// One curated gallery entry: the template's display name (the index
/// key the support page itself uses), its category, and the exact CDN
/// URL (verified `HTTP 200`, no sign-in, 2026-11-10). Names stay
/// English proper nouns — they identify the downloadable artifact,
/// like a master's NameU — while categories translate as chrome.
pub struct TemplateEntry {
    pub name: &'static str,
    pub category: Category,
    pub url: &'static str,
}

/// The gallery's category vocabulary — the support page's desktop
/// taxonomy (observed Visio behavior, fair to mirror), display order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    General,
    Flowcharts,
    Networks,
    FloorPlans,
    SoftwareDatabase,
    Azure,
    Aws,
    Schedules,
    Business,
    Engineering,
}

impl Category {
    /// Translated display name (#246: resolved per call, so a language
    /// switch re-renders the gallery).
    pub fn label(self) -> String {
        match self {
            Category::General => crate::i18n::strs().msg_category_general(),
            Category::Flowcharts => crate::i18n::strs().msg_category_flowcharts(),
            Category::Networks => crate::i18n::strs().msg_category_networks(),
            Category::FloorPlans => crate::i18n::strs().msg_category_floor_plans(),
            Category::SoftwareDatabase => crate::i18n::strs().msg_category_software_database(),
            Category::Azure => crate::i18n::strs().msg_category_azure(),
            Category::Aws => crate::i18n::strs().msg_category_aws(),
            Category::Schedules => crate::i18n::strs().msg_category_schedules(),
            Category::Business => crate::i18n::strs().msg_category_business(),
            Category::Engineering => crate::i18n::strs().msg_category_engineering(),
        }
    }
}

/// The 42-entry seed index (2026-11-10 enumeration, owner-verified
/// end-to-end: every URL answered 200 with no sign-in, and four
/// samples parsed clean through `dc inspect`). A `static`, not a
/// `const`: a const slices a fresh copy into every use site, so
/// `by_slug` lookups would answer a different instantiation's
/// address than the gallery iterates (pointer identity across uses
/// only holds over one static).
pub static CATALOG: &[TemplateEntry] = &[
    // General
    TemplateEntry { name: "Computer block diagram", category: Category::General, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16403437.vsdx" },
    TemplateEntry { name: "Property buying flow", category: Category::General, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16403429.vsdx" },
    // Flowcharts
    TemplateEntry { name: "Basic flowchart", category: Category::Flowcharts, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf11712902.vstx" },
    TemplateEntry { name: "Simple cross-functional flowchart", category: Category::Flowcharts, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf56636647.vstx" },
    TemplateEntry { name: "BPMN cross-functional chart", category: Category::Flowcharts, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16393606.vstx" },
    // Networks
    TemplateEntry { name: "Basic home network", category: Category::Networks, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf78855695.vstx" },
    TemplateEntry { name: "Office network plan", category: Category::Networks, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16403889.vsdx" },
    TemplateEntry { name: "Star network diagram", category: Category::Networks, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16403888.vsdx" },
    TemplateEntry { name: "Detailed network", category: Category::Networks, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf33958593.vstx" },
    TemplateEntry { name: "Ethernet LAN diagram", category: Category::Networks, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16393633.vstx" },
    // Floor plans
    TemplateEntry { name: "Floor plan", category: Category::FloorPlans, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16393871.vstx" },
    TemplateEntry { name: "Social-distancing floor plan, U.S.", category: Category::FloorPlans, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf33393545.vstx" },
    TemplateEntry { name: "Social-distancing floor plan, Metric", category: Category::FloorPlans, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf12087500.vstx" },
    // Software and database
    TemplateEntry { name: "SDLC waterfall process", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16403474.vsdx" },
    TemplateEntry { name: "UML class with interface", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf56596082.vsdx" },
    TemplateEntry { name: "Basic UML sequence", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf44565379.vsdx" },
    TemplateEntry { name: "Basic UML use case", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf11670301.vsdx" },
    TemplateEntry { name: "Basic UML communication", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf22725921.vsdx" },
    TemplateEntry { name: "Basic UML component", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf33765020.vsdx" },
    TemplateEntry { name: "Login-registry activity", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf56142499.vsdx" },
    TemplateEntry { name: "Basic UML deployment", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf22667440.vsdx" },
    TemplateEntry { name: "UML state: ATM", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf11406762.vsdx" },
    TemplateEntry { name: "UML database for employees", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf33998165.vsdx" },
    TemplateEntry { name: "Bank Account database", category: Category::SoftwareDatabase, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf22876660.vsdx" },
    // Azure
    TemplateEntry { name: "Jenkins Server on Azure", category: Category::Azure, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf66956692.vsdx" },
    TemplateEntry { name: "On-prem AD domains with Azure AD", category: Category::Azure, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf11735520.vsdx" },
    TemplateEntry { name: "Dev-Test deployment for PaaS", category: Category::Azure, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf56120631.vsdx" },
    // AWS
    TemplateEntry { name: "Chef Automate Architecture on AWS", category: Category::Aws, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf22747140.vsdx" },
    TemplateEntry { name: "Git to S3 Webhooks", category: Category::Aws, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf44960194.vsdx" },
    TemplateEntry { name: "SAP", category: Category::Aws, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf56005033.vsdx" },
    // Schedules
    TemplateEntry { name: "Expanded block timeline", category: Category::Schedules, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf55727920.vstx" },
    // Business
    TemplateEntry { name: "Organizational chart", category: Category::Business, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf33878858.vstx" },
    TemplateEntry { name: "Hierarchical organization chart", category: Category::Business, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16393630.vstx" },
    TemplateEntry { name: "Basic auditing", category: Category::Business, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf78098178.vstx" },
    TemplateEntry { name: "Credit approval process", category: Category::Business, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16403552.vsdx" },
    TemplateEntry { name: "HR Management System", category: Category::Business, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf66758849.vsdx" },
    TemplateEntry { name: "Inventory management", category: Category::Business, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf33862015.vsdx" },
    TemplateEntry { name: "Construction management", category: Category::Business, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf45362171.vsdx" },
    TemplateEntry { name: "Theater booking process", category: Category::Business, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf04165247.vstx" },
    TemplateEntry { name: "Marketing mix", category: Category::Business, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16403445.vsdx" },
    // Engineering
    TemplateEntry { name: "Basic electrical", category: Category::Engineering, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf89278354.vstx" },
    TemplateEntry { name: "SDL game process", category: Category::Engineering, url: "https://createcatalog.public.onecdn.static.microsoft/support/templates/en-us/tf16403432.vsdx" },
];

/// One authored offline starter (#111 S3): a Tarahi-authored `.vstx`
/// template embedded beside the stencils — pages, text, and
/// arrangement are ours; embedded masters are the already-vendored
/// built-in stencil bytes (the 2026-10-25 stencil-master exception,
/// cleared for authored starters 2026-12-13). The set is
/// reproducible from `cargo run -p dc --example gen-starter` — the
/// generator is the source of truth and the assets regenerate like
/// goldens (see `assets/templates/README.md`).
pub struct StarterEntry {
    pub name: &'static str,
    pub category: Category,
    pub bytes: &'static [u8],
}

/// The offline starter set (#111): always available — no network, no
/// cache, works on the web build where the CDN catalog is
/// native-only. A4/metric; US twins can follow the #156 twin pattern.
/// Names stay English proper nouns like the catalog's (they identify
/// the artifact), categories translate as chrome — and each is unique
/// against the catalog, so no two cards on the page share a caption.
pub static STARTERS: &[StarterEntry] = &[
    StarterEntry {
        name: "Simple flowchart",
        category: Category::Flowcharts,
        bytes: include_bytes!("../assets/templates/basic-flowchart.vstx"),
    },
    StarterEntry {
        name: "Basic diagram",
        category: Category::General,
        bytes: include_bytes!("../assets/templates/basic-diagram.vstx"),
    },
    StarterEntry {
        name: "Cross-functional flowchart",
        category: Category::Flowcharts,
        bytes: include_bytes!("../assets/templates/cross-functional-flowchart.vstx"),
    },
    StarterEntry {
        name: "Simple org chart",
        category: Category::Business,
        bytes: include_bytes!("../assets/templates/org-chart.vstx"),
    },
    StarterEntry {
        name: "Simple block diagram",
        category: Category::General,
        bytes: include_bytes!("../assets/templates/block-diagram.vstx"),
    },
    StarterEntry {
        name: "Simple network",
        category: Category::Networks,
        bytes: include_bytes!("../assets/templates/basic-network.vstx"),
    },
];

/// The starter with this display name.
pub fn starter_by_name(name: &str) -> Option<&'static StarterEntry> {
    STARTERS.iter().find(|s| s.name == name)
}

/// The categories the starter set populates, first-seen order — the
/// chip row's source on the web build, where the downloadable catalog
/// is absent and the starters are the only categorised content.
pub fn starter_categories() -> Vec<Category> {
    let mut out = Vec::new();
    for s in STARTERS {
        if !out.contains(&s.category) {
            out.push(s.category);
        }
    }
    out
}

/// The CDN host every catalog URL must live on — the exact-path
/// server the 2026-11-10 enumeration verified (also the guard the
/// URL-shape test pins, so a future edit cannot quietly point the
/// gallery somewhere else).
pub const CDN_HOST: &str = "createcatalog.public.onecdn.static.microsoft";

/// The categories that actually carry entries, in display order.
pub fn categories() -> Vec<Category> {
    let mut out = Vec::new();
    for e in CATALOG {
        if !out.contains(&e.category) {
            out.push(e.category);
        }
    }
    out
}

/// The entry's stable identity: the URL's file stem (the support
/// page's own `tf<id>` index key — the same id the launch links
/// carry). Doubles as the cache file stem.
pub fn slug(e: &TemplateEntry) -> String {
    Path::new(e.url)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The entry's package format, from the URL's extension (`.vstx`
/// template or `.vsdx` sample diagram — both parse through the same
/// reader and both serve as starting points).
pub fn format(e: &TemplateEntry) -> &'static str {
    if e.url.ends_with(".vstx") {
        "vstx"
    } else {
        "vsdx"
    }
}

/// Look a slug up in the catalog.
pub fn by_slug(slug: &str) -> Option<&'static TemplateEntry> {
    CATALOG.iter().find(|e| slug == self::slug(e))
}

/// Where the gallery's files live: `<My Shapes>/Templates` — the
/// download cache AND the user's save-as-`.vstx` drop folder (the
/// #104 My Shapes convention: real files the user can open, copy,
/// and inspect).
pub fn templates_dir(my_shapes: &Path) -> PathBuf {
    my_shapes.join("Templates")
}

/// The cache file a catalog entry opens through: the templates dir +
/// `<slug>.<ext>` (the cached file IS the entry's identity).
pub fn cache_path(dir: &Path, slug: &str, format: &str) -> PathBuf {
    dir.join(format!("{slug}.{format}"))
}

/// A plausible OPC package: a ZIP local-file-header (or end-of-central
/// / span-marker) magic up front. The CDN is exact-path and answers a
/// WRONG path with a 215-byte `BlobNotFound` XML stub over `HTTP 200`
/// (observed live) — content, not extension or status, decides.
pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(b"PK\x05\x06")
        || bytes.starts_with(b"PK\x07\x08")
}

/// A download's in-memory ceiling — the largest shipped template is a
/// few MB; anything past this is a server error, not a template.
#[cfg(not(target_arch = "wasm32"))]
const MAX_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;

/// One user-initiated fetch of a catalog entry. Blocking — call from
/// a worker thread. The response body is validated by content
/// ([`is_zip`]) before it counts: the observed failure modes (the
/// `BlobNotFound` XML stub, a truncated body, a redirect to an error
/// page) all fail the signature check and surface as errors, so a
/// dead index entry degrades to a status note, never a corrupt file.
///
/// Web (#511): unreachable — the gallery lists no catalog entries —
/// and ureq has no wasm build; the stub keeps the callers compiling.
#[cfg(not(target_arch = "wasm32"))]
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(60)))
            .build(),
    );
    let resp = agent.get(url).call().map_err(|e| format!("{e}"))?;
    let mut bytes = Vec::new();
    resp.into_body()
        .into_reader()
        .take(MAX_DOWNLOAD_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{e}"))?;
    if bytes.len() as u64 > MAX_DOWNLOAD_BYTES {
        return Err("the download exceeded 64 MiB".into());
    }
    if !is_zip(&bytes) {
        // A 200 that is not a package — the BlobNotFound stub shape.
        return Err("the server returned no template package".into());
    }
    // Completeness: a valid ZIP ends with an end-of-central-directory
    // record. `is_zip` alone accepts a truncated body that begins
    // with a local-file header (a clean-EOF short read), which would
    // be renamed into the cache and fail every later parse (review
    // round) — the EOCD must be in the tail before the file commits.
    if !has_eocd(&bytes) {
        return Err("the template package is incomplete".into());
    }
    Ok(bytes)
}

/// The #511 web stub: catalog downloads are native-only in v1 — the
/// gallery lists no catalog entries on wasm, so this never runs.
#[cfg(target_arch = "wasm32")]
pub fn download(_url: &str) -> Result<Vec<u8>, String> {
    Err("template downloads are native-only in the web build".into())
}

/// Whether the ZIP end-of-central-directory signature appears in the
/// body — every valid OPC package carries one (possibly followed by
/// only the archive comment, bounded well under the download ceiling).
#[cfg(not(target_arch = "wasm32"))]
fn has_eocd(bytes: &[u8]) -> bool {
    const TAIL: usize = 65_536 + 22; // max comment + the fixed record
    let tail = &bytes[bytes.len().saturating_sub(TAIL)..];
    // The LAST signature is the record (a ZIP ends with the EOCD and
    // its comment); the signature alone is not enough — the fixed
    // 22-byte record must be present whole, and the comment length
    // it declares must fit inside what was received (review round 3:
    // a body truncated right past the signature used to pass).
    let Some(pos) = tail.windows(4).rposition(|w| w == b"PK\x05\x06") else {
        return false;
    };
    let rec = &tail[pos..];
    if rec.len() < 22 {
        return false; // truncated mid-record
    }
    let comment = u16::from_be_bytes([rec[20], rec[21]]) as usize;
    rec.len() >= 22 + comment
}

/// The user's own templates in the templates dir (save-as-`.vstx`
/// output or manually dropped files): `.vstx`/`.vsdx` files whose
/// stem is not a catalog slug (those belong to their categories),
/// name-sorted like the My Shapes scan. Absent/unreadable dir →
/// empty — the gallery simply hides the section.
pub fn scan_user_templates(dir: Option<&Path>) -> Vec<(String, PathBuf)> {
    let Some(dir) = dir else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            // Dot entries are filesystem noise (the My Shapes scan's
            // rule) — not user templates.
            !p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
                && p.is_file()
                && p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("vstx") || x.eq_ignore_ascii_case("vsdx")
                })
        })
        .filter(|p| {
            // The catalog's CACHED files show under their categories:
            // exclude exactly the file a catalog entry opens (slug +
            // its own extension). A user file that merely shares a
            // slug stem with the other format (e.g. a `tf….vsdx`
            // beside a `.vstx` entry) stays reachable here — the
            // catalog card never opens it (review round).
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let ext = p
                .extension()
                .map(|x| x.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            !by_slug(&stem).is_some_and(|e| format(e) == ext)
        })
        .map(|p| {
            let name = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string());
            (name, p)
        })
        .collect();
    out.sort_by_key(|(name, _)| name.to_lowercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #111 S3: the committed starter set is intact — unique names,
    /// every asset a complete ZIP package (local-header magic AND
    /// the EOCD record — the same completeness rule the download
    /// cache enforces) that parses with at least one page and
    /// renders through the shared renderer. The assets are generator
    /// output (`cargo run -p dc --example gen-starter`); this gate
    /// fails when a hand edit or a stale regeneration breaks one.
    /// Native-only like its helpers (parse/render are not wired on
    /// wasm test builds).
    #[cfg(all(test, not(target_arch = "wasm32")))]
    #[test]
    fn starters_are_unique_complete_and_renderable() {
        let mut names: Vec<&str> = STARTERS.iter().map(|s| s.name).collect();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(names.len(), before, "starter display names must be unique");
        // Unique against the CATALOG too: both sets paint caption
        // cards on the same New page, and an identically-captioned
        // pair reads as one duplicated template.
        for s in STARTERS {
            assert!(
                !CATALOG.iter().any(|e| e.name == s.name),
                "{:?} is already a catalog entry's name",
                s.name
            );
        }
        for s in STARTERS {
            assert!(is_zip(s.bytes), "{} is not a ZIP package", s.name);
            assert!(has_eocd(s.bytes), "{} lacks its EOCD record", s.name);
            let doc = vsdx::parse::parse_bytes(s.bytes)
                .unwrap_or_else(|e| panic!("{} does not parse: {e:#}", s.name));
            // A `.vstx` is a TEMPLATE package: the main part's content
            // type must say so, like every shipped Visio template — a
            // drawing-typed `.vstx` is a mislabeled drawing (the
            // writer preserves the parsed kind, so this also pins the
            // round-trip).
            assert_eq!(
                doc.main_content_type.as_deref(),
                Some(vsdx::opc::CT_TEMPLATE_MAIN),
                "{} does not declare itself a template",
                s.name
            );
            let page = doc
                .pages
                .first()
                .unwrap_or_else(|| panic!("{} carries no page", s.name));
            let svg = dc::svg::render_page(&doc, page)
                .unwrap_or_else(|e| panic!("{} does not render: {e:#}", s.name));
            assert!(svg.contains("<svg"), "{} renders no SVG", s.name);
        }
    }

    /// The catalog is the exact 2026-11-10 enumeration: 42 entries,
    /// unique names and unique URLs (the support page's own keys),
    /// every URL on the verified CDN host over https with the
    /// `tf<id>` file-name shape and a known extension.
    #[test]
    fn catalog_is_the_enumerated_seed_index() {
        assert_eq!(CATALOG.len(), 42, "the owner-verified 42-entry index");
        let mut names = std::collections::BTreeSet::new();
        let mut urls = std::collections::BTreeSet::new();
        let mut slugs = std::collections::BTreeSet::new();
        for e in CATALOG {
            assert!(names.insert(e.name), "duplicate name {}", e.name);
            assert!(urls.insert(e.url), "duplicate url {}", e.url);
            assert!(
                e.url.starts_with(&format!("https://{CDN_HOST}/")),
                "{url}",
                url = e.url
            );
            assert!(
                e.url.ends_with(".vstx") || e.url.ends_with(".vsdx"),
                "{url}",
                url = e.url
            );
            let slug = slug(e);
            assert!(slugs.insert(slug.clone()), "duplicate slug {slug}");
            assert!(slug.starts_with("tf"), "the tf<id> key: {slug}");
            assert_eq!(slug.len(), 10, "tf + 9 digits: {slug}");
            assert!(slug[2..].chars().all(|c| c.is_ascii_digit()), "{slug}");
            assert_eq!(
                format(e),
                if e.url.ends_with(".vstx") {
                    "vstx"
                } else {
                    "vsdx"
                }
            );
            // Round-trip: a slug resolves back to its entry.
            assert!(std::ptr::eq(by_slug(&slug).unwrap(), e));
        }
        // 15 .vstx + 27 .vsdx — the comment's own split.
        assert_eq!(
            CATALOG.iter().filter(|e| e.url.ends_with(".vstx")).count(),
            15
        );
        assert_eq!(
            CATALOG.iter().filter(|e| e.url.ends_with(".vsdx")).count(),
            27
        );
    }

    /// Categories come out in display order, once each, and every one
    /// carries at least one entry.
    #[test]
    fn categories_are_ordered_and_nonempty() {
        let cats = categories();
        assert_eq!(
            cats,
            vec![
                Category::General,
                Category::Flowcharts,
                Category::Networks,
                Category::FloorPlans,
                Category::SoftwareDatabase,
                Category::Azure,
                Category::Aws,
                Category::Schedules,
                Category::Business,
                Category::Engineering,
            ]
        );
        for c in &cats {
            assert!(CATALOG.iter().any(|e| e.category == *c), "{c:?} empty");
        }
    }

    /// Content validation: ZIP magics pass, the observed BlobNotFound
    /// XML stub and other 200-status garbage fail.
    #[test]
    fn zip_signature_decides() {
        assert!(is_zip(b"PK\x03\x04rest-of-package"));
        assert!(is_zip(b"PK\x05\x06"));
        assert!(is_zip(b"PK\x07\x08"));
        assert!(!is_zip(b"\xef\xbf\xbb<?xml BlobNotFound"));
        assert!(!is_zip(b""));
        assert!(!is_zip(b"<html>redirect</html>"));
    }

    /// Completeness: the EOCD record must be present before a body
    /// counts as a package — a lone local-header magic (a truncated
    /// transfer that still read cleanly to EOF) is rejected so it
    /// never reaches the cache rename (review round).
    /// #511: the helper is native-only (its caller, the download, is)
    /// — the test matches its gate so a wasm test build resolves it.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    #[test]
    fn zip_completeness_requires_the_eocd_record() {
        // A whole EOCD: the 22-byte fixed record (comment len 0).
        let eocd = [
            0x50, 0x4b, 0x05, 0x06, // signature
            0, 0, 0, 0, // disks
            0, 0, 0, 0, // entry counts
            0, 0, 0, 0, 0, 0, 0, 0, // cd size + offset
            0, 0, // comment length: 0
        ];
        assert_eq!(eocd.len(), 22);
        let mut whole: Vec<u8> = vec![0x50, 0x4b, 0x03, 0x04, 1, 2, 3, 4];
        whole.extend_from_slice(&eocd);
        assert!(
            has_eocd(&whole),
            "a package with its whole EOCD is complete"
        );
        // The declared comment rides along and fits.
        let mut commented = whole.clone();
        let n = commented.len();
        commented[n - 2] = 0;
        commented[n - 1] = 3;
        commented.extend_from_slice(b"abc");
        assert!(
            has_eocd(&commented),
            "a declared comment that fits is complete"
        );
        assert!(
            !has_eocd(&[0x50, 0x4b, 0x03, 0x04, 1, 2, 3, 4]),
            "a truncated body (local header only) is incomplete"
        );
        // A body ending right after the SIGNATURE: the record is
        // truncated, not complete (round 3 — this used to pass).
        assert!(
            !has_eocd(&[0x50, 0x4b, 0x03, 0x04, 1, 2, 3, 4, 0x50, 0x4b, 0x05, 0x06]),
            "the signature without the record is incomplete"
        );
        // A whole record whose declared comment overruns the body.
        let mut short_comment = whole.clone();
        let n = short_comment.len();
        short_comment[n - 2] = 0;
        short_comment[n - 1] = 5; // declares 5 comment bytes, none sent
        assert!(
            !has_eocd(&short_comment),
            "a declared comment that overruns the body is incomplete"
        );
        assert!(
            !has_eocd(b"\xef\xbf\xbb<?xml BlobNotFound"),
            "the stub has no EOCD"
        );
    }

    /// The scan lists user `.vstx`/`.vsdx` files name-sorted, skips
    /// the catalog's cached slug files and non-template entries, and
    /// degrades to empty without a dir.
    #[test]
    fn user_templates_scan() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for name in [
            "zeta.vstx",
            "Alpha.vstx",
            "sample.vsdx",
            "note.txt",
            ".hidden.vstx",
            "tf11712902.vstx", // the catalog's cached Basic flowchart
            "tf11712902.vsdx", // shares the slug, other format: LISTED
            "tf16403437.vsdx", // a .vsdx entry's own cache name: excluded
        ] {
            std::fs::write(dir.join(name), b"PK\x03\x04synthetic").unwrap();
        }
        let names: Vec<String> = scan_user_templates(Some(dir))
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(names, vec!["Alpha", "sample", "tf11712902", "zeta"]);
        assert!(scan_user_templates(None).is_empty());
        let missing = tmp.path().join("never-created");
        assert!(scan_user_templates(Some(&missing)).is_empty());
    }

    /// The cache path is the dir + `<slug>.<ext>`; the templates dir
    /// sits under My Shapes beside the #104 built-ins.
    #[test]
    fn paths_are_derived_from_the_dir() {
        let dir = templates_dir(Path::new("/home/u/Documents/My Shapes"));
        assert_eq!(dir, Path::new("/home/u/Documents/My Shapes/Templates"));
        assert_eq!(
            cache_path(&dir, "tf11712902", "vstx"),
            dir.join("tf11712902.vstx")
        );
    }

    /// Authored starter text blocks use live size formulas (no stale
    /// cached V), so resizing a shape or swimlane keeps labels centered
    /// and lane headings hugging the top edge — and network drop-column
    /// labels stay clear of the vertical connector at every width
    /// (PR #558 review).
    #[test]
    fn starter_text_blocks_track_resizes_and_clear_network_drops() {
        let find_by_text = |doc: &vsdx::Document, want: &str| -> (i64, i64) {
            let p = &doc.pages[0];
            let sh = p
                .shapes
                .iter()
                .find(|s| s.sheet.text.as_deref().map(str::trim) == Some(want))
                .unwrap_or_else(|| panic!("missing shape {want:?}"));
            (p.id, sh.id)
        };
        let resize = |doc: &mut vsdx::Document, page_id: i64, shape_id: i64, w: f64, h: f64| {
            let p = doc.pages.iter_mut().find(|p| p.id == page_id).unwrap();
            let sh = vsdx::model::find_shape_by_id_mut(&mut p.shapes, shape_id).unwrap();
            sh.sheet
                .set_cell("Width", vsdx::Cell::value(format!("{w:.6}")));
            sh.sheet
                .set_cell("Height", vsdx::Cell::value(format!("{h:.6}")));
            sh.sheet
                .set_cell("LocPinX", vsdx::Cell::value(format!("{:.6}", w / 2.0)));
            sh.sheet
                .set_cell("LocPinY", vsdx::Cell::value(format!("{:.6}", h / 2.0)));
        };

        // 1. Master shape (Simple flowchart -> "Process step").
        let mut fc =
            vsdx::parse::parse_bytes(starter_by_name("Simple flowchart").unwrap().bytes).unwrap();
        let (p, id) = find_by_text(&fc, "Process step");
        resize(&mut fc, p, id, 3.0, 1.5);
        let tb = dc::svg::text_block(&fc, &fc.pages[0], id).unwrap();
        assert!((tb.pin.0 - 1.5).abs() < 1e-4, "pin.x={}", tb.pin.0);
        assert!((tb.pin.1 - 0.75).abs() < 1e-4, "pin.y={}", tb.pin.1);
        assert!((tb.size.0 - 3.25).abs() < 1e-4, "size.w={}", tb.size.0);
        assert!((tb.size.1 - 1.5).abs() < 1e-4, "size.h={}", tb.size.1);

        // 2. Swimlane rectangle (Cross-functional flowchart -> "Customer").
        let mut xf =
            vsdx::parse::parse_bytes(starter_by_name("Cross-functional flowchart").unwrap().bytes)
                .unwrap();
        let (p, id) = find_by_text(&xf, "Customer");
        resize(&mut xf, p, id, 6.5, 4.0);
        let tb = dc::svg::text_block(&xf, &xf.pages[0], id).unwrap();
        assert!((tb.pin.0 - 3.25).abs() < 1e-4, "lane pin.x={}", tb.pin.0);
        assert!(
            (tb.pin.1 - (4.0 - 0.19)).abs() < 1e-4,
            "lane heading must hug top edge: pin.y={}",
            tb.pin.1
        );
        assert!((tb.size.0 - 6.5).abs() < 1e-4, "lane width={}", tb.size.0);
        assert!((tb.size.1 - 0.25).abs() < 1e-4, "lane strip={}", tb.size.1);

        // 3. Network drop-column labels ("Internet" and "Router") sit
        // right of the center-column drop at authoring size AND after
        // resize.
        let mut net =
            vsdx::parse::parse_bytes(starter_by_name("Simple network").unwrap().bytes).unwrap();
        for label in ["Internet", "Router"] {
            let (p, id) = find_by_text(&net, label);
            let sh = vsdx::model::find_shape_by_id(&net.pages[0].shapes, id).unwrap();
            let chain = dc_core::scope::shape_chain(&net, p, id).unwrap();
            let w = net
                .resolve_cell(sh, &chain, "Width")
                .and_then(|c| c.numeric())
                .unwrap();
            let tb = dc::svg::text_block(&net, &net.pages[0], id).unwrap();
            let left = tb.pin.0 - tb.loc_pin.0;
            assert!(
                left > w * 0.5 + 0.05,
                "{label} block left ({left:.4}) must clear center drop ({:.4})",
                w * 0.5
            );
        }
        let (p, id) = find_by_text(&net, "Internet");
        resize(&mut net, p, id, 2.0, 1.2);
        let tb = dc::svg::text_block(&net, &net.pages[0], id).unwrap();
        let left = tb.pin.0 - tb.loc_pin.0;
        assert!(
            (left - (1.0 + 0.08)).abs() < 1e-4,
            "resized Internet block left ({left:.4}) stays 0.08\" right of center"
        );
    }

    /// The cross-functional flowchart's "No" loop-back is statically
    /// glued to the right-edge connection points of "Done?" and
    /// "Handle request": moving "Handle request" upward keeps both ends
    /// on the right faces and routes a right-side detour clear of the
    /// forward center-column edge (PR #558 review).
    #[test]
    fn cross_functional_no_branch_keeps_right_detour_on_move() {
        let doc =
            vsdx::parse::parse_bytes(starter_by_name("Cross-functional flowchart").unwrap().bytes)
                .unwrap();
        let mut ed = dc_core::Editor::new(doc);
        let page_id = ed.doc.pages[0].id;
        let by_text = |doc: &vsdx::Document, want: &str| -> i64 {
            doc.pages[0]
                .shapes
                .iter()
                .find(|s| s.sheet.text.as_deref().map(str::trim) == Some(want))
                .unwrap_or_else(|| panic!("missing shape {want:?}"))
                .id
        };
        let handle = by_text(&ed.doc, "Handle request");
        let done = by_text(&ed.doc, "Done?");
        let no_conn = by_text(&ed.doc, "No");

        let shape_rect = |doc: &vsdx::Document, id: i64| -> (f64, f64, f64, f64) {
            let sh = vsdx::model::find_shape_by_id(&doc.pages[0].shapes, id).unwrap();
            let chain = dc_core::scope::shape_chain(doc, page_id, id).unwrap();
            let g = |n: &str| {
                doc.resolve_cell(sh, &chain, n)
                    .and_then(|c| c.numeric())
                    .unwrap()
            };
            let (px, py, w, h, lx, ly) = (
                g("PinX"),
                g("PinY"),
                g("Width"),
                g("Height"),
                g("LocPinX"),
                g("LocPinY"),
            );
            (px - lx, py - ly, w, h)
        };
        let done_r = shape_rect(&ed.doc, done);
        let handle_r0 = shape_rect(&ed.doc, handle);

        // Move "Handle request" up by 0.3" and run the app's reroute.
        let reroute = crate::cmd::RerouteConnectors::new(&ed.doc, page_id, vec![handle]);
        let new_py = handle_r0.1 + handle_r0.3 / 2.0 + 0.3;
        ed.apply(dc_core::commands::SetCell::new(
            dc_core::Scope::Shape {
                page: page_id,
                shape: handle,
            },
            "PinY",
            vsdx::Cell::value(format!("{new_py:.6}")),
        ))
        .unwrap();
        ed.apply(reroute).unwrap();

        let handle_r1 = shape_rect(&ed.doc, handle);
        let conn = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, no_conn).unwrap();
        let num = |n: &str| conn.sheet.cell(n).and_then(|c| c.numeric()).unwrap();
        let (bx, by, ex, ey) = (num("BeginX"), num("BeginY"), num("EndX"), num("EndY"));
        assert!(
            (bx - (done_r.0 + done_r.2)).abs() < 1e-3
                && (by - (done_r.1 + done_r.3 / 2.0)).abs() < 1e-3,
            "No Begin stayed on Done?'s right midpoint: ({bx:.4},{by:.4})"
        );
        assert!(
            (ex - (handle_r1.0 + handle_r1.2)).abs() < 1e-3
                && (ey - (handle_r1.1 + handle_r1.3 / 2.0)).abs() < 1e-3,
            "No End tracked Handle request's new right midpoint: ({ex:.4},{ey:.4})"
        );
        let geo = conn.sheet.sections_named("Geometry")[0];
        let pts: Vec<(f64, f64)> = geo
            .rows
            .iter()
            .filter(|r| !r.is_deleted())
            .map(|r| {
                (
                    r.cell("X").and_then(|c| c.numeric()).unwrap(),
                    r.cell("Y").and_then(|c| c.numeric()).unwrap(),
                )
            })
            .collect();
        assert!(
            pts.len() >= 4,
            "No branch kept its multi-segment detour: {pts:?}"
        );
        assert!(
            pts[1].0 > 0.1 && pts[pts.len() - 2].0 > 0.1,
            "No detour must run strictly right of the right edges: {pts:?}"
        );
        // The "No" label's vertical pin tracks the updated span.
        let tb = dc::svg::text_block(&ed.doc, &ed.doc.pages[0], no_conn).unwrap();
        assert!(
            (tb.pin.1 - (ey - by) / 2.0).abs() < 1e-3,
            "No label stayed vertically centered: pin.y={} vs half-span {}",
            tb.pin.1,
            (ey - by) / 2.0
        );
    }
}
