// SPDX-License-Identifier: MIT OR Apache-2.0
//! Comparison 4: WordprocessingML styles.
//!
//! BetterOffice's `docx-parse` resolves `w:basedOn` when it reads
//! `styles.xml`, reads the document defaults, and resolves theme font
//! references. It does not combine run, paragraph style and defaults into
//! one "in effect" value at parse time (its layout crate does, and is not
//! linked here). Where a row needs that combination it is made with
//! BetterOffice's own public `merge_text_formatting`, in the order the
//! oracle gives it, and the row says so.

use betteroffice_oracle::{fixtures, print_table, verdict};
use docx_parse::{S9ParseOptions, TextFormatting, merge_text_formatting, parse_docx_s9_wire};
use ooxml_drawingml::resolve_color_value_to_hex_with_theme;
use rs_office_a11y::{NodeKind, Session, style};
use serde_json::{Value, json};

fn prop<'a>(trace: &'a style::StyleTrace, name: &str) -> &'a style::Computed {
    trace
        .properties
        .iter()
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

fn show(v: &Option<Value>) -> String {
    v.as_ref().map_or_else(|| "(none)".into(), Value::to_string)
}

fn some(v: &Value) -> Option<Value> {
    (!v.is_null()).then(|| v.clone())
}

#[test]
fn a_heading_against_betteroffice_docx_parse() {
    let bytes = fixtures::style_docx();
    let session = Session::open(&bytes, None).unwrap();
    let paragraphs: Vec<_> = session
        .snapshot()
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Paragraph)
        .collect();
    let heading = style::trace(session.package(), session.snapshot(), &paragraphs[0].id).unwrap();
    let body = style::trace(session.package(), session.snapshot(), &paragraphs[1].id).unwrap();

    let parsed = parse_docx_s9_wire(&bytes, S9ParseOptions::default()).unwrap();
    let package = parsed.document.package;
    let theme = package.theme.clone();
    let wire = serde_json::to_value(&package).unwrap();
    let paragraph = &wire["document"]["content"][0];
    let run = &paragraph["content"][0];
    let styles = wire["styles"]["styles"].as_array().unwrap();
    let style_of = |id: &str| styles.iter().find(|s| s["styleId"] == id).unwrap().clone();
    let heading1 = style_of("Heading1");
    let normal = style_of("Normal");
    let defaults = &wire["styles"]["docDefaults"];
    println!("\nBetterOffice docx-parse, as parsed:");
    println!("  paragraph 0      {}", paragraph["formatting"]);
    println!("  its run          {}", run["formatting"]);
    println!("  style Heading1   pPr {}  rPr {}", heading1["pPr"], heading1["rPr"]);
    println!("  style Normal     pPr {}  rPr {}", normal["pPr"], normal["rPr"]);
    println!("  docDefaults      pPr {}  rPr {}", defaults["pPr"], defaults["rPr"]);

    // Their merge, in the order we give it: defaults <- style <- run.
    let text = |v: &Value| -> Option<TextFormatting> {
        (!v.is_null()).then(|| serde_json::from_value(v.clone()).unwrap())
    };
    let merged = merge_text_formatting(
        merge_text_formatting(text(&defaults["rPr"]).as_ref(), text(&heading1["rPr"]).as_ref()).as_ref(),
        text(&run["formatting"]).as_ref(),
    );
    let merged = serde_json::to_value(&merged).unwrap();
    let body_merged = serde_json::to_value(merge_text_formatting(
        text(&defaults["rPr"]).as_ref(),
        text(&normal["rPr"]).as_ref(),
    ))
    .unwrap();
    let half_points = |v: &Value| v.as_f64().map(|hp| json!(hp / 2.0));

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut add = |what: &str, ours: Option<Value>, theirs: Option<Value>, how: &str| {
        rows.push(vec![what.to_string(), show(&ours), show(&theirs), verdict(&ours, &theirs).to_string(), how.to_string()]);
    };

    let size = prop(&heading, "font.sizePt");
    add(
        "heading: paragraph style id",
        Some(json!(heading.levels.get(1))),
        some(&paragraph["formatting"]["styleId"]).map(|id| json!(format!("paragraphStyle:{}", id.as_str().unwrap()))),
        "BetterOffice: parsed paragraph",
    );
    add(
        "heading: font size, direct on the run (pt)",
        size.value.clone(),
        half_points(&run["formatting"]["fontSize"]),
        "BetterOffice: parsed run (half-points / 2)",
    );
    add(
        "heading: font size the style states (pt)",
        size.overrides.first().map(|o| o.value.clone()),
        half_points(&heading1["rPr"]["fontSize"]),
        "BetterOffice: parsed style",
    );
    add(
        "heading: font size in the document defaults (pt)",
        size.overrides.get(1).map(|o| o.value.clone()),
        half_points(&defaults["rPr"]["fontSize"]),
        "BetterOffice: parsed docDefaults",
    );
    add(
        "heading: font size in effect (pt)",
        size.value.clone(),
        half_points(&merged["fontSize"]),
        "BetterOffice: merge_text_formatting; order defaults<-style<-run given by the oracle",
    );
    add(
        "heading: bold, from the style",
        prop(&heading, "font.bold").value.clone(),
        some(&merged["bold"]),
        "BetterOffice: merge_text_formatting; order given by the oracle",
    );
    add(
        "heading: outline level (ours is 1-based: w:val + 1)",
        prop(&heading, "paragraph.outlineLevel").value.clone(),
        heading1["pPr"]["outlineLevel"].as_f64().map(|v| json!(v as i64 + 1)),
        "BetterOffice: parsed style, w:val 0 shown + 1",
    );
    add(
        "heading: alignment inherited from Normal through basedOn",
        prop(&heading, "paragraph.alignment").value.clone(),
        some(&heading1["pPr"]["alignment"]),
        "BetterOffice: basedOn resolved by parse_styles",
    );
    add(
        "heading: the style named by basedOn",
        Some(json!(heading.levels.get(2))),
        some(&heading1["basedOn"]).map(|id| json!(format!("paragraphStyle:{}", id.as_str().unwrap()))),
        "BetterOffice: parsed style",
    );
    add(
        "heading: spacing before (pt)",
        prop(&heading, "paragraph.spacingBeforePt").value.clone(),
        heading1["pPr"]["spaceBefore"].as_f64().map(|v| json!(v / 20.0)),
        "BetterOffice: parsed style (twentieths / 20)",
    );
    add(
        "heading: spacing after (pt), style over defaults",
        prop(&heading, "paragraph.spacingAfterPt").value.clone(),
        heading1["pPr"]["spaceAfter"].as_f64().map(|v| json!(v / 20.0)),
        "BetterOffice: parsed style (twentieths / 20)",
    );
    add(
        "heading: font family (majorHAnsi resolved)",
        prop(&heading, "font.family").value.clone(),
        some(&merged["fontFamily"]["ascii"]),
        "BetterOffice: theme font resolved by parse_styles; merge order given by the oracle",
    );
    add(
        "heading: language, from the defaults",
        prop(&heading, "language").value.clone(),
        some(&merged["language"]["latin"]),
        "BetterOffice: merge_text_formatting; order given by the oracle",
    );

    // Colour: w:val="2F5496" w:themeColor="accent1" w:themeShade="BF".
    let colour = prop(&heading, "font.color");
    let their_colour: Option<ooxml_drawingml::ColorValue> =
        some(&merged["color"]).map(|c| serde_json::from_value(c).unwrap());
    add(
        "heading: colour, theme reference kept",
        colour.source.as_ref().and_then(|s| s.theme.as_ref()).map(|t| json!([t.name, "shade BF"])),
        their_colour
            .as_ref()
            .map(|c| json!([c.theme_color, format!("shade {}", c.theme_shade.clone().unwrap_or_default())])),
        "BetterOffice: parsed colour value",
    );
    let resolved = resolve_color_value_to_hex_with_theme(their_colour.as_ref(), Some(&theme))
        .map(|h| json!(h.trim_start_matches('#')));
    add(
        "heading: colour value",
        colour.value.clone(),
        resolved.clone(),
        "ours: the w:val Word stored; BetterOffice: resolve_color_value_to_hex_with_theme",
    );

    add(
        "body: font size in effect (pt), from the defaults",
        prop(&body, "font.sizePt").value.clone(),
        half_points(&body_merged["fontSize"]),
        "BetterOffice: merge_text_formatting; order given by the oracle",
    );
    add(
        "body: font family (minorHAnsi resolved)",
        prop(&body, "font.family").value.clone(),
        some(&body_merged["fontFamily"]["ascii"]),
        "BetterOffice: theme font resolved by parse_styles",
    );
    add(
        "body: default paragraph style applies",
        Some(json!(body.levels.get(1))),
        styles
            .iter()
            .find(|s| s["default"] == true && s["type"] == "paragraph")
            .map(|s| json!(format!("paragraphStyle:{}", s["styleId"].as_str().unwrap()))),
        "BetterOffice: parsed w:default flag",
    );
    add(
        "run > paragraph style > defaults as one resolved value",
        size.value.clone(),
        None,
        "done in BetterOffice's layout crate, not linked",
    );

    print_table(
        "4. DOCX styles: our style trace against BetterOffice docx-parse",
        &["property", "rs_office_a11y", "BetterOffice", "verdict", "what was compared"],
        &rows,
    );

    assert_eq!(size.value, Some(json!(20.0)));
    assert_eq!(prop(&heading, "font.bold").value, Some(json!(true)));
    assert_eq!(prop(&heading, "paragraph.outlineLevel").value, Some(json!(1)));
    // Pinned: the one disagreement. The attribute triple means "accent1,
    // shaded BF; 2F5496 is what that came to". We report 2F5496. BetterOffice's
    // resolver starts from the stored 2F5496 and shades it again.
    let differ: Vec<_> = rows.iter().filter(|r| r[3] == "DIFFER").map(|r| r[0].clone()).collect();
    println!("\n-- differing rows: {differ:?}; BetterOffice colour {resolved:?}");
    assert_eq!(differ, ["heading: colour value"]);
    assert_eq!(colour.value, Some(json!("2F5496")));
    assert_eq!(resolved, Some(json!("233F70")));
}
