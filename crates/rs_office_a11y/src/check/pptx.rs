// SPDX-License-Identifier: MIT OR Apache-2.0
//! The PresentationML rule profile.

use serde_json::{Value, json};

use super::*;

const TITLE_RULE: Rule = Rule {
    id: "pptx.slide.title",
    version: 1,
    title: "Every slide has a title",
    description: "Each slide has a title placeholder with text, and titles are not repeated.",
    wcag: &[
        ("2.4.6", "Headings and Labels", "requirement"),
        ("1.3.1", "Info and Relationships", "impact"),
    ],
    fixes: &["set_text"],
    limitation: Some(
        "A text box that looks like a title is not a title. Adding a title placeholder to a slide that has none is left to the authoring application.",
    ),
};
const ALT: Rule = Rule {
    id: "pptx.object.alt-text",
    version: 1,
    title: "Pictures, charts and graphics have alternative text",
    description: "Every picture, chart, graphic and group has a description, or is marked decorative.",
    wcag: &[("1.1.1", "Non-text Content", "requirement")],
    fixes: &["set_alt_text", "set_decorative"],
    limitation: Some(
        "Whether a description is accurate is not judged. Shapes inside a group are covered by the group's description.",
    ),
};
const ORDER: Rule = Rule {
    id: "pptx.slide.reading-order",
    version: 1,
    title: "Objects are read in a sensible order",
    description: "The order of the slide's shape tree, which is the order a screen reader follows, is compared with the order of the objects on the slide.",
    wcag: &[("1.3.2", "Meaningful Sequence", "requirement")],
    fixes: &["set_reading_order"],
    limitation: Some(
        "The shape tree order is also the stacking order, so a reorder is offered only where it would not change which of two overlapping objects is on top. The intended order is a judgement; top-to-bottom, left-to-right is only a starting point.",
    ),
};
const TABLE_HEADER: Rule = Rule {
    id: "pptx.table.header-row",
    version: 1,
    title: "Tables have a header row",
    description: "A table marks its first row as a header row.",
    wcag: &[("1.3.1", "Info and Relationships", "requirement")],
    fixes: &["set_table_header_row"],
    limitation: Some("Whether the first row really holds headers is not judged."),
};
const TABLE_COMPLEX: Rule = Rule {
    id: "pptx.table.complexity",
    version: 1,
    title: "Tables are simple enough to navigate",
    description: "Tables with merged cells are listed for review.",
    wcag: &[("1.3.1", "Info and Relationships", "impact")],
    fixes: &[],
    limitation: None,
};
const LINKS: Rule = Rule {
    id: "pptx.link.text",
    version: 1,
    title: "Link text says where the link goes",
    description: "Linked text is not a bare address or a phrase such as 'click here'.",
    wcag: &[("2.4.4", "Link Purpose (In Context)", "requirement")],
    fixes: &[],
    limitation: None,
};
const DOC_TITLE: Rule = Rule {
    id: "pptx.metadata.title",
    version: 1,
    title: "The presentation has a title",
    description: "The title property in the package's core properties is set.",
    wcag: &[("2.4.2", "Page Titled", "requirement")],
    fixes: &["set_title"],
    limitation: None,
};
const LANGUAGE: Rule = Rule {
    id: "pptx.text.language",
    version: 1,
    title: "Text states its language",
    description: "Text runs carry a language, or the presentation's default text style does.",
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
    id: "pptx.text.contrast",
    version: 1,
    title: "Text has enough contrast",
    description: "Text colour against its background meets 4.5:1, or 3:1 for large text.",
    wcag: &[("1.4.3", "Contrast (Minimum)", "requirement")],
    fixes: &[],
    limitation: Some(
        "Evaluated only where the text colour is stated on the run and what lies behind it is a solid fill stated on the slide: the shape's own, the topmost earlier object covering the text's centre, or the slide background. Colours inherited from the layout, master or theme, gradients, pictures behind text, transparency and partial overlaps are not evaluated.",
    ),
};

pub(super) fn run(ctx: &mut Ctx) {
    let snap = ctx.snap;
    let slides: Vec<&Node> = snap
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Slide)
        .collect();

    ctx.rule(&TITLE_RULE);
    let mut seen_titles: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    for slide in &slides {
        let number = slide.context.slide.unwrap_or(0) + 1;
        let placeholders = slide
            .props
            .get("titlePlaceholders")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let title_shape = slide
            .props
            .get("titleShape")
            .and_then(Value::as_str)
            .and_then(|id| snap.node(id));
        match (placeholders, slide.semantics.title.as_deref()) {
            (0, _) => ctx.report(
                &TITLE_RULE,
                Some(slide),
                Outcome::Fail,
                Severity::Error,
                format!("Slide {number} has no title"),
                "The slide has no title placeholder. A screen reader user moves between slides by their titles; a text box at the top of the slide does not count as one.",
                Vec::new(),
                FixInfo::manual("Add a title in the authoring application (it can be placed off the slide if it should not show)."),
            ),
            (_, None) => {
                let editable = title_shape.filter(|s| s.capabilities.iter().any(|c| c.kind == "set_text" && c.supported));
                ctx.report(
                    &TITLE_RULE,
                    Some(slide),
                    Outcome::Fail,
                    Severity::Error,
                    format!("Slide {number} has an empty title"),
                    "The slide has a title placeholder with no text in it.",
                    Vec::new(),
                    match editable {
                        Some(shape) => FixInfo {
                            fixability: Fixability::NeedsInput,
                            operations: vec![op("set_text", Some(shape), json!({"text": ""}), json!({"text": ""}))],
                            inputs: vec![fix_input("value.text", "Slide title", "text")],
                            note: None,
                            changes_rendering: true,
                        },
                        None => FixInfo::manual("Type a title in the authoring application."),
                    },
                );
            },
            (count, Some(title)) => {
                let n = seen_titles.entry(title.trim().to_lowercase()).or_default();
                *n += 1;
                if *n > 1 || count > 1 {
                    ctx.report(
                        &TITLE_RULE,
                        Some(slide),
                        Outcome::NeedsReview,
                        Severity::Advisory,
                        if count > 1 { format!("Slide {number} has {count} title placeholders") } else { format!("Slide {number} repeats the title \"{title}\"") },
                        "Slides are told apart by their titles; a repeated title makes them hard to tell apart.",
                        vec![Evidence::new("slide.title", title, 1.0)],
                        FixInfo::manual("Give the slide a title of its own if it is a different slide."),
                    );
                } else {
                    ctx.pass(&TITLE_RULE, Some(slide), format!("Slide {number} is titled \"{title}\""));
                }
            },
        }
    }

    ctx.rule(&ALT);
    for node in &snap.nodes {
        let in_group = node.props.contains_key("inGroup");
        let has_text = node.text.as_deref().is_some_and(|t| !t.trim().is_empty());
        let what = match node.kind {
            NodeKind::Image => "The picture",
            NodeKind::Chart => "The chart",
            NodeKind::GraphicFrame => "The graphic",
            NodeKind::Group => "The group",
            NodeKind::Shape if !has_text && node.semantics.placeholder.is_none() => "The shape",
            _ => continue,
        };
        if in_group || node.context.slide.is_none() {
            continue;
        }
        check_alt(ctx, &ALT, node, what);
    }

    ctx.rule(&ORDER);
    for slide in &slides {
        reading_order(ctx, slide);
    }

    ctx.rule(&TABLE_HEADER);
    ctx.rule(&TABLE_COMPLEX);
    for t in snap.nodes.iter().filter(|n| n.kind == NodeKind::Table) {
        if t.semantics.header_row == Some(true) {
            ctx.pass(&TABLE_HEADER, Some(t), "The table has a header row");
        } else {
            ctx.report(
                &TABLE_HEADER,
                Some(t),
                Outcome::Fail,
                Severity::Error,
                "The table has no header row",
                "The table does not mark its first row as a header row, so a screen reader cannot announce column names with each cell.",
                Vec::new(),
                FixInfo {
                    fixability: Fixability::Automatic,
                    operations: vec![op("set_table_header_row", Some(t), json!({"header": false}), json!({"header": true}))],
                    inputs: Vec::new(),
                    note: Some("Apply only if the first row holds the column headers. The table style may format a header row differently.".to_string()),
                    changes_rendering: true,
                },
            );
        }
        if t.props
            .get("hasMergedCells")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            ctx.report(
                &TABLE_COMPLEX,
                Some(t),
                Outcome::NeedsReview,
                Severity::Warning,
                "The table has merged cells",
                "Merged cells break the grid a screen reader uses to say where a cell is.",
                Vec::new(),
                FixInfo::manual("Restructure the table in the authoring application."),
            );
        } else {
            ctx.pass(&TABLE_COMPLEX, Some(t), "The table is a plain grid");
        }
    }

    ctx.rule(&LINKS);
    for node in &snap.nodes {
        let Some(links) = node.props.get("links").and_then(Value::as_array) else {
            continue;
        };
        let weak: Vec<&Value> = links
            .iter()
            .filter(|l| weak_link_text(l["text"].as_str().unwrap_or("")).is_some())
            .collect();
        match weak.first() {
            Some(link) => {
                let text = link["text"].as_str().unwrap_or("");
                let (why, definite) = weak_link_text(text).unwrap_or(("", false));
                ctx.report(
                    &LINKS,
                    Some(node),
                    if definite {
                        Outcome::Fail
                    } else {
                        Outcome::NeedsReview
                    },
                    Severity::Warning,
                    "Link text does not describe its destination",
                    format!(
                        "The link text is \"{text}\": {why}. Destination: {}.{}",
                        link["target"].as_str().unwrap_or("unknown"),
                        screen_tip_sentence(link["tooltip"].as_str())
                    ),
                    vec![Evidence::new("link.text", text, 1.0)],
                    FixInfo::manual("Rewrite the link text in the authoring application."),
                );
            },
            None => ctx.pass(&LINKS, Some(node), "Links have descriptive text"),
        }
    }

    check_title(ctx, &DOC_TITLE, slides.first().and_then(|s| s.semantics.title.clone()));

    ctx.rule(&LANGUAGE);
    let default_lang = snap.metadata.default_text_language.is_some();
    for node in snap
        .nodes
        .iter()
        .filter(|n| n.context.slide.is_some() && n.props.contains_key("textStyles"))
    {
        if node.semantics.lang.is_some() || node.props.contains_key("languages") || default_lang {
            ctx.pass(&LANGUAGE, Some(node), "The text states a language");
        } else {
            ctx.report(
                &LANGUAGE,
                Some(node),
                Outcome::Fail,
                Severity::Warning,
                "Text states no language",
                "Neither the text runs nor the presentation's default text style carry a language.",
                Vec::new(),
                FixInfo {
                    fixability: Fixability::NeedsInput,
                    operations: vec![op(
                        "set_language",
                        Some(node),
                        json!({"language": null}),
                        json!({"language": ""}),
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
        }
    }

    ctx.rule(&CONTRAST);
    for (at, node) in snap
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.context.slide.is_some())
    {
        let Some(styles) = node.props.get("textStyles").and_then(Value::as_array) else {
            continue;
        };
        // Text in a box with no fill of its own shows whatever is painted
        // beneath it: the topmost earlier object that covers its centre.
        let behind = node.context.frame_emu.and_then(|f| {
            let (cx, cy) = (f[0] + f[2] / 2, f[1] + f[3] / 2);
            snap.nodes[..at].iter().rev().find(|o| {
                o.context.slide == node.context.slide
                    && o.props
                        .get("paint")
                        .and_then(Value::as_str)
                        .is_some_and(|p| p != "none")
                    && o.context.frame_emu.is_some_and(|g| {
                        cx >= g[0] && cx <= g[0] + g[2] && cy >= g[1] && cy <= g[1] + g[3]
                    })
            })
        });
        let mut judged = false;
        let mut worst: Option<(f64, f64, &Value, String, &str)> = None;
        for style in styles {
            let Some(color) = style["color"].as_str() else {
                continue;
            };
            // The shape has a fill of its own that is not one opaque colour:
            // nothing drawn beneath the shape is behind its text.
            if style["backgroundSource"] == "shapeFillUnresolved" {
                continue;
            }
            let own = style["backgroundSource"] == "shapeFill";
            let (background, source) = match (own, behind, node.context.frame_emu) {
                (true, ..) => (style["background"].as_str().map(str::to_string), "shapeFill"),
                (false, _, None) => (None, "unknown"),
                (false, Some(o), _) => (
                    o.props
                        .get("fill")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    "objectBehind",
                ),
                (false, None, _) => {
                    (style["background"].as_str().map(str::to_string), "slideBackground")
                },
            };
            let Some(background) = background else {
                continue;
            };
            if let Some((ratio, need, ok)) = judge_contrast(
                color,
                &background,
                style["sizePt"].as_f64(),
                style["bold"].as_bool().unwrap_or(false),
            ) {
                judged = true;
                if !ok && worst.as_ref().is_none_or(|w| ratio < w.0) {
                    worst = Some((ratio, need, style, background, source));
                }
            }
        }
        match worst {
            Some((ratio, need, style, background, source)) => ctx.report(
                &CONTRAST,
                Some(node),
                Outcome::Fail,
                Severity::Error,
                format!("Text contrast is {ratio:.2}:1, below {need}:1"),
                "The text colour is too close to its background for many readers.",
                vec![
                    Evidence::new("contrast.foreground", style["color"].as_str().unwrap_or(""), 1.0),
                    Evidence::new("contrast.background", background, 1.0),
                    Evidence::new("contrast.backgroundSource", source, 1.0),
                    Evidence::new("contrast.ratio", format!("{ratio:.2}"), 1.0),
                ],
                FixInfo::manual("Change the text or fill colour in the authoring application; colours are not written here."),
            ),
            None if judged => ctx.pass(&CONTRAST, Some(node), "Stated text colours meet the minimum"),
            None => ctx.report(
                &CONTRAST,
                Some(node),
                Outcome::NotEvaluated,
                Severity::Advisory,
                "Text contrast was not evaluated",
                "The text colour is inherited from the layout, master or theme, or the text sits over a picture or a fill this rule does not resolve.",
                Vec::new(),
                FixInfo::none(),
            ),
        }
    }
}

fn overlaps(a: [i64; 4], b: [i64; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn reading_order(ctx: &mut Ctx, slide: &Node) {
    let snap = ctx.snap;
    let number = slide.context.slide.unwrap_or(0) + 1;
    let order: Vec<&Node> = slide
        .props
        .get("readingOrder")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter_map(|id| snap.node(id))
                .collect()
        })
        .unwrap_or_default();
    if order.len() < 2 {
        ctx.pass(&ORDER, Some(slide), format!("Slide {number} has at most one object"));
        return;
    }
    if order.iter().any(|n| n.context.frame_emu.is_none()) {
        ctx.report(
            &ORDER,
            Some(slide),
            Outcome::NotEvaluated,
            Severity::Advisory,
            format!("Reading order of slide {number} was not evaluated"),
            "The position of at least one object could not be determined from the slide, its layout or its master.",
            Vec::new(),
            FixInfo::none(),
        );
        return;
    }
    let height = slide.context.frame_emu.map_or(6_858_000, |f| f[3]).max(1);
    // A slide shorter than twelve units still has bands of one unit.
    let band = (height / 12).max(1);
    let mut visual: Vec<&Node> = order.clone();
    visual.sort_by_key(|n| {
        let f = n.context.frame_emu.unwrap_or([0; 4]);
        let is_title = n.semantics.role.as_deref() == Some("slideTitle");
        (!is_title, f[1] / band, f[0])
    });
    let current_ids: Vec<&str> = order.iter().map(|n| n.id.as_str()).collect();
    let visual_ids: Vec<&str> = visual.iter().map(|n| n.id.as_str()).collect();
    if current_ids == visual_ids {
        ctx.pass(&ORDER, Some(slide), format!("Slide {number} reads top to bottom, title first"));
        return;
    }
    let mut conflicts = 0;
    for (i, a) in order.iter().enumerate() {
        for b in &order[i + 1..] {
            let flipped = visual_ids.iter().position(|x| *x == a.id)
                > visual_ids.iter().position(|x| *x == b.id);
            if flipped
                && overlaps(
                    a.context.frame_emu.unwrap_or([0; 4]),
                    b.context.frame_emu.unwrap_or([0; 4]),
                )
            {
                conflicts += 1;
            }
        }
    }
    let title_late = order
        .iter()
        .position(|n| n.semantics.role.as_deref() == Some("slideTitle"))
        .is_some_and(|p| p > 0);
    let names = |list: &[&Node]| {
        list.iter()
            .map(|n| n.semantics.name.clone().unwrap_or_else(|| n.id.clone()))
            .collect::<Vec<_>>()
            .join(" → ")
    };
    let operation = op(
        "set_reading_order",
        Some(slide),
        json!({"order": current_ids}),
        json!({"order": visual_ids}),
    );
    ctx.report(
        &ORDER,
        Some(slide),
        Outcome::NeedsReview,
        Severity::Warning,
        if title_late { format!("Slide {number}: the title is not read first") } else { format!("Slide {number}: objects are not read in the order they appear") },
        format!("A screen reader reads: {}. Top to bottom the slide shows: {}.", names(&order), names(&visual)),
        vec![Evidence::new("order.current", names(&order), 1.0), Evidence::new("order.visual", names(&visual), 0.6), Evidence::new("order.stackingConflicts", conflicts.to_string(), 1.0)],
        if conflicts == 0 {
            FixInfo {
                fixability: Fixability::Automatic,
                operations: vec![operation],
                inputs: Vec::new(),
                note: Some("The proposed order is top to bottom, left to right, title first. Confirm it is the order the slide should be read in.".to_string()),
                changes_rendering: false,
            }
        } else {
            FixInfo {
                fixability: Fixability::Blocked,
                operations: Vec::new(),
                inputs: Vec::new(),
                note: Some(format!(
                    "Reordering would change which of {conflicts} overlapping pair(s) of objects is drawn on top, because the shape tree order is also the stacking order. Reorder in the authoring application's reading-order pane after checking the overlaps."
                )),
                changes_rendering: true,
            }
        },
    );
}
