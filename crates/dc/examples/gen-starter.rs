//! Dev helper: generate a starter `.vstx` template (#111 step S1 —
//! the generator skeleton later steps grow into the offline starter
//! set). Starts from the same embedded blank document File → New
//! uses, adds plain-geometry shapes through the dc-core command
//! layer (undoable, exactly as a user authors), and writes the file
//! through the app's crash-safe save path — so a committed starter
//! asset is always reproducible from source. No Microsoft content:
//! pages, text, and arrangement are ours (cleanroom policy).
//!
//! Step S1 scope: one page, three labeled rectangles, no masters.
//! Step S2 extends this with masters from the vendored built-in
//! stencils and the real Basic Flowchart layout.
//!
//! Usage: `cargo run -p dc --example gen-starter -- [out.vstx]`
//! (default `starter.vstx` in the working directory). Verify the
//! emitted file with `dc roundtrip <it> -o out.vsdx --verify` and
//! `dc inspect <it>`.

use anyhow::{Context, Result};
use dc_core::commands::{next_shape_id, AddShape};
use dc_core::Editor;
use vsdx::model::{Attrs, Cell, Row, Section, Shape, Sheet, SheetChild};

/// One plain-geometry labeled rectangle — the S1 starter's only shape
/// kind. Geometry rows are formula-authored (`Width*1`, `Height*1`)
/// so the outline tracks a later resize, the pin sits at the shape's
/// center the Visio way, and the text seeds both the model text and
/// the raw escaped form the writer emits (the `SetText` convention).
fn rectangle(
    doc: &vsdx::Document,
    page: i64,
    label: &str,
    pin: (f64, f64),
    size: (f64, f64),
) -> Shape {
    let id = next_shape_id(doc, page);
    let mut sheet = Sheet::default();
    for (name, v) in [
        ("PinX", pin.0),
        ("PinY", pin.1),
        ("Width", size.0),
        ("Height", size.1),
        ("LocPinX", size.0 / 2.0),
        ("LocPinY", size.1 / 2.0),
    ] {
        sheet.set_cell(name, Cell::value(format!("{v:.6}")));
    }
    sheet.text = Some(label.to_string());
    sheet.text_raw = Some(
        label
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;"),
    );
    let formula = |f: &str| Cell {
        v: None,
        f: Some(f.to_string()),
        ..Cell::default()
    };
    let corner = |ix: i64, t: &str, x: &str, y: &str| Row {
        ix,
        t: Some(t.to_string()),
        cells: vec![("X".to_string(), formula(x)), ("Y".to_string(), formula(y))],
        ..Row::default()
    };
    sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".to_string(),
        ix: 0,
        rows: vec![
            corner(1, "MoveTo", "0", "0"),
            corner(2, "LineTo", "Width*1", "0"),
            corner(3, "LineTo", "Width*1", "Height*1"),
            corner(4, "LineTo", "0", "Height*1"),
            corner(5, "LineTo", "0", "0"),
        ],
        ..Section::default()
    }));
    let attrs: Attrs = vec![
        ("ID".to_string(), id.to_string()),
        ("Type".to_string(), "Shape".to_string()),
        ("LineStyle".to_string(), "0".to_string()),
        ("FillStyle".to_string(), "0".to_string()),
        ("TextStyle".to_string(), "0".to_string()),
    ];
    Shape {
        id,
        name_u: Some(format!("Rectangle.{id}")),
        type_: Some("Shape".to_string()),
        line_style: Some(0),
        fill_style: Some(0),
        text_style: Some(0),
        attrs,
        sheet,
        ..Shape::default()
    }
}

fn main() -> Result<()> {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "starter.vstx".to_string());
    let out = std::path::Path::new(&out);

    let mut ed = Editor::new_blank();
    let page = ed
        .doc
        .pages
        .first()
        .map(|p| p.id)
        .context("the blank document carries no page")?;
    // Page extent for layout; the blank is US-Letter portrait.
    let page_sheet = ed.doc.page_by_id(page).and_then(|p| p.sheet());
    let dim = |n: &str, fallback: f64| {
        page_sheet
            .and_then(|s| s.cell(n))
            .and_then(|c| c.numeric())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(fallback)
    };
    let (w, h) = (dim("PageWidth", 8.5), dim("PageHeight", 11.0));

    // Three labeled rectangles down the page's middle — the skeleton
    // step S2 grows into the real Basic Flowchart starter.
    let step = h / 4.0;
    for (i, label) in ["Start", "Process", "End"].into_iter().enumerate() {
        let shape = rectangle(
            &ed.doc,
            page,
            label,
            (w / 2.0, h - step * (i as f64 + 1.0)),
            (2.5, 0.75),
        );
        ed.apply(AddShape {
            page,
            parent: None,
            shape,
        })?;
    }

    ed.save_as(out)
        .with_context(|| format!("saving starter template to {}", out.display()))?;
    let shapes = ed.doc.page_by_id(page).map(|p| p.shapes.len()).unwrap_or(0);
    println!("wrote {} — {shapes} shapes on page {page}", out.display());
    Ok(())
}
