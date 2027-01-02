//! Geometry-section semantics: NoShow inheritance, deleted-row export, authored connector arcs, and the inline/master Geometry merge with Rel* fractions.

use super::*;

/// #12 specimen class: a container-heading shape whose master
/// Geometry section is gated by a section-level `NoShow` cell, and a
/// page instance carrying only sparse row caches (no section cells).
/// The merge must inherit the flag, and the formula must re-evaluate
/// per instance so a restyled instance shows its band again even
/// against a stale master cache.
#[test]
fn geometry_noshow_inherits_and_formula_reevaluates() {
    let urow = |n: &str, v: f64| Row {
        n: Some(n.into()),
        cells: vec![(
            "Value".into(),
            Cell {
                v: Some(format!("{v}")),
                ..Cell::default()
            },
        )],
        ..Row::default()
    };
    let grow = |ix: i64, t: &str, x: f64, y: f64| Row {
        ix,
        t: Some(t.into()),
        cells: vec![
            ("X".into(), Cell::value(format!("{x}"))),
            ("Y".into(), Cell::value(format!("{y}"))),
        ],
        ..Row::default()
    };
    // Heading master: band rect 2.0 × 0.5 with a style-gated NoShow.
    let heading_master = |cstyle: f64, noshow_f: Option<&str>| -> vsdx::Master {
        let mut sh = Shape {
            id: 8,
            ..Shape::default()
        };
        let set = |sheet: &mut Sheet, n: &str, v: f64| {
            sheet.set_cell(n, Cell::value(format!("{v}")));
        };
        set(&mut sh.sheet, "Width", 2.0);
        set(&mut sh.sheet, "Height", 0.5);
        sh.sheet.children.push(SheetChild::Section(Section {
            name: "User".into(),
            rows: vec![urow("hidden", 0.0), urow("CStyle", cstyle)],
            ..Section::default()
        }));
        sh.sheet.children.push(SheetChild::Section(Section {
            name: "Geometry".into(),
            ix: 0,
            cells: vec![
                ("NoFill".into(), Cell::value("0".to_string())),
                ("NoLine".into(), Cell::value("0".to_string())),
                (
                    "NoShow".into(),
                    Cell {
                        v: Some("1".into()),
                        f: noshow_f.map(str::to_string),
                        ..Cell::default()
                    },
                ),
            ],
            rows: vec![
                grow(1, "MoveTo", 0.0, 0.0),
                grow(2, "LineTo", 2.0, 0.0),
                grow(3, "LineTo", 2.0, 0.5),
                grow(4, "LineTo", 0.0, 0.5),
                grow(5, "LineTo", 0.0, 0.0),
            ],
            ..Section::default()
        }));
        vsdx::Master {
            id: 42,
            shapes: vec![sh],
            ..Default::default()
        }
    };
    // Sparse instance: only two row caches, no section-level cells —
    // exactly how Visio writes inline copies of master geometry.
    let inst = Shape {
        id: 1228,
        master: Some(42),
        master_shape: Some(8),
        ..Shape::default()
    };
    let mut inst = inst;
    inst.sheet.set_cell("Width", Cell::value("4.0"));
    inst.sheet.set_cell("Height", Cell::value("0.5"));
    inst.sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        ix: 0,
        rows: vec![grow(1, "MoveTo", 0.0, 0.0), grow(2, "LineTo", 4.0, 0.0)],
        ..Section::default()
    }));

    // Plain style (CStyle=1): the formula hides the band — the
    // utilisation.vsdx heading case.
    let doc = Document {
        masters: vec![heading_master(1.0, Some("OR(User.hidden,User.CStyle<>4)"))],
        ..Document::default()
    };
    let mut out = String::new();
    render_all_geometry(&doc, None, &inst, &[], 4.0, 0.5, (0.0, 0.0), &mut out);
    assert!(
        !out.contains("<path"),
        "NoShow'd section must not draw: {out}"
    );

    // Restyled (CStyle=4): the formula re-evaluates to visible even
    // though the master's cached NoShow V=1 says hidden.
    let doc = Document {
        masters: vec![heading_master(4.0, Some("OR(User.hidden,User.CStyle<>4)"))],
        ..Document::default()
    };
    let mut out = String::new();
    render_all_geometry(&doc, None, &inst, &[], 4.0, 0.5, (0.0, 0.0), &mut out);
    assert!(
        out.contains("<path"),
        "formula must beat the stale cache: {out}"
    );
    assert!(
        out.contains("4.00000"),
        "row merge must scale master X into instance units: {out}"
    );

    // Cache-only flag (no formula): the cached V=1 still hides.
    let doc = Document {
        masters: vec![heading_master(4.0, None)],
        ..Document::default()
    };
    let mut out = String::new();
    render_all_geometry(&doc, None, &inst, &[], 4.0, 0.5, (0.0, 0.0), &mut out);
    assert!(!out.contains("<path"), "cached NoShow must hide: {out}");
}

/// #293: a `Del="1"` geometry row stays deleted — an OWN row
/// carrying values (what 0.2.15's corrupted save wrote: the
/// diagonal into row 3) renders nothing, and the phantom jump the
/// row used to feed is gone (the #294 part-4 prediction).
#[test]
fn export_drops_deleted_geometry_rows() {
    // A vertical connector whose deleted row 3 carries the master's
    // hook values (the saved-by-0.2.15 corruption shape), crossed
    // by a horizontal one.
    let mut s = shape_at(5, (3.5, 2.3047), 0.25, 2.2031, 0.0);
    s.sheet.set_cell("ObjType", Cell::value("2"));
    let mut sec = Section {
        name: "Geometry".into(),
        ix: 0,
        ..Section::default()
    };
    sec.rows = vec![
        Row {
            t: Some("MoveTo".into()),
            ix: 1,
            cells: vec![("X".to_string(), Cell::value("0.125"))],
            ..Row::default()
        },
        Row {
            t: Some("LineTo".into()),
            ix: 2,
            cells: vec![
                ("X".to_string(), Cell::value("0.125")),
                ("Y".to_string(), Cell::value("2.2031")),
            ],
            ..Row::default()
        },
        Row {
            t: Some("LineTo".into()),
            ix: 3,
            attrs: vec![("Del".to_string(), "1".to_string())],
            cells: vec![
                ("X".to_string(), Cell::value("1")),
                ("Y".to_string(), Cell::value("-1")),
            ],
            ..Row::default()
        },
    ];
    s.sheet.children.push(SheetChild::Section(sec));
    // The A→B twin: a horizontal connector at page y = 2.297 that
    // BOTH the vertical run (x = 3.5) and the deleted hook (its
    // page chord runs (3.5, 3.4)→(4.375, 0.2)) would cross.
    let mut ab = shape_at(6, (3.0, 2.2969), 3.0, 0.0, 0.0);
    ab.sheet.set_cell("ObjType", Cell::value("2"));
    let mut asec = Section {
        name: "Geometry".into(),
        ix: 0,
        ..Section::default()
    };
    asec.rows = vec![
        Row {
            t: Some("MoveTo".into()),
            ix: 1,
            cells: vec![("X".to_string(), Cell::value("0"))],
            ..Row::default()
        },
        Row {
            t: Some("LineTo".into()),
            ix: 2,
            cells: vec![("X".to_string(), Cell::value("3"))],
            ..Row::default()
        },
    ];
    ab.sheet.children.push(SheetChild::Section(asec));
    let (doc, page) = page_fixture(vec![ab, s]);
    let svg = render_page(&doc, &page).unwrap();
    // The diagonal hook (local (0.125,2.2)→(1,−1) → page
    // (3.5,3.4)→(4.375,0.2)) draws nothing.
    assert!(
        !svg.contains("4.37500"),
        "the deleted row's diagonal is not drawn"
    );
    // The crossing hops once — the phantom jump the deleted row
    // fed is gone.
    assert_eq!(
        svg.matches(r#"data-dc="hop-arc""#).count(),
        1,
        "one hop ARC at the real crossing"
    );
}

/// #294 review: an AUTHORED shallow ArcTo on a connector is a
/// curve — the semicircle band leaves it alone, and with no
/// crossing nothing replaces it.
#[test]
fn export_preserves_authored_shallow_connector_arcs() {
    let mut s = shape_at(1, (3.0, 5.0), 4.0, 0.0, 0.0);
    s.sheet.set_cell("ObjType", Cell::value("2"));
    let mut sec = Section {
        name: "Geometry".into(),
        ix: 0,
        ..Section::default()
    };
    sec.rows = vec![
        Row {
            t: Some("MoveTo".into()),
            ix: 1,
            cells: vec![
                ("X".to_string(), Cell::value("0")),
                ("Y".to_string(), Cell::value("0")),
            ],
            ..Row::default()
        },
        Row {
            t: Some("ArcTo".into()),
            ix: 2,
            cells: vec![
                ("X".to_string(), Cell::value("4")),
                ("Y".to_string(), Cell::value("0")),
                ("A".to_string(), Cell::value("0.25")),
            ],
            ..Row::default()
        },
    ];
    s.sheet.children.push(SheetChild::Section(sec));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(svg.contains(" A "), "the shallow arc renders as an arc");
    assert!(
        !svg.contains(r##"data-dc="line-jumps""##),
        "no crossing, no overlay"
    );
}

/// The inline/master Geometry merge pairs SECTIONS by IX and keeps
/// inherited Rel* coordinates as fractions (CodeRabbit on PR #381): an
/// inline copy that keeps only Geometry IX=1 takes IX=1's section
/// cells (not IX=0's NoShow), and its RelLineTo's inherited X stays
/// 0.75 of the width for the painter to scale.
#[test]
fn merged_geometry_pairs_sections_by_ix_and_keeps_rel_fractions() {
    let section = |ix: i64, rows: Vec<Row>, cells: Vec<(String, Cell)>| {
        SheetChild::Section(Section {
            name: "Geometry".into(),
            ix,
            rows,
            cells,
            ..Section::default()
        })
    };
    let mut master = shape_at(1, (0.5, 0.5), 1.0, 1.0, 0.0);
    master.sheet.children.push(section(
        0,
        vec![geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)])],
        vec![("NoShow".into(), Cell::value("1"))],
    ));
    master.sheet.children.push(section(
        1,
        vec![
            geo_row(1, "RelMoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "RelLineTo", &[("X", 0.75), ("Y", 0.5)]),
        ],
        vec![],
    ));
    let mut inst = shape_at(1, (4.0, 5.0), 4.0, 1.0, 0.0);
    inst.master = Some(7);
    inst.sheet.children.push(section(
        1,
        vec![
            geo_row(1, "RelMoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "RelLineTo", &[("Y", 0.25)]),
        ],
        vec![],
    ));
    let (mut doc, _page) = page_fixture(vec![inst.clone()]);
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![master],
        ..vsdx::model::Master::default()
    });
    let chain = [&inst];
    let env = shape_env(&doc, &inst, &chain);
    let merged = crate::svg::shape_layer::merged_own_geometry(&doc, &inst, &chain, 4.0, 1.0, &env);
    assert_eq!(merged.len(), 1);
    assert!(
        merged[0].cell("NoShow").is_none(),
        "IX=1 has no NoShow; IX=0's must not leak in"
    );
    let x = merged[0].rows[1]
        .cell("X")
        .and_then(|c| c.numeric())
        .expect("the inherited X");
    assert!((x - 0.75).abs() < 1e-9, "a fraction, unscaled: {x}");
}

#[test]
fn merged_geometry_keeps_relative_arc_controls_as_fractions() {
    let mut master = shape_at(1, (0.5, 0.5), 1.0, 1.0, 0.0);
    push_geo(
        &mut master,
        vec![geo_row(
            1,
            "RelEllipticalArcTo",
            &[
                ("X", 0.75),
                ("Y", 0.5),
                ("A", 0.25),
                ("B", 0.25),
                ("C", 0.5),
                ("D", 2.0),
            ],
        )],
    );
    let mut inst = shape_at(1, (4.0, 5.0), 4.0, 2.0, 0.0);
    inst.master = Some(7);
    push_geo(&mut inst, vec![geo_row(1, "RelEllipticalArcTo", &[])]);

    let (mut doc, _page) = page_fixture(vec![inst.clone()]);
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![master],
        ..vsdx::model::Master::default()
    });
    let chain = [&inst];
    let env = shape_env(&doc, &inst, &chain);
    let merged = crate::svg::shape_layer::merged_own_geometry(&doc, &inst, &chain, 4.0, 2.0, &env);
    let row = &merged[0].rows[0];
    for (name, expected) in [
        ("X", 0.75),
        ("Y", 0.5),
        ("A", 0.25),
        ("B", 0.25),
        ("C", 0.5),
        ("D", 2.0),
    ] {
        assert_eq!(
            row.cell(name).and_then(|c| c.numeric()),
            Some(expected),
            "{name}"
        );
    }
}

/// An inherited Rel* FORMULA still evaluates live in the instance env
/// when the inline copy dropped the whole row; only a literal fraction
/// passes through unscaled (CodeRabbit on PR #381).
#[test]
fn merged_geometry_evaluates_inherited_rel_formulas() {
    let mut master = shape_at(1, (0.5, 0.5), 1.0, 1.0, 0.0);
    let mut line = geo_row(3, "RelLineTo", &[("X", 0.25), ("Y", 0.5)]);
    line.cells[0].1.f = Some("Width/4".into());
    push_geo(
        &mut master,
        vec![
            geo_row(1, "RelMoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "RelLineTo", &[("X", 0.5), ("Y", 0.0)]),
            line,
        ],
    );
    let mut inst = shape_at(1, (4.0, 5.0), 4.0, 1.0, 0.0);
    inst.master = Some(7);
    // Row 3 dropped entirely; row 2 kept.
    push_geo(
        &mut inst,
        vec![
            geo_row(1, "RelMoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "RelLineTo", &[("X", 0.5), ("Y", 0.0)]),
        ],
    );
    let (mut doc, _page) = page_fixture(vec![inst.clone()]);
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![master],
        ..vsdx::model::Master::default()
    });
    let chain = [&inst];
    let env = shape_env(&doc, &inst, &chain);
    let merged = crate::svg::shape_layer::merged_own_geometry(&doc, &inst, &chain, 4.0, 1.0, &env);
    let row = merged[0]
        .rows
        .iter()
        .find(|r| r.ix == 3)
        .expect("the restored row");
    let num = |n: &str| row.cell(n).and_then(|c| c.numeric()).unwrap();
    assert!(
        (num("X") - 1.0).abs() < 1e-9,
        "Width/4 at width 4: {}",
        num("X")
    );
    assert!(
        (num("Y") - 0.5).abs() < 1e-9,
        "the literal fraction: {}",
        num("Y")
    );
}

/// Inherited Rel* cells follow the painter (CodeRabbit on PR #381): a
/// RelCubBezTo control point is a fraction (`rel_adjust` scales it at
/// paint time) and passes through, and so does a RelEllipticalArcTo's
/// A/B control point, which is a fraction too (#436).
#[test]
fn merged_geometry_passes_rel_arc_and_bezier_control_fractions_through() {
    let mut master = shape_at(1, (0.5, 0.5), 1.0, 1.0, 0.0);
    push_geo(
        &mut master,
        vec![
            geo_row(1, "RelMoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(
                2,
                "RelEllipticalArcTo",
                &[
                    ("X", 1.0),
                    ("Y", 0.0),
                    ("A", 0.5),
                    ("B", 0.5),
                    ("C", 0.0),
                    ("D", 1.0),
                ],
            ),
            geo_row(
                3,
                "RelCubBezTo",
                &[
                    ("X", 0.0),
                    ("Y", 0.0),
                    ("A", 0.5),
                    ("B", 0.5),
                    ("C", 0.25),
                    ("D", 0.25),
                ],
            ),
        ],
    );
    let mut inst = shape_at(1, (4.0, 5.0), 4.0, 2.0, 0.0);
    inst.master = Some(7);
    // The inline copy keeps X/Y only; A–D inherit.
    push_geo(
        &mut inst,
        vec![
            geo_row(1, "RelMoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "RelEllipticalArcTo", &[("X", 1.0), ("Y", 0.0)]),
            geo_row(3, "RelCubBezTo", &[("X", 0.0), ("Y", 0.0)]),
        ],
    );
    let (mut doc, _page) = page_fixture(vec![inst.clone()]);
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![master],
        ..vsdx::model::Master::default()
    });
    let chain = [&inst];
    let env = shape_env(&doc, &inst, &chain);
    let merged = crate::svg::shape_layer::merged_own_geometry(&doc, &inst, &chain, 4.0, 2.0, &env);
    let num = |ix: i64, n: &str| {
        merged[0]
            .rows
            .iter()
            .find(|r| r.ix == ix)
            .and_then(|r| r.cell(n))
            .and_then(|c| c.numeric())
            .unwrap_or_else(|| panic!("row {ix} {n}"))
    };
    assert!(
        (num(2, "A") - 0.5).abs() < 1e-9,
        "arc control stays a fraction: {}",
        num(2, "A")
    );
    assert!(
        (num(2, "B") - 0.5).abs() < 1e-9,
        "arc control stays a fraction: {}",
        num(2, "B")
    );
    assert!(
        (num(3, "A") - 0.5).abs() < 1e-9,
        "bezier control stays: {}",
        num(3, "A")
    );
    assert!(
        (num(3, "C") - 0.25).abs() < 1e-9,
        "bezier control stays: {}",
        num(3, "C")
    );
}
