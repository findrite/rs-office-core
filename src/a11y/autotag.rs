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
    let mut proposals = Vec::new();
    let mut notes = Vec::new();
    match snap.format {
        Format::Docx => docx(snap, &mut proposals, &mut notes),
        Format::Pptx => pptx(snap, &mut proposals, &mut notes),
        Format::Xlsx => xlsx(snap, &mut proposals, &mut notes),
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
    notes.push("Headings are proposed from a paragraph's own formatting against the body font; lists typed by hand are reported by the checker and have no native writer.".to_string());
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
