// SPDX-License-Identifier: MIT OR Apache-2.0
//! Comparison 1: colour transforms, `rs_office_a11y::style::adjust` against
//! BetterOffice's `ooxml_drawingml` colour resolution.
//!
//! A disagreement is never made to pass by loosening the comparison. Every
//! case that differs by more than one step per channel is pinned with both
//! values; the test fails when a pinned case changes, disappears, or a new
//! one appears, so the documented list stays the true one.

use betteroffice_oracle::{colour, print_table};

const BASES: [(&str, &str); 9] = [
    ("black", "000000"),
    ("white", "FFFFFF"),
    ("mid grey", "808080"),
    ("accent1", "4472C4"),
    ("accent2", "ED7D31"),
    ("accent3", "A5A5A5"),
    ("accent4", "FFC000"),
    ("accent5", "5B9BD5"),
    ("accent6", "70AD47"),
];

const CASES: [(&str, &[(&str, f64)]); 10] = [
    ("lumMod 50", &[("lumMod", 0.5)]),
    ("lumMod 75", &[("lumMod", 0.75)]),
    ("lumMod 20 + lumOff 80", &[("lumMod", 0.2), ("lumOff", 0.8)]),
    ("lumMod 60 + lumOff 40", &[("lumMod", 0.6), ("lumOff", 0.4)]),
    ("tint 40", &[("tint", 0.4)]),
    ("tint 60", &[("tint", 0.6)]),
    ("tint 80", &[("tint", 0.8)]),
    ("shade 50", &[("shade", 0.5)]),
    ("shade 75", &[("shade", 0.75)]),
    ("satMod 120", &[("satMod", 1.2)]),
];

/// All 90 DrawingML cases agree to within one step per channel. Until
/// commit abf6d2a the 40 `tint`/`shade` cases differed (we mixed the sRGB
/// values, BetterOffice mixes in linear light); this oracle found that, and
/// the engine now mixes in linear light too.
#[test]
fn drawingml_transforms_agree_with_betteroffice() {
    let mut rows = Vec::new();
    let mut differing = Vec::new();
    let mut summary: Vec<(String, usize, usize, i32)> = Vec::new();
    for (label, transforms) in CASES {
        let (mut agree, mut differ, mut worst) = (0, 0, 0);
        for (name, hex) in BASES {
            let ours = colour::ours(hex, transforms);
            let Some(theirs) = colour::theirs_drawingml(hex, transforms) else {
                rows.push(vec![name.into(), hex.into(), label.into(), ours, "-".into(), "-".into(), "not covered".into()]);
                continue;
            };
            let d = colour::distance(&ours, &theirs);
            worst = worst.max(d);
            let verdict = if d <= 1 {
                agree += 1;
                "agree"
            } else {
                differ += 1;
                differing.push((hex.to_string(), label.to_string(), ours.clone(), theirs.clone()));
                "DIFFER"
            };
            rows.push(vec![name.into(), hex.into(), label.into(), ours, theirs, d.to_string(), verdict.into()]);
        }
        summary.push((label.to_string(), agree, differ, worst));
    }
    print_table(
        "1. DrawingML colour transforms (tolerance: 1 step per channel)",
        &["base", "hex", "transform", "rs_office_a11y", "BetterOffice", "max diff", "verdict"],
        &rows,
    );
    print_table(
        "1. summary per transform",
        &["transform", "agree", "differ", "largest channel difference"],
        &summary
            .iter()
            .map(|(l, a, d, w)| vec![l.clone(), a.to_string(), d.to_string(), w.to_string()])
            .collect::<Vec<_>>(),
    );
    assert_eq!(rows.len(), 90);
    assert!(rows.iter().all(|r| r[6] != "not covered"));
    assert!(differing.is_empty(), "DrawingML cases that differ by more than one step: {differing:#?}");
}

fn srgb_to_linear(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(v: f64) -> f64 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn hex(rgb: [f64; 3]) -> String {
    let c = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    format!("{:02X}{:02X}{:02X}", c(rgb[0]), c(rgb[1]), c(rgb[2]))
}

/// The two candidate definitions of "keep this fraction, the rest is
/// white/black", written out here independently of both crates.
fn mix_in_srgb(base: &str, keep: f64, towards_white: bool) -> String {
    let target = if towards_white { 255.0 } else { 0.0 };
    hex(colour::rgb(base).map(|c| f64::from(c) * keep + target * (1.0 - keep)))
}

fn mix_in_linear_light(base: &str, keep: f64, towards_white: bool) -> String {
    let target = if towards_white { 1.0 } else { 0.0 };
    hex(colour::rgb(base).map(|c| {
        let linear = srgb_to_linear(f64::from(c) / 255.0) * keep + target * (1.0 - keep);
        linear_to_srgb(linear.clamp(0.0, 1.0)) * 255.0
    }))
}

/// Both implementations equal the linear-light formula on every DrawingML
/// tint and shade, and that formula is not the sRGB mix.
#[test]
fn drawingml_tint_and_shade_are_mixed_in_linear_light_by_both() {
    let mut rows = Vec::new();
    for (name, base) in BASES {
        for (kind, keep) in [("tint", 0.4), ("tint", 0.6), ("tint", 0.8), ("shade", 0.5), ("shade", 0.75)] {
            let white = kind == "tint";
            let ours = colour::ours(base, &[(kind, keep)]);
            let theirs = colour::theirs_drawingml(base, &[(kind, keep)]).unwrap();
            let (srgb, linear) = (mix_in_srgb(base, keep, white), mix_in_linear_light(base, keep, white));
            rows.push(vec![
                name.into(),
                format!("{kind} {}", (keep * 100.0) as u32),
                ours.clone(),
                theirs.clone(),
                linear.clone(),
                srgb.clone(),
            ]);
            assert!(colour::distance(&ours, &linear) <= 1, "{base} {kind} {keep}: ours {ours} is not the linear-light mix {linear}");
            assert!(
                colour::distance(&theirs, &linear) <= 1,
                "{base} {kind} {keep}: BetterOffice {theirs} is not the linear-light mix {linear}"
            );
        }
    }
    print_table(
        "1b. DrawingML tint/shade: both against the two candidate definitions",
        &["base", "transform", "rs_office_a11y", "BetterOffice", "= mix in linear light", "(mix in sRGB, for contrast)"],
        &rows,
    );
}

/// WordprocessingML `w:themeTint` / `w:themeShade`, as the byte Word writes.
/// Ours: `wordTint` / `wordShade`, which scale the HSL lightness.
/// BetterOffice: `ColorValue::theme_tint` / `theme_shade`, which multiply
/// each sRGB channel. The two differ by design since commit abf6d2a; ours is
/// the reading that reproduces the value Word stores (see the next test).
/// (base, modifier, ours, BetterOffice) for every case beyond one step.
const PINNED_WORD_DISAGREEMENTS: &[(&str, &str, &str, &str)] = &[
    ("4472C4", "themeShade 66", "192D50", "1B2E4E"),
    ("4472C4", "themeShade 80", "203965", "223962"),
    ("4472C4", "themeShade 99", "264478", "294476"),
    ("4472C4", "themeShade BF", "2F5496", "335593"),
    ("4472C4", "themeShade F2", "3C6BBE", "416CBA"),
    ("ED7D31", "themeShade 33", "351805", "2F190A"),
    ("ED7D31", "themeShade 66", "693009", "5F3214"),
    ("ED7D31", "themeShade 80", "843C0C", "773F19"),
    ("ED7D31", "themeShade 99", "9E480E", "8E4B1D"),
    ("ED7D31", "themeShade BF", "C55A11", "B25E25"),
    ("ED7D31", "themeShade F2", "EC7524", "E1772F"),
    ("5B9BD5", "themeShade 33", "0C1F30", "121F2B"),
    ("5B9BD5", "themeShade 66", "193F61", "243E55"),
    ("5B9BD5", "themeShade 80", "1F4F79", "2E4E6B"),
    ("5B9BD5", "themeShade 99", "255E91", "375D80"),
    ("5B9BD5", "themeShade BF", "2E75B5", "4474A0"),
    ("5B9BD5", "themeShade F2", "4F93D2", "5693CA"),
    ("70AD47", "themeTint 66", "C5E0B4", "C6DEB5"),
    ("70AD47", "themeTint 80", "B7D8A0", "B7D6A3"),
    ("70AD47", "themeTint 99", "A9D18E", "A9CE91"),
    ("70AD47", "themeTint BF", "93C572", "94C275"),
    ("70AD47", "themeTint F2", "76B64C", "77B150"),
];

#[test]
fn wordprocessing_theme_tint_and_shade_against_betteroffice() {
    let mut rows = Vec::new();
    let mut differing = Vec::new();
    let (mut tint_agree, mut shade_agree) = (0, 0);
    for (name, base) in BASES {
        for kind in ["tint", "shade"] {
            for byte in [0x33u8, 0x66, 0x80, 0x99, 0xBF, 0xF2] {
                let ours_name = if kind == "tint" { "wordTint" } else { "wordShade" };
                let label = format!("theme{}{} {byte:02X}", kind[..1].to_uppercase(), &kind[1..]);
                let ours = colour::ours(base, &[(ours_name, f64::from(byte) / 255.0)]);
                let theirs = colour::theirs_wordprocessing(base, kind, byte).unwrap();
                let d = colour::distance(&ours, &theirs);
                if d > 1 {
                    differing.push((base.to_string(), label.clone(), ours.clone(), theirs.clone()));
                } else if kind == "tint" {
                    tint_agree += 1;
                } else {
                    shade_agree += 1;
                }
                rows.push(vec![name.into(), label, ours, theirs, d.to_string(), if d <= 1 { "agree" } else { "DIFFER" }.into()]);
            }
        }
    }
    print_table(
        "1c. WordprocessingML themeTint / themeShade (ours: HSL lightness; BetterOffice: per sRGB channel)",
        &["base", "modifier", "rs_office_a11y", "BetterOffice", "max diff", "verdict"],
        &rows,
    );
    println!("\n-- 1c: {} of {} differ; agreeing: {tint_agree} tint, {shade_agree} shade", differing.len(), rows.len());
    println!("-- disagreements as pinned:");
    for (base, label, ours, theirs) in &differing {
        println!("    (\"{base}\", \"{label}\", \"{ours}\", \"{theirs}\"),");
    }
    let pinned: Vec<(String, String, String, String)> = PINNED_WORD_DISAGREEMENTS
        .iter()
        .map(|(a, b, c, d)| ((*a).into(), (*b).into(), (*c).into(), (*d).into()))
        .collect();
    assert_eq!(
        differing, pinned,
        "the set of disagreements changed: update the pinned list and docs/a11y/betteroffice-oracle.md"
    );
}

/// Agreement between the two is not correctness. Reference values that do
/// not come from either implementation: the colours Office shows for its
/// theme colours, and the value Word stores next to
/// `w:themeColor="accent1" w:themeShade="BF"` in its default Heading 1
/// style. They are recalled from Office's well-known palette, not measured
/// in this run (no Office application is driven here).
#[test]
fn office_reference_values() {
    let accent1 = "4472C4";
    let cases: [(&str, &[(&str, f64)], &str); 5] = [
        ("4472C4 Lighter 80% (lumMod 20 + lumOff 80)", &[("lumMod", 0.2), ("lumOff", 0.8)], "DAE3F3"),
        ("4472C4 Lighter 60% (lumMod 40 + lumOff 60)", &[("lumMod", 0.4), ("lumOff", 0.6)], "B4C7E7"),
        ("4472C4 Lighter 40% (lumMod 60 + lumOff 40)", &[("lumMod", 0.6), ("lumOff", 0.4)], "8FAADC"),
        ("4472C4 Darker 25% (lumMod 75)", &[("lumMod", 0.75)], "2F5597"),
        ("4472C4 Darker 50% (lumMod 50)", &[("lumMod", 0.5)], "203864"),
    ];
    let mut rows = Vec::new();
    let mut off = Vec::new();
    for (label, transforms, office) in cases {
        let ours = colour::ours(accent1, transforms);
        let theirs = colour::theirs_drawingml(accent1, transforms).unwrap();
        let (d_ours, d_theirs) = (colour::distance(&ours, office), colour::distance(&theirs, office));
        if d_ours > 1 || d_theirs > 1 {
            off.push(label.to_string());
        }
        rows.push(vec![label.into(), office.into(), ours, d_ours.to_string(), theirs, d_theirs.to_string()]);
    }
    // DrawingML shade: the outline PowerPoint draws for a default shape is
    // `<a:schemeClr val="accentN"><a:shade val="50000"/>`.
    for (base, office) in [("4472C4", "2F528F"), ("ED7D31", "AE5A21"), ("5B9BD5", "41719C"), ("70AD47", "507E32"), ("4F81BD", "385D8A")] {
        let ours = colour::ours(base, &[("shade", 0.5)]);
        let theirs = colour::theirs_drawingml(base, &[("shade", 0.5)]).unwrap();
        let (d_ours, d_theirs) = (colour::distance(&ours, office), colour::distance(&theirs, office));
        if d_ours > 1 || d_theirs > 1 {
            off.push(format!("{base} shade 50"));
        }
        rows.push(vec![format!("Default shape outline: {base} + shade 50"), office.into(), ours, d_ours.to_string(), theirs, d_theirs.to_string()]);
    }

    // Word: accent1 with themeShade BF is stored as 2F5496.
    let word = "2F5496";
    let ours = colour::ours(accent1, &[("wordShade", 191.0 / 255.0)]);
    let theirs = colour::theirs_wordprocessing(accent1, "shade", 0xBF).unwrap();
    rows.push(vec![
        "Word Heading 1: 4472C4 + themeShade BF".into(),
        word.into(),
        ours.clone(),
        colour::distance(&ours, word).to_string(),
        theirs.clone(),
        colour::distance(&theirs, word).to_string(),
    ]);
    print_table(
        "1d. Against Office's own values (recalled, not measured here)",
        &["case", "Office", "rs_office_a11y", "diff", "BetterOffice", "diff"],
        &rows,
    );
    assert!(off.is_empty(), "DrawingML cases that no longer reproduce the Office values: {off:?}");
    // Pinned: for a Word themeShade we give the value Word stores;
    // BetterOffice's per-channel multiply gives 335593, which Word does not.
    assert_eq!(ours, word);
    assert_eq!(theirs, "335593");
}
