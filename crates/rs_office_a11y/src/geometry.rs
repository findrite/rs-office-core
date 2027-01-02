// SPDX-License-Identifier: MIT OR Apache-2.0
//! Where things are on a slide, in the units the file uses and in points.
//!
//! A position is a fact only where the file states one: a slide shape has a
//! frame in EMU (914,400 to the inch, 12,700 to the point). Text in a Word
//! document has no frame until an application lays it out, so none is
//! reported for it; a caller that needs one must render the page, and say
//! that it did. Nothing here is a ground for writing to a document: geometry
//! can rank candidates that identity and content already agree on, never
//! choose a target by itself.

use serde::Serialize;

use super::model::{DocumentSnapshot, Format, Node, NodeKind};

/// EMU per point.
pub const EMU_PER_POINT: f64 = 12_700.0;

/// A rectangle with its unit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl Rect {
    fn from_emu(f: [i64; 4]) -> Rect {
        Rect {
            x: f[0] as f64,
            y: f[1] as f64,
            width: f[2] as f64,
            height: f[3] as f64,
        }
    }

    fn to_points(self) -> Rect {
        let r = |v: f64| (v / EMU_PER_POINT * 1000.0).round() / 1000.0;
        Rect {
            x: r(self.x),
            y: r(self.y),
            width: r(self.width),
            height: r(self.height),
        }
    }

    /// The upright rectangle that holds this one turned about its centre.
    fn rotated_bounds(self, degrees: f64) -> Rect {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let w = (self.width * cos).abs() + (self.height * sin).abs();
        let h = (self.width * sin).abs() + (self.height * cos).abs();
        Rect {
            x: self.x + (self.width - w) / 2.0,
            y: self.y + (self.height - h) / 2.0,
            width: w,
            height: h,
        }
    }

    fn overlap_area(self, other: Rect) -> f64 {
        let w = (self.x + self.width).min(other.x + other.width) - self.x.max(other.x);
        let h = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        if w > 0.0 && h > 0.0 { w * h } else { 0.0 }
    }
}

/// Another object this one shares area with.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overlap {
    /// The other node.
    pub node_id: String,
    /// Share of this object's bounds that the other covers, 0 to 1.
    pub share: f64,
    /// Whether the other is drawn above this one.
    pub above: bool,
}

/// The place of one object.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    /// The node.
    pub node_id: String,
    /// Its kind.
    pub kind: NodeKind,
    /// A name for a person.
    pub label: String,
    /// The unit the file states the frame in.
    pub source_unit: &'static str,
    /// The frame in the slide's coordinate space, in the file's unit, with
    /// every enclosing group's scaling and offset applied.
    pub frame: Rect,
    /// The same frame in points.
    pub frame_pt: Rect,
    /// Rotation about the centre, clockwise, in degrees.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_deg: Option<f64>,
    /// The upright rectangle the rotated frame occupies, in points.
    pub bounds_pt: Rect,
    /// `own` when the shape states its frame, `inheritedPlaceholder` when it
    /// takes the frame of its layout or master placeholder.
    pub frame_source: String,
    /// Whether the object is inside a group.
    pub in_group: bool,
    /// Position in the drawing order of the slide, 0 at the back. Drawing
    /// order is also the order assistive technology reads in.
    pub stack_index: usize,
    /// Position in the order suggested by the layout: title first, then
    /// rows from the top, left to right.
    pub visual_index: usize,
    /// Objects that share area with this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlaps: Vec<Overlap>,
    /// Share of the bounds that lies outside the slide, 0 to 1.
    pub outside_slide: f64,
}

/// One slide.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideGeometry {
    /// The slide node.
    pub node_id: String,
    /// Slide number, from 1.
    pub number: u32,
    /// Slide size in points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_pt: Option<[f64; 2]>,
    /// Objects in drawing order, back to front.
    pub objects: Vec<Placement>,
    /// Node ids in the order the layout suggests.
    pub visual_order: Vec<String>,
    /// Whether the two orders differ.
    pub order_differs: bool,
    /// Whether putting the objects in the suggested order would change which
    /// of two overlapping objects is on top, and so change the picture.
    pub reorder_changes_picture: bool,
    /// Objects of the slide that have no frame in the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without_frame: Vec<String>,
}

/// What can be said about positions in a document.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeometryReport {
    /// Package format.
    pub format: Format,
    /// `frames` when the format states positions, `none` when it does not.
    pub coverage: &'static str,
    /// Why, when there is nothing to report.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Slides.
    pub slides: Vec<SlideGeometry>,
}

/// Rows start within this many points of each other.
const ROW_PT: f64 = 12.0;

fn label(node: &Node) -> String {
    let text = node
        .text
        .as_deref()
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let short: String = text.chars().take(60).collect();
    if !short.is_empty() {
        short
    } else {
        node.semantics
            .name
            .clone()
            .unwrap_or_else(|| format!("{:?}", node.kind))
    }
}

/// The positions the file states, per slide.
pub fn report(snapshot: &DocumentSnapshot) -> GeometryReport {
    if snapshot.format != Format::Pptx {
        return GeometryReport {
            format: snapshot.format,
            coverage: "none",
            note: Some(match snapshot.format {
                Format::Docx => "A Word document states no position for its text: where a paragraph falls depends on the page layout an application computes. Structure and ranges are reported instead; a visual comparison needs a rendering and must be labelled as one.".to_string(),
                _ => "A worksheet places content by cell reference, not by coordinates. Ranges and drawing anchors are reported in the snapshot.".to_string(),
            }),
            slides: Vec::new(),
        };
    }
    let mut slides = Vec::new();
    for slide in snapshot.nodes.iter().filter(|n| n.kind == NodeKind::Slide) {
        let size = slide.context.frame_emu.map(|f| [f[2] as f64, f[3] as f64]);
        let area = size.map(|s| Rect {
            x: 0.0,
            y: 0.0,
            width: s[0],
            height: s[1],
        });
        // Top-level objects in drawing order; group members are placed but
        // are moved, and read, with their group.
        let mut objects = Vec::new();
        let mut without_frame = Vec::new();
        let mut stack = 0usize;
        let mut walk: Vec<(&Node, bool)> = slide
            .children
            .iter()
            .rev()
            .filter_map(|id| snapshot.node(id))
            .map(|n| (n, false))
            .collect();
        while let Some((node, in_group)) = walk.pop() {
            for child in node
                .children
                .iter()
                .rev()
                .filter_map(|id| snapshot.node(id))
            {
                walk.push((child, true));
            }
            let Some(frame) = node.context.frame_emu else {
                if !matches!(node.kind, NodeKind::Paragraph) {
                    without_frame.push(node.id.clone());
                }
                continue;
            };
            let frame = Rect::from_emu(frame);
            let bounds = node
                .context
                .rotation_deg
                .map_or(frame, |d| frame.rotated_bounds(d));
            let outside = area.map_or(0.0, |a| {
                let total = bounds.width * bounds.height;
                if total > 0.0 {
                    (1.0 - bounds.overlap_area(a) / total).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            });
            objects.push((
                Placement {
                    node_id: node.id.clone(),
                    kind: node.kind,
                    label: label(node),
                    source_unit: "EMU",
                    frame,
                    frame_pt: frame.to_points(),
                    rotation_deg: node.context.rotation_deg.filter(|d| *d != 0.0),
                    bounds_pt: bounds.to_points(),
                    frame_source: node
                        .props
                        .get("frameSource")
                        .and_then(|v| v.as_str())
                        .unwrap_or("own")
                        .to_string(),
                    in_group,
                    stack_index: stack,
                    visual_index: 0,
                    overlaps: Vec::new(),
                    outside_slide: (outside * 1000.0).round() / 1000.0,
                },
                bounds,
                node.semantics.role.as_deref() == Some("title"),
            ));
            stack += 1;
        }
        // Overlaps, among everything that has a frame.
        let bounds: Vec<Rect> = objects.iter().map(|o| o.1).collect();
        for (i, (placement, own, _)) in objects.iter_mut().enumerate() {
            let total = own.width * own.height;
            for (j, other) in bounds.iter().enumerate() {
                let shared = own.overlap_area(*other);
                if i != j && shared > 0.0 && total > 0.0 {
                    placement.overlaps.push(Overlap {
                        node_id: String::new(),
                        share: ((shared / total) * 1000.0).round() / 1000.0,
                        above: j > i,
                    });
                    placement.overlaps.last_mut().expect("just pushed").node_id = j.to_string();
                }
            }
        }
        let ids: Vec<String> = objects.iter().map(|o| o.0.node_id.clone()).collect();
        for (placement, ..) in &mut objects {
            for o in &mut placement.overlaps {
                o.node_id = ids[o.node_id.parse::<usize>().unwrap_or(0)].clone();
            }
        }
        // The order the layout suggests, for top-level objects.
        let mut top: Vec<usize> = (0..objects.len())
            .filter(|i| !objects[*i].0.in_group)
            .collect();
        let stacking: Vec<usize> = top.clone();
        top.sort_by(|a, b| {
            objects[*a]
                .1
                .y
                .partial_cmp(&objects[*b].1.y)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut rows: Vec<Vec<usize>> = Vec::new();
        for i in top {
            match rows.last_mut() {
                Some(row) if (objects[i].1.y - objects[row[0]].1.y) / EMU_PER_POINT <= ROW_PT => {
                    row.push(i)
                },
                _ => rows.push(vec![i]),
            }
        }
        let mut visual: Vec<usize> = rows
            .into_iter()
            .flat_map(|mut row| {
                row.sort_by(|a, b| {
                    objects[*a]
                        .1
                        .x
                        .partial_cmp(&objects[*b].1.x)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                row
            })
            .collect();
        if let Some(at) = visual.iter().position(|i| objects[*i].2) {
            let title = visual.remove(at);
            visual.insert(0, title);
        }
        for (rank, i) in visual.iter().enumerate() {
            objects[*i].0.visual_index = rank;
        }
        let order_differs = visual != stacking;
        // Two objects that overlap and would swap places in the drawing
        // order: the one that was underneath would come out on top.
        let rank = |i: usize| visual.iter().position(|v| *v == i);
        let reorder_changes_picture = stacking.iter().enumerate().any(|(a_at, a)| {
            stacking[a_at + 1..]
                .iter()
                .any(|b| rank(*a) > rank(*b) && objects[*a].1.overlap_area(objects[*b].1) > 0.0)
        });
        slides.push(SlideGeometry {
            node_id: slide.id.clone(),
            number: slide.context.slide.unwrap_or(0) + 1,
            size_pt: size.map(|s| [s[0] / EMU_PER_POINT, s[1] / EMU_PER_POINT]),
            visual_order: visual
                .iter()
                .map(|i| objects[*i].0.node_id.clone())
                .collect(),
            objects: objects.into_iter().map(|o| o.0).collect(),
            order_differs,
            reorder_changes_picture,
            without_frame,
        });
    }
    GeometryReport {
        format: snapshot.format,
        coverage: "frames",
        note: None,
        slides,
    }
}
