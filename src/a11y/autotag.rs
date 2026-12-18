// SPDX-License-Identifier: MIT OR Apache-2.0
//! Auto tag: semantic suggestions for a document, with the evidence behind
//! each and the native operations that would persist it.
//!
//! Evidence is used in a fixed order: what the file natively states, then
//! what its styles resolve to, then where things sit, then rules of thumb.
//! Nothing here calls a model or a service. A proposal is a suggestion until
//! its operations are applied and read back; a role with no native place to
//! live in the format says so and offers no operation.
//!
//! The proposals follow the format's own semantics. A workbook is not given
//! headings or a reading order, and no document is flattened into a single
//! tag tree.

use serde_json::{Map, Value, json};

use super::check;
use super::model::*;
use super::package::sha256_hex;

fn props(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), v.clone()))
        .collect()
}

fn persisted() -> Persistence {
    Persistence {
        supported: true,
        reason: None,
    }
}

fn not_persisted(reason: &str) -> Persistence {
    Persistence {
        supported: false,
        reason: Some(reason.to_string()),
    }
}

#[allow(clippy::too_many_arguments)]
fn proposal(
    node: &Node,
    role: &str,
    properties: Map<String, Value>,
    current: Map<String, Value>,
    evidence: Vec<Evidence>,
    provenance: Provenance,
    confidence: f32,
    persistence: Persistence,
    operations: Vec<Operation>,
    changes_rendering: bool,
) -> Proposal {
    Proposal {
        id: format!("{role}@{}", node.id),
        target: node.id.clone(),
        role: role.to_string(),
        properties,
        current,
        evidence,
        provenance,
        confidence,
        review_state: ReviewState::Proposed,
        persistence,
        operations,
        changes_rendering,
    }
}

/// Suggest roles and properties for a snapshot.
pub fn propose(snap: &DocumentSnapshot) -> ProposalSet {
    propose_with_layout(snap, None)
}

/// [`propose`], with the regions a layout model found in pictures of the
/// document as further evidence. The regions never override what the file
/// states: they raise or add suggestions for content the file leaves
/// unmarked. Hints made for another document or revision are refused in a
/// note and not used.
pub fn propose_with_layout(snap: &DocumentSnapshot, hints: Option<&LayoutHints>) -> ProposalSet {
    let mut proposals = Vec::new();
    let mut notes = Vec::new();
    match snap.format {
        Format::Docx => docx(snap, &mut proposals, &mut notes),
        Format::Pptx => pptx(snap, &mut proposals, &mut notes),
        Format::Xlsx => xlsx(snap, &mut proposals, &mut notes),
    }
    if let Some(hints) = hints {
        if hints.document_id != snap.document_id || hints.revision != snap.revision {
            notes.push(format!(
                "Layout regions were given for revision {} of {}; this is revision {} of {}, so they were not used.",
                hints.revision, hints.document_id, snap.revision, snap.document_id
            ));
        } else {
            layout(snap, hints, &mut proposals, &mut notes);
        }
    }
    let digest: String = proposals
        .iter()
        .map(|p| format!("{}|{}|", p.id, serde_json::to_string(&p.properties).unwrap_or_default()))
        .collect();
    ProposalSet {
        schema_version: SCHEMA_VERSION,
        engine_version: ENGINE_VERSION.to_string(),
        document_id: snap.document_id.clone(),
        format: snap.format,
        revision: snap.revision,
        package_hash: snap.package_hash.clone(),
        analysis_id: sha256_hex(
            format!("{}|{}|{}|{digest}", snap.revision, snap.package_hash, ENGINE_VERSION)
                .as_bytes(),
        )[..32]
            .to_string(),
        proposals,
        notes,
    }
}

/// What a layout model calls a region, reduced to the roles used here.
fn region_role(label: &str) -> Option<&'static str> {
    let l = label.to_ascii_lowercase().replace([' ', '_'], "-");
    match l.as_str() {
        "title" | "doc-title" | "section-header" | "paragraph-title" | "heading" => Some("heading"),
        "list-item" | "list" => Some("listItem"),
        "table" => Some("table"),
        "picture" | "figure" | "image" | "chart" => Some("figure"),
        _ => None,
    }
}

/// Fold layout regions into the proposals.
///
/// A region agrees with an existing suggestion: its evidence is added and
/// the confidence raised. A region marks content nothing else suggested
/// anything for: a suggestion is added, with the layout as its only
/// evidence and a confidence that says so. A region over content the file
/// already marks natively changes nothing.
fn layout(
    snap: &DocumentSnapshot,
    hints: &LayoutHints,
    out: &mut Vec<Proposal>,
    notes: &mut Vec<String>,
) {
    let evidence_of = |region: &LayoutRegion| {
        Evidence::new(
            "layout.region",
            format!("{} ({:.2})", region.label, region.score),
            region.score.clamp(0.0, 1.0) * 0.5,
        )
    };
    let mut used = 0usize;
    let mut list_items: Vec<(&Node, &LayoutRegion)> = Vec::new();
    for region in &hints.regions {
        let Some(role) = region_role(&region.label) else {
            continue;
        };
        let nodes: Vec<&Node> = region
            .node_ids
            .iter()
            .filter_map(|id| snap.node(id))
            .collect();
        match role {
            "heading" if snap.format == Format::Docx => {
                // A heading region names one short paragraph; a region that
                // takes in several is a block of text the model mislabelled.
                let paragraphs: Vec<&&Node> = nodes
                    .iter()
                    .filter(|n| n.kind == NodeKind::Paragraph)
                    .collect();
                let [node] = paragraphs.as_slice() else {
                    continue;
                };
                if node.semantics.role.is_some() || node.semantics.list.is_some() {
                    continue;
                }
                if node
                    .text
                    .as_deref()
                    .is_none_or(|t| t.trim().is_empty() || t.chars().count() > 200)
                {
                    continue;
                }
                used += 1;
                let id = format!("heading@{}", node.id);
                if let Some(existing) = out.iter_mut().find(|p| p.id == id) {
                    existing.evidence.push(evidence_of(region));
                    existing.confidence = (existing.confidence + 0.15).min(0.9);
                } else {
                    let level = if region.label.to_ascii_lowercase().contains("title")
                        && !region.label.to_ascii_lowercase().contains("paragraph")
                    {
                        1
                    } else {
                        2
                    };
                    out.push(proposal(
                        node,
                        "heading",
                        props(&[("level", json!(level))]),
                        props(&[("level", Value::Null)]),
                        vec![evidence_of(region)],
                        Provenance::Layout,
                        (0.3 + region.score * 0.3).min(0.6),
                        persisted(),
                        vec![Operation::new(
                            "set_heading_level",
                            Some(&node.id),
                            Some(json!({"level": null})),
                            json!({"level": level}),
                        )],
                        false,
                    ));
                }
            },
            "listItem" if snap.format == Format::Docx => {
                for node in nodes.iter().filter(|n| n.kind == NodeKind::Paragraph) {
                    if node.semantics.list.is_none() && node.semantics.role.is_none() {
                        list_items.push((node, region));
                    }
                }
            },
            "table" => {
                let has_native = nodes.iter().any(|n| {
                    matches!(
                        n.kind,
                        NodeKind::Table
                            | NodeKind::TableRow
                            | NodeKind::TableCell
                            | NodeKind::SheetTable
                            | NodeKind::Cell
                            | NodeKind::GraphicFrame
                    )
                });
                if has_native || snap.format == Format::Xlsx {
                    continue;
                }
                let Some(first) = nodes.first() else { continue };
                used += 1;
                out.push(proposal(
                    first,
                    "table",
                    props(&[("nodes", json!(nodes.len()))]),
                    Map::new(),
                    vec![evidence_of(region)],
                    Provenance::Layout,
                    (0.25 + region.score * 0.25).min(0.5),
                    not_persisted("the content is laid out like a table with tabs, spaces or separate text boxes; rebuilding it as a native table moves content and is done in the authoring application"),
                    Vec::new(),
                    false,
                ));
            },
            "figure" => {
                // A figure region with nothing native in it is a picture the
                // file draws some other way; one over a picture that has no
                // alternative text agrees with the suggestion already made.
                for node in nodes.iter().filter(|n| {
                    matches!(n.kind, NodeKind::Image | NodeKind::Chart | NodeKind::Group)
                }) {
                    if let Some(existing) = out
                        .iter_mut()
                        .find(|p| p.id == format!("figure@{}", node.id))
                    {
                        if !existing.evidence.iter().any(|e| e.rule == "layout.region") {
                            existing.evidence.push(evidence_of(region));
                            used += 1;
                        }
                    }
                }
            },
            _ => {},
        }
    }
    // Paragraphs the layout calls list items, in document order, become
    // lists where two or more follow each other.
    if !list_items.is_empty() {
        let body = check::docx::body_paragraphs(snap);
        let position = |id: &str| body.iter().position(|p| p.id == id);
        let mut marked: Vec<(usize, &Node, &LayoutRegion)> = list_items
            .iter()
            .filter_map(|(n, r)| position(&n.id).map(|at| (at, *n, *r)))
            .collect();
        marked.sort_by_key(|m| m.0);
        marked.dedup_by_key(|m| m.0);
        let mut at = 0;
        while at < marked.len() {
            let mut end = at + 1;
            while end < marked.len() && marked[end].0 == marked[end - 1].0 + 1 {
                end += 1;
            }
            let run = &marked[at..end];
            at = end;
            if run.len() < 2 {
                continue;
            }
            let first = run[0].1;
            let id = format!("list@{}", first.id);
            used += 1;
            if let Some(existing) = out.iter_mut().find(|p| p.id == id) {
                existing.evidence.push(evidence_of(run[0].2));
                existing.confidence = (existing.confidence + 0.15).min(0.9);
                continue;
            }
            // Typed labels decide the kind; without any, the items are
            // made a bulleted list and nothing is stripped from them.
            let numbered = !matches!(
                check::docx::typed_list_label(first.text.as_deref().unwrap_or("")),
                None | Some((check::docx::TypedLabel::Bullet, _))
            );
            let items: Vec<&str> = run.iter().map(|m| m.1.id.as_str()).collect();
            out.push(proposal(
                first,
                "list",
                props(&[("items", json!(items.len())), ("kind", json!(if numbered { "number" } else { "bullet" }))]),
                props(&[("list", Value::Null)]),
                vec![evidence_of(run[0].2), Evidence::new("list.items", items.len().to_string(), 0.2)],
                Provenance::Layout,
                0.45,
                persisted(),
                vec![Operation::new(
                    "make_list",
                    Some(&first.id),
                    Some(json!({"list": null})),
                    json!({"items": items, "kind": if numbered { "number" } else { "bullet" }, "stripLabels": true}),
                )],
                true,
            ));
        }
    }
    notes.push(format!(
        "{} layout region(s) from {} were read as evidence; {} added to or strengthened a suggestion. A region is a guess from a picture of the page: it never replaces what the file states.",
        hints.regions.len(),
        if hints.model.is_empty() { "the layout model" } else { hints.model.as_str() },
        used
    ));
}

fn native(node: &Node, role: &str, properties: Map<String, Value>, how: &str) -> Proposal {
    proposal(
        node,
        role,
        properties.clone(),
        properties,
        vec![Evidence::new("native", how, 1.0)],
        Provenance::Native,
        1.0,
        persisted(),
        Vec::new(),
        false,
    )
}

fn docx(snap: &DocumentSnapshot, out: &mut Vec<Proposal>, notes: &mut Vec<String>) {
    for node in &snap.nodes {
        match node.kind {
            NodeKind::Paragraph => {
                let s = &node.semantics;
                if s.role.as_deref() == Some("heading") {
                    let how = format!(
                        "{} ({})",
                        s.level_source.as_deref().unwrap_or("style"),
                        s.style_name.as_deref().unwrap_or("")
                    );
                    out.push(native(node, "heading", props(&[("level", json!(s.level))]), &how));
                } else if s.role.as_deref() == Some("title") {
                    out.push(native(node, "title", Map::new(), "Title style"));
                } else if let Some(list) = s.list {
                    out.push(native(
                        node,
                        "listItem",
                        props(&[("numId", json!(list[0])), ("level", json!(list[1]))]),
                        "w:numPr",
                    ));
                } else if let Some((level, evidence)) = check::visual_heading_docx(node) {
                    let confidence =
                        (0.35 + evidence.iter().map(|e| e.weight).sum::<f32>() * 0.3).min(0.8);
                    out.push(proposal(
                        node,
                        "heading",
                        props(&[("level", json!(level))]),
                        props(&[("level", Value::Null)]),
                        evidence,
                        Provenance::Heuristic,
                        confidence,
                        persisted(),
                        vec![Operation::new(
                            "set_heading_level",
                            Some(&node.id),
                            Some(json!({"level": null})),
                            json!({"level": level}),
                        )],
                        false,
                    ));
                }
            },
            NodeKind::Table => {
                let rows = node.props.get("rows").and_then(Value::as_u64).unwrap_or(0);
                if node.semantics.header_row == Some(true) {
                    out.push(native(
                        node,
                        "tableHeaderRow",
                        props(&[("header", json!(true))]),
                        "w:tblHeader on the first row",
                    ));
                } else if rows >= 2 {
                    let first_row_bold = node
                        .children
                        .first()
                        .and_then(|r| snap.node(r))
                        .map(|row| {
                            let cells: Vec<&Node> =
                                row.children.iter().filter_map(|c| snap.node(c)).collect();
                            let paragraphs: Vec<&Node> = cells
                                .iter()
                                .flat_map(|c| c.children.iter().filter_map(|p| snap.node(p)))
                                .filter(|p| p.text.as_deref().is_some_and(|t| !t.trim().is_empty()))
                                .collect();
                            !paragraphs.is_empty()
                                && paragraphs.iter().all(|p| {
                                    p.props
                                        .get("bold")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false)
                                })
                        })
                        .unwrap_or(false);
                    let style_first_row = node
                        .props
                        .get("styleFirstRow")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let mut evidence = vec![Evidence::new("table.rows", rows.to_string(), 0.2)];
                    if style_first_row {
                        evidence.push(Evidence::new("style.tblLook.firstRow", "true", 0.4));
                    }
                    if first_row_bold {
                        evidence.push(Evidence::new("format.firstRowBold", "true", 0.3));
                    }
                    let provenance = if style_first_row {
                        Provenance::Style
                    } else {
                        Provenance::Heuristic
                    };
                    out.push(proposal(
                        node,
                        "tableHeaderRow",
                        props(&[("header", json!(true))]),
                        props(&[("header", json!(false))]),
                        evidence,
                        provenance,
                        if style_first_row {
                            0.75
                        } else if first_row_bold {
                            0.6
                        } else {
                            0.35
                        },
                        persisted(),
                        vec![Operation::new(
                            "set_table_header_row",
                            Some(&node.id),
                            Some(json!({"header": false})),
                            json!({"header": true}),
                        )],
                        true,
                    ));
                }
            },
            NodeKind::Image | NodeKind::Chart | NodeKind::Shape | NodeKind::Group => {
                figure(node, out)
            },
            _ => {},
        }
    }
    // Lists typed by hand: runs of paragraphs with bullets or numbers of one kind.
    let body = check::docx::body_paragraphs(snap);
    for (start, end) in check::docx::typed_list_runs(&body) {
        let first = body[start];
        let items: Vec<&str> = body[start..end].iter().map(|p| p.id.as_str()).collect();
        let numbered = !matches!(
            check::docx::typed_list_label(first.text.as_deref().unwrap_or("")),
            Some((check::docx::TypedLabel::Bullet, _))
        );
        let kind = if numbered { "number" } else { "bullet" };
        out.push(proposal(
            first,
            "list",
            props(&[("items", json!(items.len())), ("kind", json!(kind))]),
            props(&[("list", Value::Null)]),
            vec![
                Evidence::new(
                    "list.typedLabels",
                    format!("{} consecutive paragraphs", items.len()),
                    0.6,
                ),
                Evidence::new(
                    "list.firstItem",
                    first
                        .text
                        .clone()
                        .unwrap_or_default()
                        .chars()
                        .take(60)
                        .collect::<String>(),
                    0.2,
                ),
            ],
            Provenance::Heuristic,
            (0.5 + 0.05 * items.len() as f32).min(0.8),
            persisted(),
            vec![Operation::new(
                "make_list",
                Some(&first.id),
                Some(json!({"list": null})),
                json!({"items": items, "kind": kind, "stripLabels": true}),
            )],
            true,
        ));
    }
    notes.push("Headings are proposed from a paragraph's own formatting against the body font; lists typed by hand are proposed from their labels and written as native numbering.".to_string());
}

fn figure(node: &Node, out: &mut Vec<Proposal>) {
    let s = &node.semantics;
    if s.decorative == Some(true) {
        out.push(native(
            node,
            "decorative",
            props(&[("decorative", json!(true))]),
            "adec:decorative",
        ));
    } else if let Some(alt) = &s.alt_text {
        out.push(native(node, "figure", props(&[("altText", json!(alt))]), "descr"));
    } else {
        out.push(proposal(
            node,
            "figure",
            props(&[("altText", Value::Null)]),
            props(&[("altText", Value::Null)]),
            vec![Evidence::new(
                "alt.missing",
                s.name.clone().unwrap_or_default(),
                1.0,
            )],
            Provenance::Native,
            1.0,
            if node
                .capabilities
                .iter()
                .any(|c| c.kind == "set_alt_text" && c.supported)
            {
                persisted()
            } else {
                not_persisted("the object's alternative text cannot be written")
            },
            Vec::new(),
            false,
        ));
    }
}

fn pptx(snap: &DocumentSnapshot, out: &mut Vec<Proposal>, notes: &mut Vec<String>) {
    for node in &snap.nodes {
        match node.kind {
            NodeKind::Slide => {
                if let Some(title) = &node.semantics.title {
                    out.push(native(
                        node,
                        "slideTitle",
                        props(&[("title", json!(title))]),
                        "title placeholder",
                    ));
                } else if node.props.get("titlePlaceholders").and_then(Value::as_u64) == Some(0) {
                    // The topmost short text box is the likeliest title, but a
                    // text box is not a title placeholder and cannot be made one here.
                    let candidate = node
                        .children
                        .iter()
                        .filter_map(|c| snap.node(c))
                        .filter(|c| {
                            c.kind == NodeKind::Shape
                                && c.text.as_deref().is_some_and(|t| {
                                    (1..=120).contains(&t.trim().chars().count())
                                        && !t.contains('\n')
                                })
                        })
                        .min_by_key(|c| c.context.frame_emu.map_or(i64::MAX, |f| f[1]));
                    if let Some(candidate) = candidate {
                        out.push(proposal(
                            candidate,
                            "slideTitle",
                            props(&[("title", json!(candidate.text))]),
                            props(&[("placeholder", json!(candidate.semantics.placeholder))]),
                            vec![
                                Evidence::new("layout.topmostTextBox", "true", 0.4),
                                Evidence::new("format.fontSizePt", candidate.props.get("fontSizePt").map(|v| v.to_string()).unwrap_or_default(), 0.2),
                            ],
                            Provenance::Layout,
                            0.45,
                            not_persisted("turning a text box into a title placeholder changes how it inherits its position and formatting from the layout; it is done in the authoring application"),
                            Vec::new(),
                            true,
                        ));
                    }
                }
            },
            NodeKind::Table => {
                if node.semantics.header_row == Some(true) {
                    out.push(native(
                        node,
                        "tableHeaderRow",
                        props(&[("header", json!(true))]),
                        "a:tblPr firstRow",
                    ));
                } else {
                    out.push(proposal(
                        node,
                        "tableHeaderRow",
                        props(&[("header", json!(true))]),
                        props(&[("header", json!(false))]),
                        vec![Evidence::new(
                            "table.rows",
                            node.props
                                .get("rows")
                                .map(|v| v.to_string())
                                .unwrap_or_default(),
                            0.3,
                        )],
                        Provenance::Heuristic,
                        0.4,
                        persisted(),
                        vec![Operation::new(
                            "set_table_header_row",
                            Some(&node.id),
                            Some(json!({"header": false})),
                            json!({"header": true}),
                        )],
                        true,
                    ));
                }
            },
            NodeKind::Image | NodeKind::Chart | NodeKind::GraphicFrame | NodeKind::Group
                if !node.props.contains_key("inGroup") =>
            {
                figure(node, out)
            },
            NodeKind::Shape
                if node.semantics.placeholder.as_deref() == Some("body")
                    && node.text.as_deref().is_some_and(|t| t.lines().count() >= 2) =>
            {
                out.push(native(
                    node,
                    "list",
                    props(&[(
                        "items",
                        json!(node.text.as_deref().map_or(0, |t| t.lines().count())),
                    )]),
                    "body placeholder paragraphs",
                ));
            },
            _ => {},
        }
    }
    notes.push("Reading-order suggestions are in the checker, where the stacking conflicts of each reorder are worked out.".to_string());
}

fn xlsx(snap: &DocumentSnapshot, out: &mut Vec<Proposal>, notes: &mut Vec<String>) {
    for node in &snap.nodes {
        match node.kind {
            NodeKind::SheetTable => {
                let header = node.semantics.header_row == Some(true);
                out.push(native(
                    node,
                    "table",
                    props(&[
                        ("headerRow", json!(header)),
                        ("range", json!(node.context.range)),
                        ("columns", node.props.get("columns").cloned().unwrap_or(Value::Null)),
                    ]),
                    "table part",
                ));
            },
            NodeKind::Sheet => {
                let tables = node
                    .props
                    .get("tables")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let cells = node.props.get("cells").and_then(Value::as_u64).unwrap_or(0);
                let first_row: Vec<&str> = node
                    .props
                    .get("firstRow")
                    .and_then(Value::as_array)
                    .map(|r| r.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let labels = first_row
                    .iter()
                    .filter(|t| !t.trim().is_empty() && t.trim().parse::<f64>().is_err())
                    .count();
                if tables == 0
                    && cells >= 6
                    && labels >= 2
                    && labels == first_row.iter().filter(|t| !t.trim().is_empty()).count()
                {
                    out.push(proposal(
                        node,
                        "table",
                        props(&[("headerRow", json!(true)), ("range", json!(node.context.range)), ("columns", json!(first_row))]),
                        props(&[("tables", json!(0))]),
                        vec![Evidence::new("sheet.firstRowAllText", labels.to_string(), 0.5), Evidence::new("sheet.cells", cells.to_string(), 0.2)],
                        Provenance::Heuristic,
                        0.5,
                        not_persisted("defining a table adds a table part, changes the range's formatting and can break formulas that overlap it; it is done in the authoring application"),
                        Vec::new(),
                        true,
                    ));
                }
            },
            NodeKind::Image
            | NodeKind::Chart
            | NodeKind::Shape
            | NodeKind::Group
            | NodeKind::GraphicFrame
                if node.context.anchor_index.is_some() =>
            {
                figure(node, out)
            },
            _ => {},
        }
    }
    notes.push("A workbook is described by its sheets, tables, ranges and drawing objects. No headings or reading order are proposed for it.".to_string());
}
