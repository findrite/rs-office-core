// SPDX-License-Identifier: MIT OR Apache-2.0
//! Comparison 3: the look a slide title inherits from its layout and master.
//!
//! What BetterOffice's `pptx-parse` exposes is the value each level states
//! (slide run, layout placeholder, master placeholder, master text styles,
//! presentation defaults), placeholder matching, the colour map and theme
//! colour and font resolution. The cascade itself — which level wins — lives
//! in its render crates, which this oracle deliberately does not link. So
//! each row says what was really compared: the per-level values and the
//! resolution of references are BetterOffice's; where a row needs "nearest
//! level wins", that ordering is applied here and the row says so.

use betteroffice_oracle::{fixtures, print_table, verdict};
use ooxml_drawingml::{resolve_color_value_to_hex_with_theme, resolve_theme_font_ref};
use pptx_parse::{
    ParagraphProperties, RunProperties, Shape, ShapeNode, master_for_layout, parse_pptx, slide_theme,
};
use rs_office_a11y::{NodeKind, Session, style};
use serde_json::{Value, json};

fn prop<'a>(trace: &'a style::StyleTrace, name: &str) -> &'a style::Computed {
    trace
        .properties
        .iter()
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

fn trace_of(session: &Session, text: &str) -> style::StyleTrace {
    let node = session
        .snapshot()
        .nodes
        .iter()
        .find(|n| n.text.as_deref() == Some(text) && n.kind != NodeKind::Paragraph)
        .unwrap();
    style::trace(session.package(), session.snapshot(), &node.id).unwrap()
}

fn shapes(nodes: &[ShapeNode]) -> Vec<&Shape> {
    nodes
        .iter()
        .filter_map(|n| match n {
            ShapeNode::Shape(s) => Some(s),
            _ => None,
        })
        .collect()
}

fn level1(levels: &[ParagraphProperties]) -> Option<&ParagraphProperties> {
    levels.first()
}

/// Our chain for a property, nearest first: the level in effect, then what
/// it overrides.
fn our_chain(c: &style::Computed) -> Vec<(String, Value)> {
    c.source
        .iter()
        .chain(c.overrides.iter())
        .map(|s| (s.part.clone(), s.value.clone()))
        .collect()
}

fn show(v: &Option<Value>) -> String {
    v.as_ref().map_or_else(|| "(none)".into(), Value::to_string)
}

#[test]
fn a_slide_title_against_betteroffice_pptx_parse() {
    let bytes = fixtures::style_pptx();
    let session = Session::open(&bytes, None).unwrap();
    let title = trace_of(&session, "Results");

    let deck = parse_pptx(&bytes).unwrap();
    let slide = &deck.slides[0];
    let slide_title = *shapes(&slide.shapes)
        .iter()
        .find(|s| s.base.placeholder.is_some())
        .expect("the slide has one placeholder");
    let wanted = slide_title.base.placeholder.as_ref().unwrap();
    let layout = deck
        .layouts
        .iter()
        .find(|l| Some(l.part_path.as_str()) == slide.layout_part_path.as_deref())
        .expect("BetterOffice resolved the slide's layout");
    let master = master_for_layout(&deck, Some(layout)).expect("BetterOffice resolved the master");
    // BetterOffice's own placeholder matching picks the shape a level inherits from.
    let matching = |nodes: &'_ [ShapeNode]| -> Option<Shape> {
        shapes(nodes)
            .into_iter()
            .find(|s| s.base.placeholder.as_ref().is_some_and(|p| wanted.matches(p)))
            .cloned()
    };
    let layout_title = matching(&layout.shapes);
    let master_title = matching(&master.shapes);

    // The value each level states, nearest first.
    let slide_run: RunProperties = slide_title.text.as_ref().unwrap().paragraphs[0].runs[0].properties.clone();
    let lst = |s: &Option<Shape>| -> Option<ParagraphProperties> {
        level1(&s.as_ref()?.text.as_ref()?.list_style).cloned()
    };
    let levels: Vec<(&str, String, Option<RunProperties>, Option<String>)> = vec![
        ("slide run", slide.part_path.clone(), Some(slide_run), None),
        (
            "layout placeholder lstStyle lvl1",
            layout.part_path.clone(),
            lst(&layout_title).and_then(|p| p.default_run.clone()),
            lst(&layout_title).and_then(|p| p.alignment),
        ),
        (
            "master placeholder lstStyle lvl1",
            master.part_path.clone(),
            lst(&master_title).and_then(|p| p.default_run.clone()),
            lst(&master_title).and_then(|p| p.alignment),
        ),
        (
            "master titleStyle lvl1",
            master.part_path.clone(),
            level1(&master.text_styles.title).and_then(|p| p.default_run.clone()),
            level1(&master.text_styles.title).and_then(|p| p.alignment.clone()),
        ),
        (
            "presentation defaultTextStyle lvl1",
            deck.presentation.part_path.clone(),
            level1(&deck.presentation.default_text_style).and_then(|p| p.default_run.clone()),
            level1(&deck.presentation.default_text_style).and_then(|p| p.alignment.clone()),
        ),
    ];
    print_table(
        "3. What BetterOffice pptx-parse reads at each level for the title",
        &["level", "part", "size pt", "bold", "colour", "latin", "lang", "algn"],
        &levels
            .iter()
            .map(|(name, part, run, algn)| {
                let r = run.clone().unwrap_or_default();
                vec![
                    (*name).to_string(),
                    part.clone(),
                    r.font_size_pt.map_or("-".into(), |v| v.to_string()),
                    r.bold.map_or("-".into(), |v| v.to_string()),
                    r.color.as_ref().map_or("-".into(), |c| {
                        c.theme_color.clone().or(c.rgb.clone()).unwrap_or_default()
                    }),
                    r.font_family.clone().unwrap_or("-".into()),
                    r.language.clone().unwrap_or("-".into()),
                    algn.clone().unwrap_or("-".into()),
                ]
            })
            .collect::<Vec<_>>(),
    );

    // Their stated values down the chain, as (part, value), to set beside our
    // "in effect" + "overrides" chain. The order of the levels is ours.
    let chain = |pick: &dyn Fn(&RunProperties) -> Option<Value>| -> Vec<(String, Value)> {
        levels
            .iter()
            .filter_map(|(_, part, run, _)| Some((part.clone(), pick(run.as_ref()?)?)))
            .collect()
    };
    let theme = slide_theme(&deck, Some(&slide.part_path), None);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut add = |what: &str, ours: Option<Value>, theirs: Option<Value>, how: &str| {
        rows.push(vec![what.to_string(), show(&ours), show(&theirs), verdict(&ours, &theirs).to_string(), how.to_string()]);
    };

    // Placeholder matching.
    add(
        "title inherits from a layout placeholder",
        Some(json!(title.levels.iter().any(|l| l == "layoutPlaceholder:title"))),
        Some(json!(layout_title.is_some())),
        "BetterOffice: Placeholder::matches",
    );
    add(
        "title inherits from a master placeholder",
        Some(json!(title.levels.iter().any(|l| l == "masterPlaceholder:title"))),
        Some(json!(master_title.is_some())),
        "BetterOffice: Placeholder::matches",
    );

    // Font size: every level that states one, with its part.
    let size = prop(&title, "font.sizePt");
    let their_sizes = chain(&|r| r.font_size_pt.map(|v| json!(v)));
    add(
        "font size stated at each level (part, pt)",
        Some(json!(our_chain(size))),
        Some(json!(their_sizes)),
        "BetterOffice: per-level parse; level order applied by the oracle",
    );
    add(
        "font size in effect (pt)",
        size.value.clone(),
        their_sizes.first().map(|(_, v)| v.clone()),
        "BetterOffice: per-level parse; nearest-wins applied by the oracle",
    );
    add("font size in effect (pt), cascade by BetterOffice", size.value.clone(), None, "cascade is in pptx-render, not linked");

    // Bold.
    add(
        "bold",
        prop(&title, "font.bold").value.clone(),
        chain(&|r| r.bold.map(|v| json!(v))).first().map(|(_, v)| v.clone()),
        "BetterOffice: per-level parse; nearest-wins applied by the oracle",
    );

    // Colour: tx2 through the master's colour map to dk2, then the theme.
    let stated_colour = levels
        .iter()
        .find_map(|(_, _, run, _)| run.as_ref()?.color.clone());
    let color = prop(&title, "font.color");
    add(
        "colour (scheme reference resolved)",
        color.value.clone(),
        resolve_color_value_to_hex_with_theme(stated_colour.as_ref(), Some(&theme))
            .map(|h| json!(h.trim_start_matches('#'))),
        "BetterOffice: slide_theme + effective_color_map + resolve_color_value_to_hex_with_theme",
    );
    let our_slot = color.source.as_ref().and_then(|s| s.theme.as_ref()).map(|t| json!(t.slot));
    let their_slot = stated_colour
        .as_ref()
        .and_then(|c| c.theme_color.as_deref())
        .map(|name| theme.color_map.resolve(name).to_string())
        // BetterOffice keeps only non-identity map entries and spells tx2 as
        // "text2"; its colour scheme reads that name as dk2.
        .filter(|slot| theme.color_scheme.get(slot) == Some(theme.color_scheme.dk2.as_str()))
        .map(|_| json!("dk2"));
    add("colour: theme slot behind tx2", our_slot, their_slot, "BetterOffice: ColorMap::resolve + ThemeColorScheme::get");

    // Font family: +mj-lt is the theme's major latin face.
    let stated_font = levels
        .iter()
        .find_map(|(_, _, run, _)| run.as_ref()?.font_family.clone());
    add(
        "font family (+mj-lt resolved)",
        prop(&title, "font.family").value.clone(),
        stated_font.map(|f| json!(resolve_theme_font_ref(Some(&theme), &f))),
        "BetterOffice: resolve_theme_font_ref; nearest-wins applied by the oracle",
    );

    // Alignment and language.
    add(
        "paragraph alignment",
        prop(&title, "paragraph.alignment").value.clone(),
        levels.iter().find_map(|(_, _, _, a)| a.clone()).map(|a| json!(a)),
        "BetterOffice: per-level parse; nearest-wins applied by the oracle",
    );
    add(
        "language",
        prop(&title, "language").value.clone(),
        chain(&|r| r.language.clone().map(|v| json!(v))).first().map(|(_, v)| v.clone()),
        "BetterOffice: per-level parse; nearest-wins applied by the oracle",
    );

    // The text box: tx1 with lumMod 50 + lumOff 50, resolved end to end by each.
    let note = trace_of(&session, "Grey note");
    let box_run = shapes(&slide.shapes)
        .into_iter()
        .find(|s| s.base.name == "Box")
        .unwrap()
        .text
        .as_ref()
        .unwrap()
        .paragraphs[0]
        .runs[0]
        .properties
        .clone();
    add(
        "text box colour: tx1 + lumMod 50 + lumOff 50",
        prop(&note, "font.color").value.clone(),
        resolve_color_value_to_hex_with_theme(box_run.color.as_ref(), Some(&theme))
            .map(|h| json!(h.trim_start_matches('#'))),
        "BetterOffice: parsed colour resolved against the slide theme",
    );
    add(
        "text box font size (pt, direct)",
        prop(&note, "font.sizePt").value.clone(),
        box_run.font_size_pt.map(|v| json!(v)),
        "BetterOffice: per-level parse",
    );
    add(
        "text box font family (otherStyle / +mn-lt)",
        prop(&note, "font.family").value.clone(),
        None,
        "which of otherStyle / defaultTextStyle applies is a cascade decision; not exposed by pptx-parse",
    );

    print_table(
        "3. PPTX inheritance: our style trace against BetterOffice pptx-parse",
        &["property", "rs_office_a11y", "BetterOffice", "verdict", "what was compared"],
        &rows,
    );

    // What we hold to: the values our own tests assert, and no disagreement.
    assert_eq!(size.value, Some(json!(40.0)));
    assert_eq!(color.value, Some(json!("1F497D")));
    assert_eq!(prop(&title, "font.bold").value, Some(json!(true)));
    assert_eq!(prop(&title, "font.family").value, Some(json!("Calibri Light")));
    let differ: Vec<_> = rows.iter().filter(|r| r[3] == "DIFFER").collect();
    assert!(differ.is_empty(), "{differ:#?}");
    let not_covered = rows.iter().filter(|r| r[3] == "not covered").count();
    assert_eq!(not_covered, 2, "the rows BetterOffice's parser does not answer");
}
