// SPDX-License-Identifier: MIT OR Apache-2.0
//! The WordprocessingML rule profile.

use serde_json::{Value, json};

use super::*;

const ALT: Rule = Rule {
    id: "docx.object.alt-text",
    version: 1,
    title: "Pictures, charts and shapes have alternative text",
    description: "Every drawing has a description, or is marked decorative.",
    wcag: &[("1.1.1", "Non-text Content", "requirement")],
    fixes: &["set_alt_text", "set_decorative"],
    limitation: Some(
        "Whether a description is accurate is not judged. Legacy VML objects are read but cannot be written.",
    ),
};
const HEADINGS: Rule = Rule {
    id: "docx.heading.structure",
    version: 1,
    title: "Headings are native and in order",
    description: "The document uses heading styles or outline levels, levels do not skip, and no heading is empty.",
    wcag: &[
        ("1.3.1", "Info and Relationships", "requirement"),
        ("2.4.6", "Headings and Labels", "impact"),
    ],
    fixes: &["set_heading_level"],
    limitation: None,
};
const VISUAL_HEADINGS: Rule = Rule {
    id: "docx.heading.visual-only",
    version: 1,
    title: "Text that looks like a heading is a heading",
    description: "Short paragraphs set apart by size or weight, with no native heading level, are listed for review.",
    wcag: &[("1.3.1", "Info and Relationships", "requirement")],
    fixes: &["set_heading_level"],
    limitation: Some(
        "Large or bold text is a hint, not proof: every match needs a person's decision.",
    ),
};
const LISTS: Rule = Rule {
    id: "docx.list.native",
    version: 1,
    title: "Lists use native numbering",
    description: "Runs of paragraphs that start with typed bullets or numbers, with no native list numbering, are listed for review.",
    wcag: &[("1.3.1", "Info and Relationships", "requirement")],
    fixes: &[],
    limitation: Some(
        "There is no native writer for lists: creating numbering definitions is left to the authoring application.",
    ),
};
const TABLE_HEADER: Rule = Rule {
    id: "docx.table.header-row",
    version: 1,
    title: "Data tables have a header row",
    description: "The first row of a table is marked to repeat as a header row.",
    wcag: &[("1.3.1", "Info and Relationships", "requirement")],
    fixes: &["set_table_header_row"],
    limitation: Some(
        "Whether the first row really holds headers, and whether a table is used only for layout, is not judged.",
    ),
};
const TABLE_COMPLEX: Rule = Rule {
    id: "docx.table.complexity",
    version: 1,
    title: "Tables are simple enough to navigate",
    description: "Tables with merged cells or nested tables are listed for review.",
    wcag: &[("1.3.1", "Info and Relationships", "impact")],
    fixes: &[],
    limitation: None,
};
const LINKS: Rule = Rule {
    id: "docx.link.text",
    version: 1,
    title: "Link text says where the link goes",
    description: "Hyperlinks have text, and the text is not a bare address or a phrase such as 'click here'.",
    wcag: &[("2.4.4", "Link Purpose (In Context)", "requirement")],
    fixes: &["set_hyperlink_tooltip"],
    limitation: Some("Links made with HYPERLINK field codes are not read."),
};
const TITLE: Rule = Rule {
    id: "docx.metadata.title",
    version: 1,
    title: "The document has a title",
    description: "The title property in the package's core properties is set.",
    wcag: &[("2.4.2", "Page Titled", "requirement")],
    fixes: &["set_title"],
    limitation: None,
};
const LANGUAGE: Rule = Rule {
    id: "docx.metadata.language",
    version: 1,
    title: "The document states its language",
    description: "A default text language is set in the document defaults.",
    wcag: &[
        ("3.1.1", "Language of Page", "requirement"),
        ("3.1.2", "Language of Parts", "impact"),
    ],
    fixes: &["set_language"],
    limitation: Some(
        "Whether the stated language is the language the text is written in is not judged.",
    ),
};
const CONTRAST: Rule = Rule {
    id: "docx.text.contrast",
    version: 1,
    title: "Text has enough contrast",
    description: "Text colour against its stated background meets 4.5:1, or 3:1 for large text.",
    wcag: &[("1.4.3", "Contrast (Minimum)", "requirement")],
    fixes: &[],
    limitation: Some(
        "Only colours stated on runs, paragraphs, table cells and the page are resolved. Table-style shading, theme tints, text in shapes, text over pictures and images of text are not evaluated.",
    ),
};

fn is_drawing(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Image | NodeKind::Chart | NodeKind::Shape | NodeKind::Group)
}

fn looks_like_list_item(text: &str) -> bool {
    let t = text.trim_start();
    let mut chars = t.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if matches!(
        first,
        '•' | '·' | '◦' | '▪' | '■' | '–' | '—' | '*' | '-' | '○' | '●' | '➢' | '✓'
    ) {
        return chars.next().is_some_and(char::is_whitespace);
    }
    let lead: String = t
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    let rest = &t[lead.len()..];
    let numbered = !lead.is_empty()
        && lead.len() <= 3
        && (lead.chars().all(|c| c.is_ascii_digit()) || lead.len() == 1);
    numbered
        && (rest.starts_with(". ")
            || rest.starts_with(") ")
            || rest.starts_with(".\t")
            || rest.starts_with(")\t"))
}

pub(super) fn run(ctx: &mut Ctx) {
    let snap = ctx.snap;
    let body: Vec<&Node> = snap
        .nodes
        .iter()
        .filter(|n| n.context.story.as_deref() == Some("body"))
        .collect();

    ctx.rule(&ALT);
    for node in snap.nodes.iter().filter(|n| is_drawing(n.kind)) {
        let what = match node.kind {
            NodeKind::Image => "The picture",
            NodeKind::Chart => "The chart",
            NodeKind::Group => "The group",
            _ => "The shape",
        };
        if node.kind == NodeKind::Shape
            && node.semantics.alt_text.is_none()
            && node.semantics.decorative != Some(true)
        {
            ctx.report(
                &ALT,
                Some(node),
                Outcome::NeedsReview,
                Severity::Warning,
                "The shape has no alternative text",
                "A shape that only holds text needs none; a shape that conveys something by its form does. Describe it or mark it decorative.",
                Vec::new(),
                FixInfo {
                    fixability: Fixability::NeedsInput,
                    operations: vec![
                        op("set_alt_text", Some(node), json!({"altText": null}), json!({"description": ""})),
                        op("set_decorative", Some(node), json!({"decorative": false}), json!({"decorative": true})),
                    ],
                    inputs: vec![fix_input("value.description", "Description", "multiline")],
                    note: None,
                    changes_rendering: false,
                },
            );
        } else {
            check_alt(ctx, &ALT, node, what);
        }
    }

    // Headings: presence, order, emptiness.
    ctx.rule(&HEADINGS);
    let paragraphs: Vec<&Node> = body
        .iter()
        .copied()
        .filter(|n| n.kind == NodeKind::Paragraph)
        .collect();
    let with_text = paragraphs
        .iter()
        .filter(|p| p.text.as_deref().is_some_and(|t| !t.trim().is_empty()))
        .count();
    let headings: Vec<&Node> = paragraphs
        .iter()
        .copied()
        .filter(|p| p.semantics.role.as_deref() == Some("heading"))
        .collect();
    if headings.is_empty() {
        if with_text >= 12 {
            ctx.report(
                &HEADINGS,
                None,
                Outcome::Fail,
                Severity::Error,
                "The document has no headings",
                format!("The body has {with_text} paragraphs and none carries a heading style or outline level, so there is nothing to navigate by. Auto Tag lists the paragraphs that look like headings."),
                vec![Evidence::new("paragraphs.withText", with_text.to_string(), 1.0)],
                FixInfo::manual("Assign heading levels to the paragraphs that are headings."),
            );
        } else {
            ctx.pass(&HEADINGS, None, "The document is short enough to need no headings");
        }
    }
    let mut previous: Option<u8> = None;
    for h in &headings {
        let level = h.semantics.level.unwrap_or(1);
        let text = h.text.as_deref().unwrap_or("").trim();
        if text.is_empty() && h.children.is_empty() {
            ctx.report(
                &HEADINGS,
                Some(h),
                Outcome::Fail,
                Severity::Warning,
                "A heading is empty",
                "An empty paragraph carries a heading level. A screen reader announces a heading with nothing in it.",
                vec![Evidence::new("heading.level", level.to_string(), 1.0)],
                FixInfo {
                    fixability: Fixability::Automatic,
                    operations: vec![op("set_heading_level", Some(h), json!({"level": level}), json!({"level": null}))],
                    inputs: Vec::new(),
                    note: None,
                    changes_rendering: h.semantics.level_source.as_deref() != Some("outlineLevel"),
                },
            );
            continue;
        }
        match previous {
            Some(prev) if level > prev + 1 => ctx.report(
                &HEADINGS,
                Some(h),
                Outcome::Fail,
                Severity::Warning,
                format!("Heading level jumps from {prev} to {level}"),
                format!("\"{}\" is a level {level} heading that follows a level {prev} heading. A skipped level reads as a missing section.", text.chars().take(80).collect::<String>()),
                vec![Evidence::new("heading.previousLevel", prev.to_string(), 1.0), Evidence::new("heading.level", level.to_string(), 1.0)],
                FixInfo {
                    fixability: Fixability::NeedsInput,
                    operations: vec![op("set_heading_level", Some(h), json!({"level": level}), json!({"level": prev + 1}))],
                    inputs: vec![fix_input("value.level", "Heading level", "level")],
                    note: Some("Changing the level changes the document's outline; confirm the level is the right one.".to_string()),
                    changes_rendering: true,
                },
            ),
            None if level > 1 => ctx.report(
                &HEADINGS,
                Some(h),
                Outcome::NeedsReview,
                Severity::Advisory,
                format!("The first heading is level {level}"),
                "A document usually opens with a level 1 heading. This may be intended.",
                vec![Evidence::new("heading.level", level.to_string(), 1.0)],
                FixInfo {
                    fixability: Fixability::NeedsInput,
                    operations: vec![op("set_heading_level", Some(h), json!({"level": level}), json!({"level": 1}))],
                    inputs: vec![fix_input("value.level", "Heading level", "level")],
                    note: None,
                    changes_rendering: true,
                },
            ),
            _ => ctx.pass(&HEADINGS, Some(h), format!("Level {level} heading in order")),
        }
        previous = Some(level);
    }

    ctx.rule(&VISUAL_HEADINGS);
    for p in &paragraphs {
        if let Some((level, evidence)) = visual_heading(p) {
            ctx.report(
                &VISUAL_HEADINGS,
                Some(p),
                Outcome::NeedsReview,
                Severity::Warning,
                "A paragraph looks like a heading but is not one",
                format!("\"{}\" is set apart by its formatting and has no heading level.", p.text.as_deref().unwrap_or("").chars().take(80).collect::<String>()),
                evidence,
                FixInfo {
                    fixability: Fixability::NeedsInput,
                    operations: vec![op("set_heading_level", Some(p), json!({"level": null}), json!({"level": level}))],
                    inputs: vec![fix_input("value.level", "Heading level", "level")],
                    note: Some("Apply only if this text is a heading. The level is a guess from the font size.".to_string()),
                    changes_rendering: false,
                },
            );
        }
    }

    ctx.rule(&LISTS);
    let mut run_start: Option<usize> = None;
    for (i, p) in paragraphs.iter().enumerate() {
        let typed = p.semantics.list.is_none()
            && p.semantics.role.is_none()
            && looks_like_list_item(p.text.as_deref().unwrap_or(""));
        if typed && run_start.is_none() {
            run_start = Some(i);
        }
        if (!typed || i + 1 == paragraphs.len()) && run_start.is_some() {
            let start = run_start.take().unwrap_or(i);
            let end = if typed { i + 1 } else { i };
            if end - start >= 2 {
                ctx.report(
                    &LISTS,
                    Some(paragraphs[start]),
                    Outcome::NeedsReview,
                    Severity::Warning,
                    format!("{} paragraphs look like a typed list", end - start),
                    "The paragraphs start with typed bullets or numbers instead of native list numbering, so a screen reader does not announce a list or its length.",
                    vec![Evidence::new("list.items", (end - start).to_string(), 0.7), Evidence::new("list.firstItem", paragraphs[start].text.clone().unwrap_or_default().chars().take(60).collect::<String>(), 0.7)],
                    FixInfo::manual("Apply a list style in the authoring application; creating numbering definitions is not written here."),
                );
            }
        }
    }
    for p in paragraphs
        .iter()
        .filter(|p| p.semantics.list.is_some())
        .take(1)
    {
        ctx.pass(&LISTS, Some(p), "The document uses native list numbering");
    }

    ctx.rule(&TABLE_HEADER);
    ctx.rule(&TABLE_COMPLEX);
    for t in snap.nodes.iter().filter(|n| n.kind == NodeKind::Table) {
        let rows = t.props.get("rows").and_then(Value::as_u64).unwrap_or(0);
        let cols = t.props.get("columns").and_then(Value::as_u64).unwrap_or(0);
        let nested = t
            .parent
            .as_deref()
            .and_then(|p| snap.node(p))
            .is_some_and(|p| p.kind == NodeKind::TableCell);
        if rows < 2 || cols < 2 {
            ctx.report(
                &TABLE_HEADER,
                Some(t),
                Outcome::NeedsReview,
                Severity::Advisory,
                "A table with one row or one column",
                "A table this shape is often used for layout. If it holds data, it needs a header row; if it is layout, the content would read better without a table.",
                vec![Evidence::new("table.rows", rows.to_string(), 1.0), Evidence::new("table.columns", cols.to_string(), 1.0)],
                FixInfo::manual("Decide whether the table is data or layout."),
            );
        } else if t.semantics.header_row == Some(true) {
            ctx.pass(&TABLE_HEADER, Some(t), "The table has a header row");
        } else {
            ctx.report(
                &TABLE_HEADER,
                Some(t),
                Outcome::Fail,
                Severity::Error,
                "The table has no header row",
                "No row is marked as a header, so a screen reader cannot announce column names with each cell.",
                vec![Evidence::new("table.size", format!("{rows}x{cols}"), 1.0)],
                FixInfo {
                    fixability: Fixability::Automatic,
                    operations: vec![op("set_table_header_row", Some(t), json!({"header": false}), json!({"header": true}))],
                    inputs: Vec::new(),
                    note: Some("Apply only if the first row holds the column headers. The row will also repeat on each page.".to_string()),
                    changes_rendering: true,
                },
            );
        }
        let merged = t
            .props
            .get("hasMergedCells")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let has_nested = t
            .props
            .get("hasNestedTable")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if merged || has_nested || nested {
            ctx.report(
                &TABLE_COMPLEX,
                Some(t),
                Outcome::NeedsReview,
                Severity::Warning,
                if merged { "The table has merged cells" } else { "The table is nested" },
                "Merged or nested cells break the row-and-column grid a screen reader uses to say where a cell is. Check that the table still reads in order.",
                vec![Evidence::new("table.mergedCells", merged.to_string(), 1.0), Evidence::new("table.nested", (has_nested || nested).to_string(), 1.0)],
                FixInfo::manual("Restructure the table in the authoring application; cells are not split or unmerged here."),
            );
        } else {
            ctx.pass(&TABLE_COMPLEX, Some(t), "The table is a plain grid");
        }
    }

    ctx.rule(&LINKS);
    for link in snap.nodes.iter().filter(|n| n.kind == NodeKind::Hyperlink) {
        let text = link.text.as_deref().unwrap_or("");
        match weak_link_text(text) {
            Some((why, definite)) => ctx.report(
                &LINKS,
                Some(link),
                if definite { Outcome::Fail } else { Outcome::NeedsReview },
                Severity::Warning,
                "Link text does not describe its destination",
                format!("The link text is \"{text}\": {why}. Destination: {}.", link.semantics.link_target.as_deref().unwrap_or("unknown")),
                vec![Evidence::new("link.text", text, 1.0)],
                FixInfo {
                    fixability: Fixability::NeedsInput,
                    operations: vec![op("set_hyperlink_tooltip", Some(link), json!({"tooltip": link.semantics.title}), json!({"tooltip": ""}))],
                    inputs: vec![fix_input("value.tooltip", "ScreenTip", "text")],
                    note: Some("A ScreenTip adds a description; rewriting the visible link text is done in the authoring application.".to_string()),
                    changes_rendering: false,
                },
            ),
            None => ctx.pass(&LINKS, Some(link), "The link has descriptive text"),
        }
    }

    let suggestion = paragraphs
        .iter()
        .find(|p| p.semantics.role.as_deref() == Some("title"))
        .or_else(|| headings.first())
        .and_then(|p| p.text.clone());
    check_title(ctx, &TITLE, suggestion);

    ctx.rule(&LANGUAGE);
    match snap.metadata.default_text_language.as_deref() {
        Some(lang) => ctx.pass(&LANGUAGE, None, format!("The default text language is {lang}")),
        None => {
            let mut counts: std::collections::BTreeMap<&str, usize> =
                std::collections::BTreeMap::new();
            for p in &paragraphs {
                if let Some(lang) = p.semantics.lang.as_deref() {
                    *counts.entry(lang).or_default() += 1;
                }
            }
            let guess = counts
                .into_iter()
                .max_by_key(|(_, n)| *n)
                .map(|(l, _)| l.to_string());
            ctx.report(
                &LANGUAGE,
                None,
                Outcome::Fail,
                Severity::Error,
                "The document states no default language",
                "Without a language a screen reader reads the text with whatever voice is current.",
                guess
                    .iter()
                    .map(|g| Evidence::new("language.mostUsedOnRuns", g.clone(), 0.6))
                    .collect(),
                FixInfo {
                    fixability: Fixability::NeedsInput,
                    operations: vec![op(
                        "set_language",
                        None,
                        json!({"language": snap.metadata.language}),
                        json!({"language": guess.unwrap_or_default()}),
                    )],
                    inputs: vec![fix_input(
                        "value.language",
                        "Language tag, such as en-US",
                        "language",
                    )],
                    note: None,
                    changes_rendering: false,
                },
            );
        },
    }

    ctx.rule(&CONTRAST);
    for p in snap.nodes.iter().filter(|n| n.kind == NodeKind::Paragraph) {
        let Some(styles) = p.props.get("textStyles").and_then(Value::as_array) else {
            continue;
        };
        if p.text.as_deref().is_none_or(|t| t.trim().is_empty()) {
            continue;
        }
        let mut worst: Option<(f64, f64, &Value, bool)> = None;
        for style in styles {
            let background = style["background"].as_str().unwrap_or("FFFFFF");
            let uncertain = style["backgroundSource"] == "assumedUnderTableStyle";
            let color = match style["color"].as_str() {
                Some("auto") | None => continue,
                Some(hex) => hex,
            };
            if let Some((ratio, need, ok)) = judge_contrast(
                color,
                background,
                style["sizePt"].as_f64(),
                style["bold"].as_bool().unwrap_or(false),
            ) {
                if !ok && worst.is_none_or(|w| ratio < w.0) {
                    worst = Some((ratio, need, style, uncertain));
                }
            }
        }
        match worst {
            Some((ratio, need, style, uncertain)) => ctx.report(
                &CONTRAST,
                Some(p),
                if uncertain { Outcome::NeedsReview } else { Outcome::Fail },
                Severity::Error,
                format!("Text contrast is {ratio:.2}:1, below {need}:1"),
                if uncertain {
                    "The text sits in a table whose style may shade the cell; the background was assumed white, so the result needs a look.".to_string()
                } else {
                    "The text colour is too close to its background for many readers.".to_string()
                },
                vec![
                    Evidence::new("contrast.foreground", style["color"].as_str().unwrap_or(""), 1.0),
                    Evidence::new("contrast.background", style["background"].as_str().unwrap_or(""), 1.0),
                    Evidence::new("contrast.backgroundSource", style["backgroundSource"].as_str().unwrap_or(""), 1.0),
                    Evidence::new("contrast.ratio", format!("{ratio:.2}"), 1.0),
                ],
                FixInfo::manual("Change the text or background colour in the authoring application; colours are not written here."),
            ),
            None if styles.iter().any(|s| s["color"].as_str().is_some_and(|c| c != "auto")) => ctx.pass(&CONTRAST, Some(p), "Stated text colours meet the minimum"),
            None => {},
        }
    }
}

/// Whether a paragraph looks like a heading by formatting alone, with the
/// level its size suggests and the evidence.
pub fn visual_heading(p: &Node) -> Option<(u8, Vec<Evidence>)> {
    if p.semantics.role.is_some()
        || p.context.story.as_deref() != Some("body")
        || p.props.contains_key("inTable")
    {
        return None;
    }
    let text = p.text.as_deref()?.trim();
    let len = text.chars().count();
    if !(2..=120).contains(&len) || text.ends_with(['.', ',', ';', ':']) || text.contains('\n') {
        return None;
    }
    let size = p.props.get("fontSizePt").and_then(Value::as_f64)?;
    let body = p
        .props
        .get("bodyFontSizePt")
        .and_then(Value::as_f64)
        .unwrap_or(10.0);
    let bold = p
        .props
        .get("bold")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let ratio = size / body;
    if !(ratio >= 1.3
        || (bold && ratio >= 1.15)
        || (bold
            && len <= 60
            && ratio >= 1.0
            && text.split_whitespace().count() <= 8
            && !text.ends_with('?')))
    {
        return None;
    }
    let level = if ratio >= 1.8 {
        1
    } else if ratio >= 1.4 {
        2
    } else {
        3
    };
    let mut evidence = vec![
        Evidence::new("format.fontSizePt", format!("{size}"), 0.5),
        Evidence::new("format.bodyFontSizePt", format!("{body}"), 0.2),
        Evidence::new("text.length", len.to_string(), 0.2),
    ];
    if bold {
        evidence.push(Evidence::new("format.bold", "true", 0.4));
    }
    Some((level, evidence))
}
