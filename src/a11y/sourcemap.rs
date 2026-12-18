// SPDX-License-Identifier: MIT OR Apache-2.0
//! The source mapper: ties what a renderer drew to the native node it came
//! from, for one revision.
//!
//! The renderer says what it drew in its own terms — a paragraph by its
//! position among the paragraphs of a part, a shape by its id and place in
//! the shape tree, a cell by row and column. The mapper finds the node with
//! the same identity in the snapshot of the same revision. Text is used only
//! to confirm a match, never to make one: repeated text, the same picture
//! placed twice and equal cell values all map by identity. A fragment that
//! fits several nodes is reported as ambiguous with its candidates and maps
//! to none of them.

use serde_json::Value;

use super::extract::xlsx::{parse_range, to_a1};
use super::model::*;

fn squash(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .take(24)
        .collect()
}

/// Whether two texts of the same object agree, comparing letters and digits
/// only. `None` when either side has nothing to compare.
fn text_agrees(drawn: Option<&str>, native: Option<&str>) -> Option<bool> {
    let (a, b) = (squash(drawn?), squash(native?));
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let n = a.chars().count().min(b.chars().count()).min(12);
    let head = |s: &str| s.chars().take(n).collect::<String>();
    Some(head(&a) == head(&b) || a.contains(&head(&b)) || b.contains(&head(&a)))
}

fn mapped(index: u32, node: &Node, evidence: Vec<Evidence>) -> MappedFragment {
    MappedFragment {
        index,
        status: MappingStatus::Mapped,
        node_id: Some(node.id.clone()),
        candidates: Vec::new(),
        evidence,
    }
}

fn unmapped(index: u32, why: &str) -> MappedFragment {
    MappedFragment {
        index,
        status: MappingStatus::Unmapped,
        node_id: None,
        candidates: Vec::new(),
        evidence: vec![Evidence::new("unmapped", why, 1.0)],
    }
}

fn ambiguous(index: u32, candidates: Vec<String>, why: &str) -> MappedFragment {
    MappedFragment {
        index,
        status: MappingStatus::Ambiguous,
        node_id: None,
        candidates,
        evidence: vec![Evidence::new("ambiguous", why, 1.0)],
    }
}

fn is_drawing(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Image
            | NodeKind::Chart
            | NodeKind::Shape
            | NodeKind::Group
            | NodeKind::GraphicFrame
            | NodeKind::Connector
    )
}

fn one(snap: &DocumentSnapshot, index: u32, fragment: &LayoutFragment) -> MappedFragment {
    let key = &fragment.key;
    let num = |name: &str| key.get(name).and_then(Value::as_u64).map(|v| v as u32);
    let text = |name: &str| key.get(name).and_then(Value::as_str);
    let part = text("part").map(|p| p.trim_start_matches('/'));
    match text("type") {
        Some("paragraph") => {
            let (Some(part), Some(ordinal)) = (part, num("ordinal")) else {
                return unmapped(index, "the key has no part or ordinal");
            };
            let Some(node) = snap.nodes.iter().find(|n| {
                n.kind == NodeKind::Paragraph
                    && n.source.part == part
                    && n.context.paragraph_ordinal == Some(ordinal)
            }) else {
                return unmapped(index, "the part has no paragraph at that position");
            };
            let mut evidence = vec![Evidence::new(
                "identity.paragraphOrdinal",
                format!("{part}#{ordinal}"),
                1.0,
            )];
            match text_agrees(fragment.text.as_deref(), node.text.as_deref()) {
                Some(true) => evidence.push(Evidence::new("text.agrees", "true", 0.5)),
                Some(false) => {
                    return ambiguous(
                        index,
                        vec![node.id.clone()],
                        "the paragraph at that position holds different text than was drawn",
                    );
                },
                None => {},
            }
            mapped(index, node, evidence)
        },
        Some("image") => {
            let (Some(part), Some(ordinal)) = (part, num("paragraphOrdinal")) else {
                return unmapped(index, "the key has no part or paragraph");
            };
            let candidates: Vec<&Node> = snap
                .nodes
                .iter()
                .filter(|n| {
                    is_drawing(n.kind)
                        && n.source.part == part
                        && n.context.paragraph_ordinal == Some(ordinal)
                })
                .collect();
            match (num("index"), candidates.len()) {
                (_, 0) => unmapped(index, "the paragraph has no drawing"),
                (Some(i), _) => match candidates
                    .iter()
                    .find(|n| n.context.index_in_paragraph == Some(i))
                {
                    Some(node) => mapped(
                        index,
                        node,
                        vec![Evidence::new(
                            "identity.drawingInParagraph",
                            format!("{part}#{ordinal}/{i}"),
                            1.0,
                        )],
                    ),
                    None => unmapped(index, "the paragraph has no drawing at that index"),
                },
                (None, 1) => mapped(
                    index,
                    candidates[0],
                    vec![Evidence::new(
                        "identity.onlyDrawingInParagraph",
                        format!("{part}#{ordinal}"),
                        0.9,
                    )],
                ),
                (None, _) => ambiguous(
                    index,
                    candidates.iter().map(|n| n.id.clone()).collect(),
                    "the paragraph has several drawings and the renderer did not say which",
                ),
            }
        },
        Some("shape") => {
            let Some(slide) = num("slide") else {
                return unmapped(index, "the key has no slide");
            };
            let on_slide = || {
                snap.nodes.iter().filter(move |n| {
                    n.context.slide == Some(slide) && n.context.shape_path.is_some()
                })
            };
            let by_id = num("objectId").map(|id| id.to_string()).and_then(|id| {
                let hits: Vec<&Node> = on_slide()
                    .filter(|n| n.source.native_id.as_deref() == Some(id.as_str()))
                    .collect();
                (!hits.is_empty()).then_some(hits)
            });
            let by_path = text("path")
                .and_then(|p| on_slide().find(|n| n.context.shape_path.as_deref() == Some(p)));
            match (by_id, by_path) {
                (Some(hits), path) if hits.len() == 1 => {
                    let mut evidence = vec![Evidence::new(
                        "identity.nativeId",
                        format!(
                            "p:cNvPr/@id={}",
                            hits[0].source.native_id.clone().unwrap_or_default()
                        ),
                        1.0,
                    )];
                    if path.is_some_and(|p| p.id == hits[0].id) {
                        evidence.push(Evidence::new(
                            "identity.shapePath",
                            hits[0].context.shape_path.clone().unwrap_or_default(),
                            0.5,
                        ));
                    }
                    mapped(index, hits[0], evidence)
                },
                (Some(hits), Some(path)) if hits.iter().any(|h| h.id == path.id) => mapped(
                    index,
                    path,
                    vec![
                        Evidence::new(
                            "identity.shapePath",
                            path.context.shape_path.clone().unwrap_or_default(),
                            0.9,
                        ),
                        Evidence::new("identity.nativeIdShared", hits.len().to_string(), 0.1),
                    ],
                ),
                (Some(hits), _) => ambiguous(
                    index,
                    hits.iter().map(|n| n.id.clone()).collect(),
                    "several shapes on the slide share that id",
                ),
                (None, Some(path)) => mapped(
                    index,
                    path,
                    vec![Evidence::new(
                        "identity.shapePath",
                        path.context.shape_path.clone().unwrap_or_default(),
                        0.8,
                    )],
                ),
                (None, None) => unmapped(
                    index,
                    "the slide has no shape with that id or path; it may come from the layout or master",
                ),
            }
        },
        Some("slide") => match num("slide").and_then(|s| {
            snap.nodes
                .iter()
                .find(|n| n.kind == NodeKind::Slide && n.context.slide == Some(s))
        }) {
            Some(node) => mapped(
                index,
                node,
                vec![Evidence::new(
                    "identity.slideIndex",
                    node.context.slide.unwrap_or(0).to_string(),
                    1.0,
                )],
            ),
            None => unmapped(index, "no such slide"),
        },
        Some("sheet") => match num("sheet").and_then(|s| {
            snap.nodes
                .iter()
                .find(|n| n.kind == NodeKind::Sheet && n.context.sheet == Some(s))
        }) {
            Some(node) => mapped(
                index,
                node,
                vec![Evidence::new(
                    "identity.sheetIndex",
                    node.context.sheet.unwrap_or(0).to_string(),
                    1.0,
                )],
            ),
            None => unmapped(index, "no such sheet"),
        },
        Some("cell") => {
            let (Some(sheet), Some(row), Some(col)) = (num("sheet"), num("row"), num("col")) else {
                return unmapped(index, "the key has no sheet, row or column");
            };
            let Some(sheet_node) = snap
                .nodes
                .iter()
                .find(|n| n.kind == NodeKind::Sheet && n.context.sheet == Some(sheet))
            else {
                return unmapped(index, "no such sheet");
            };
            let reference = to_a1(col, row);
            if let Some(node) = snap.node(&format!("{}#{reference}", sheet_node.id)) {
                return mapped(
                    index,
                    node,
                    vec![Evidence::new(
                        "identity.cell",
                        format!(
                            "{}!{reference}",
                            sheet_node.semantics.name.clone().unwrap_or_default()
                        ),
                        1.0,
                    )],
                );
            }
            // A cell inside a merged range is drawn as the range's first cell.
            let merge = snap.nodes.iter().find(|n| {
                n.kind == NodeKind::MergedRange
                    && n.context.sheet == Some(sheet)
                    && n.context
                        .range
                        .as_deref()
                        .and_then(parse_range)
                        .is_some_and(|(c1, r1, c2, r2)| {
                            (c1..=c2).contains(&col) && (r1..=r2).contains(&row)
                        })
            });
            if let Some((c1, r1, _, _)) = merge
                .and_then(|m| m.context.range.as_deref())
                .and_then(parse_range)
            {
                if let Some(node) = snap.node(&format!("{}#{}", sheet_node.id, to_a1(c1, r1))) {
                    return mapped(
                        index,
                        node,
                        vec![Evidence::new(
                            "identity.mergedRange",
                            merge
                                .and_then(|m| m.context.range.clone())
                                .unwrap_or_default(),
                            0.9,
                        )],
                    );
                }
            }
            unmapped(
                index,
                "the sheet has no element for that cell: it is empty, or beyond the listed cells",
            )
        },
        Some("drawing") => {
            let (Some(sheet), Some(anchor)) = (num("sheet"), num("anchorIndex")) else {
                return unmapped(index, "the key has no sheet or anchor");
            };
            match snap
                .nodes
                .iter()
                .find(|n| n.context.sheet == Some(sheet) && n.context.anchor_index == Some(anchor))
            {
                Some(node) => mapped(
                    index,
                    node,
                    vec![Evidence::new(
                        "identity.anchorIndex",
                        anchor.to_string(),
                        1.0,
                    )],
                ),
                None => unmapped(index, "the sheet's drawing has no anchor at that index"),
            }
        },
        Some(other) => unmapped(index, &format!("fragments of type '{other}' are not mapped")),
        None => unmapped(index, "the key has no type"),
    }
}

/// Map every fragment of a layout to a node of the snapshot.
pub fn map(snap: &DocumentSnapshot, evidence: &LayoutEvidence) -> SourceMap {
    let stale = evidence.revision != snap.revision
        || evidence.package_hash != snap.package_hash
        || evidence.document_id != snap.document_id;
    let fragments: Vec<MappedFragment> = evidence
        .fragments
        .iter()
        .enumerate()
        .map(|(i, f)| {
            if stale {
                MappedFragment {
                    index: i as u32,
                    status: MappingStatus::Stale,
                    node_id: None,
                    candidates: Vec::new(),
                    evidence: vec![Evidence::new(
                        "stale",
                        format!(
                            "laid out for revision {}, document is at {}",
                            evidence.revision, snap.revision
                        ),
                        1.0,
                    )],
                }
            } else {
                one(snap, i as u32, f)
            }
        })
        .collect();
    let count = |s: MappingStatus| fragments.iter().filter(|f| f.status == s).count() as u32;
    SourceMap {
        schema_version: SCHEMA_VERSION,
        document_id: snap.document_id.clone(),
        revision: snap.revision,
        layout_revision: evidence.layout_revision,
        mapped: count(MappingStatus::Mapped),
        ambiguous: count(MappingStatus::Ambiguous),
        unmapped: count(MappingStatus::Unmapped) + count(MappingStatus::Stale),
        fragments,
    }
}
