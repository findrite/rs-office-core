// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native structure and accessibility properties of a PresentationML
//! package: slides in presentation order, each slide's shape tree with groups
//! kept as groups, placeholders, tables, pictures, notes and hyperlinks.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::*;
use crate::package::Rel;
use crate::xml::{ElemId, XmlDoc};

/// Element names of the shape tree that are shapes.
pub const SHAPE_KINDS: &[&str] = &["sp", "pic", "graphicFrame", "grpSp", "cxnSp"];

/// Child shapes of a shape tree or group, in tree order. A shape wrapped in
/// markup-compatibility content is the first shape of its `mc:Choice`; the
/// wrapper element is returned alongside so an edit can move both together.
pub fn child_shapes(doc: &XmlDoc, tree: ElemId) -> Vec<(ElemId, ElemId)> {
    let mut out = Vec::new();
    for c in doc.children(tree) {
        if doc.ns(c) == ns::P && SHAPE_KINDS.contains(&doc.local(c)) {
            out.push((c, c));
        } else if doc.is(c, ns::MC, "AlternateContent") {
            let inner = doc.child(c, ns::MC, "Choice").and_then(|choice| {
                doc.children(choice)
                    .find(|s| doc.ns(*s) == ns::P && SHAPE_KINDS.contains(&doc.local(*s)))
            });
            if let Some(inner) = inner {
                out.push((inner, c));
            }
        }
    }
    out
}

/// The `p:cNvPr` and `p:nvPr` of a shape.
pub fn nv_props(doc: &XmlDoc, shape: ElemId) -> Option<(ElemId, Option<ElemId>)> {
    let nv = doc.children(shape).find(|c| {
        doc.ns(*c) == ns::P && doc.local(*c).starts_with("nv") && doc.local(*c).ends_with("Pr")
    })?;
    Some((doc.child(nv, ns::P, "cNvPr")?, doc.child(nv, ns::P, "nvPr")))
}

/// A frame in EMU: `[x, y, cx, cy]`.
type Frame = [i64; 4];

/// Maps a group's child coordinate space onto its parent's.
#[derive(Debug, Clone, Copy)]
struct Space {
    sx: f64,
    sy: f64,
    dx: f64,
    dy: f64,
}

impl Space {
    const IDENTITY: Space = Space {
        sx: 1.0,
        sy: 1.0,
        dx: 0.0,
        dy: 0.0,
    };

    fn apply(self, f: Frame) -> Frame {
        // A group can scale a position past what the format allows; it is
        // held at that bound, as every position read from the file is.
        let emu = |v: f64| (v.round() as i64).clamp(-MAX_EMU, MAX_EMU);
        [
            emu(f[0] as f64 * self.sx + self.dx),
            emu(f[1] as f64 * self.sy + self.dy),
            emu(f[2] as f64 * self.sx),
            emu(f[3] as f64 * self.sy),
        ]
    }

    fn for_group(self, off_ext: Frame, child: Frame) -> Space {
        let sx = if child[2] != 0 {
            off_ext[2] as f64 / child[2] as f64
        } else {
            1.0
        };
        let sy = if child[3] != 0 {
            off_ext[3] as f64 / child[3] as f64
        } else {
            1.0
        };
        Space {
            sx: self.sx * sx,
            sy: self.sy * sy,
            dx: self.dx + self.sx * (off_ext[0] as f64 - child[0] as f64 * sx),
            dy: self.dy + self.sy * (off_ext[1] as f64 - child[1] as f64 * sy),
        }
    }
}

fn xfrm_of(doc: &XmlDoc, shape: ElemId) -> Option<ElemId> {
    match doc.local(shape) {
        "graphicFrame" => doc.child(shape, ns::P, "xfrm"),
        "grpSp" => doc
            .child(shape, ns::P, "grpSpPr")
            .and_then(|p| doc.child(p, ns::A, "xfrm")),
        _ => doc
            .child(shape, ns::P, "spPr")
            .and_then(|p| doc.child(p, ns::A, "xfrm")),
    }
}

fn frame_of(doc: &XmlDoc, xfrm: ElemId, off: &str, ext: &str) -> Option<Frame> {
    let o = doc.child(xfrm, ns::A, off)?;
    let e = doc.child(xfrm, ns::A, ext)?;
    let n = |el: ElemId, a: &str| doc.attr(el, "", a).and_then(|v| emu(&v));
    Some([n(o, "x")?, n(o, "y")?, n(e, "cx")?, n(e, "cy")?])
}

/// Placeholder frames of a layout or master: `(type, idx, frame)`.
fn placeholder_frames(package: &Package, part: &str) -> Vec<(String, Option<String>, Frame)> {
    let Ok(doc) = package.xml(part) else {
        return Vec::new();
    };
    let Some(tree) = doc.path(doc.root(), ns::P, &["cSld", "spTree"]) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (shape, _) in child_shapes(&doc, tree) {
        let Some((_, Some(nvpr))) = nv_props(&doc, shape) else {
            continue;
        };
        let Some(ph) = doc.child(nvpr, ns::P, "ph") else {
            continue;
        };
        let Some(frame) = xfrm_of(&doc, shape).and_then(|x| frame_of(&doc, x, "off", "ext")) else {
            continue;
        };
        out.push((
            doc.attr(ph, "", "type")
                .unwrap_or_else(|| "body".to_string()),
            doc.attr(ph, "", "idx"),
            frame,
        ));
    }
    out
}

struct SlideCtx<'a> {
    part: &'a str,
    index: u32,
    rels: Vec<Rel>,
    id_counts: HashMap<String, u32>,
    inherited: Vec<Vec<(String, Option<String>, Frame)>>,
    background: Option<String>,
}

/// Extract a PresentationML package.
pub fn extract(package: &Package, b: &mut Builder) -> Result<()> {
    let Some(main) = package.main_part() else {
        return Ok(());
    };
    let Some(pres) = b.xml(&main) else {
        return Ok(());
    };
    b.interpreted(&main);
    let root = pres.root();
    let rels = package.rels(&main);
    b.metadata.default_text_language = pres.child(root, ns::P, "defaultTextStyle").and_then(|d| {
        pres.descendants(d).find_map(|e| {
            pres.is(e, ns::A, "defRPr")
                .then(|| pres.attr(e, "", "lang"))
                .flatten()
        })
    });
    let slide_size = pres.child(root, ns::P, "sldSz").map(|s| {
        let n = |a: &str| pres.attr(s, "", a).and_then(|v| emu(&v)).unwrap_or(0);
        [n("cx"), n("cy")]
    });
    let mut frames_cache: HashMap<String, Vec<(String, Option<String>, Frame)>> = HashMap::new();
    let ids: Vec<ElemId> = pres
        .child(root, ns::P, "sldIdLst")
        .map(|l| pres.children(l).collect())
        .unwrap_or_default();
    for (index, sld) in ids.into_iter().enumerate() {
        let Some(rid) = pres.attr(sld, ns::R, "id") else {
            continue;
        };
        let Some(part) = rels
            .iter()
            .find(|r| r.id == rid && !r.external)
            .map(|r| Package::resolve(&main, &r.target))
        else {
            b.gap("pptx-missing-slide", format!("slide {} has no part", index + 1), None);
            continue;
        };
        let Some(doc) = b.xml(&part) else { continue };
        b.interpreted(&part);
        let slide_rels = package.rels(&part);
        let layout = slide_rels
            .iter()
            .find(|r| r.kind() == "slideLayout")
            .map(|r| Package::resolve(&part, &r.target));
        let master = layout.as_deref().and_then(|l| {
            package
                .rels(l)
                .into_iter()
                .find(|r| r.kind() == "slideMaster")
                .map(|r| Package::resolve(l, &r.target))
        });
        let mut inherited = Vec::new();
        for source_part in [&layout, &master].into_iter().flatten() {
            let frames = frames_cache
                .entry(source_part.clone())
                .or_insert_with(|| placeholder_frames(package, source_part));
            inherited.push(frames.clone());
        }
        let sroot = doc.root();
        let csld = doc.child(sroot, ns::P, "cSld");
        let mut ctx = SlideCtx {
            part: &part,
            index: index as u32,
            rels: slide_rels,
            id_counts: HashMap::new(),
            inherited,
            background: csld
                .and_then(|c| doc.path(c, ns::P, &["bg", "bgPr"]))
                .and_then(|bg| doc.path(bg, ns::A, &["solidFill", "srgbClr"]))
                .and_then(|c| doc.attr(c, "", "val"))
                .map(|v| v.to_uppercase()),
        };
        for e in doc
            .descendants(sroot)
            .filter(|e| doc.is(*e, ns::P, "cNvPr"))
        {
            if let Some(id) = doc.attr(e, "", "id") {
                *ctx.id_counts.entry(id).or_default() += 1;
            }
        }
        let mut slide = node(
            part.clone(),
            NodeKind::Slide,
            source(
                &part,
                &doc,
                sroot,
                pres.attr(sld, "", "id")
                    .as_deref()
                    .map(|i| ("p:sldId/@id", i, true)),
                "",
            ),
        );
        slide.context.slide = Some(index as u32);
        slide.semantics.name = csld
            .and_then(|c| doc.attr(c, "", "name"))
            .filter(|n| !n.is_empty());
        if !truthy(doc.attr(sroot, "", "show"), true) {
            slide.semantics.hidden = Some(true);
        }
        if let Some(size) = slide_size {
            slide.context.frame_emu = Some([0, 0, size[0], size[1]]);
        }
        if let Some(layout) = &layout {
            prop(&mut slide, "layoutPart", layout.clone());
            if let Ok(ldoc) = package.xml(layout) {
                if let Some(kind) = ldoc.attr(ldoc.root(), "", "type") {
                    prop(&mut slide, "layoutType", kind);
                }
            }
        }
        slide.capabilities = vec![can("set_reading_order")];
        let slide_id = b.push(slide, None);

        let mut titles: Vec<(String, String)> = Vec::new();
        let mut order: Vec<String> = Vec::new();
        if let Some(tree) = csld.and_then(|c| doc.child(c, ns::P, "spTree")) {
            shapes(b, &doc, &ctx, tree, &slide_id, "", Space::IDENTITY, &mut titles, &mut order, 0);
            if doc
                .descendants(tree)
                .any(|e| doc.is(e, ns::P, "contentPart"))
            {
                b.gap(
                    "pptx-content-part",
                    "ink or other content parts on the slide are preserved but not read",
                    Some(&part),
                );
            }
        }
        if let Some(slide) = b.node_mut(&slide_id) {
            if let Some((shape, text)) = titles.first() {
                slide.semantics.title = Some(text.clone()).filter(|t| !t.trim().is_empty());
                prop(slide, "titleShape", shape.clone());
                prop(slide, "titlePlaceholders", titles.len() as u64);
            } else {
                prop(slide, "titlePlaceholders", 0u64);
            }
            prop(slide, "readingOrder", order);
        }
        if let Some(notes) = ctx
            .rels
            .iter()
            .find(|r| r.kind() == "notesSlide")
            .map(|r| Package::resolve(&part, &r.target))
        {
            if let Some(ndoc) = b.xml(&notes) {
                b.interpreted(&notes);
                let mut text = String::new();
                if let Some(tree) = ndoc.path(ndoc.root(), ns::P, &["cSld", "spTree"]) {
                    for (shape, _) in child_shapes(&ndoc, tree) {
                        let is_body = nv_props(&ndoc, shape)
                            .and_then(|(_, nvpr)| nvpr)
                            .and_then(|n| ndoc.child(n, ns::P, "ph"))
                            .is_some_and(|ph| ndoc.attr(ph, "", "type").as_deref() == Some("body"));
                        if is_body {
                            if let Some(body) = ndoc.child(shape, ns::P, "txBody") {
                                text.push_str(&drawingml_text(&ndoc, body));
                            }
                        }
                    }
                }
                let mut n = node(
                    notes.clone(),
                    NodeKind::Notes,
                    source(&notes, &ndoc, ndoc.root(), None, &text),
                );
                n.context.slide = Some(index as u32);
                set_text(&mut n, &text);
                b.push(n, Some(&slide_id));
            }
        }
        ctx.id_counts.clear();
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn shapes(
    b: &mut Builder,
    doc: &XmlDoc,
    ctx: &SlideCtx,
    tree: ElemId,
    parent: &str,
    path: &str,
    space: Space,
    titles: &mut Vec<(String, String)>,
    order: &mut Vec<String>,
    depth: u32,
) {
    if depth > 32 {
        b.gap(
            "pptx-deep-groups",
            "groups nested deeper than 32 levels are not read",
            Some(ctx.part),
        );
        return;
    }
    for (index, (shape, _wrapper)) in child_shapes(doc, tree).into_iter().enumerate() {
        let Some((cnv, nvpr)) = nv_props(doc, shape) else {
            continue;
        };
        let props = drawing_props(doc, cnv);
        let my_path = if path.is_empty() {
            index.to_string()
        } else {
            format!("{path}.{index}")
        };
        let unique = props
            .id
            .as_ref()
            .is_some_and(|i| ctx.id_counts.get(i) == Some(&1));
        let id = match (&props.id, unique) {
            (Some(i), true) => format!("{}#sp:{i}", ctx.part),
            _ => format!("{}#path:{my_path}", ctx.part),
        };
        let local = doc.local(shape);
        let table = (local == "graphicFrame")
            .then(|| doc.descendants(shape).find(|e| doc.is(*e, ns::A, "tbl")))
            .flatten();
        let graphic_uri = doc
            .path(shape, ns::A, &["graphic", "graphicData"])
            .and_then(|g| doc.attr(g, "", "uri"))
            .unwrap_or_default();
        let kind = match local {
            "pic" => NodeKind::Image,
            "grpSp" => NodeKind::Group,
            "cxnSp" => NodeKind::Connector,
            "graphicFrame" if table.is_some() => NodeKind::Table,
            "graphicFrame" if graphic_uri.ends_with("/chart") => NodeKind::Chart,
            "graphicFrame" => NodeKind::GraphicFrame,
            _ => NodeKind::Shape,
        };
        let body = doc.child(shape, ns::P, "txBody");
        let text = body.map(|t| drawingml_text(doc, t)).unwrap_or_default();
        let native = props.id.as_deref().map(|i| ("p:cNvPr/@id", i, unique));
        let mut n = node(
            id,
            kind,
            source(
                ctx.part,
                doc,
                shape,
                native,
                &format!("{}|{text}", props.descr.as_deref().unwrap_or("")),
            ),
        );
        n.context.slide = Some(ctx.index);
        n.context.shape_path = Some(my_path.clone());
        apply_drawing(&mut n, &props);
        if !text.is_empty() || body.is_some() {
            set_text(&mut n, &text);
        }
        let ph = nvpr.and_then(|n| doc.child(n, ns::P, "ph"));
        let ph_type = ph.map(|p| {
            doc.attr(p, "", "type")
                .unwrap_or_else(|| "body".to_string())
        });
        let ph_idx = ph.and_then(|p| doc.attr(p, "", "idx"));
        if let Some(t) = &ph_type {
            n.semantics.placeholder = Some(t.clone());
            if matches!(t.as_str(), "title" | "ctrTitle") {
                n.semantics.role = Some("slideTitle".to_string());
            }
        }
        let xfrm = xfrm_of(doc, shape);
        let own = xfrm.and_then(|x| frame_of(doc, x, "off", "ext"));
        let frame = own.map(|f| space.apply(f)).or_else(|| {
            let t = ph_type.as_deref()?;
            ctx.inherited.iter().find_map(|frames| {
                frames
                    .iter()
                    .find(|(_, idx, _)| ph_idx.is_some() && *idx == ph_idx)
                    .or_else(|| {
                        frames
                            .iter()
                            .find(|(kind, _, _)| kind == t || (t == "ctrTitle" && kind == "title"))
                    })
                    .map(|f| f.2)
            })
        });
        n.context.frame_emu = frame;
        if own.is_none() && frame.is_some() {
            prop(&mut n, "frameSource", "inheritedPlaceholder");
        }
        if let Some(rot) = xfrm
            .and_then(|x| doc.attr(x, "", "rot"))
            .and_then(|r| r.parse::<f64>().ok())
            .filter(|r| *r != 0.0)
        {
            n.context.rotation_deg = Some(rot / 60000.0);
        }
        prop(&mut n, "zIndex", index as u64);
        // What the object paints behind anything drawn over it.
        let sppr = doc.child(shape, ns::P, "spPr");
        let solid = sppr.and_then(|p| doc.path(p, ns::A, &["solidFill", "srgbClr"]));
        let translucent = solid.is_some_and(|c| doc.child(c, ns::A, "alpha").is_some());
        let paint = match (local, solid, sppr) {
            ("pic", ..) => "picture",
            ("grpSp" | "cxnSp", ..) => "none",
            (_, Some(_), _) if translucent => "unresolved",
            (_, Some(c), _) => {
                if let Some(hex) = doc.attr(c, "", "val") {
                    prop(&mut n, "fill", hex.to_uppercase());
                }
                "solid"
            },
            (_, None, Some(p)) if doc.child(p, ns::A, "noFill").is_some() => "none",
            (_, None, Some(p)) if doc.children(p).any(|c| doc.local(c).ends_with("Fill")) => {
                "unresolved"
            },
            ("graphicFrame", ..) => "unresolved",
            // No fill stated: a placeholder or styled shape may inherit one.
            _ if ph.is_some() || doc.child(shape, ns::P, "style").is_some() => "unresolved",
            _ => "none",
        };
        prop(&mut n, "paint", paint);
        prop(&mut n, "depth", depth);

        if let Some(body) = body {
            text_evidence(doc, ctx, shape, body, &mut n);
        }
        if let Some(rid) = &props.link {
            n.semantics.link_target = ctx
                .rels
                .iter()
                .find(|r| &r.id == rid)
                .map(|r| r.target.clone());
        }
        if kind == NodeKind::Image {
            let rid = doc
                .descendants(shape)
                .find(|x| doc.is(*x, ns::A, "blip"))
                .and_then(|x| doc.attr(x, ns::R, "embed"));
            if let Some(rel) = rid.and_then(|rid| ctx.rels.iter().find(|r| r.id == rid)) {
                prop(
                    &mut n,
                    "media",
                    if rel.external {
                        rel.target.clone()
                    } else {
                        Package::resolve(ctx.part, &rel.target)
                    },
                );
            }
        }
        if let Some(tbl) = table {
            let tblpr = doc.child(tbl, ns::A, "tblPr");
            let first_row = tblpr
                .map(|t| truthy(doc.attr(t, "", "firstRow"), false))
                .unwrap_or(false);
            n.semantics.header_row = Some(first_row);
            let rows: Vec<ElemId> = doc
                .children(tbl)
                .filter(|c| doc.is(*c, ns::A, "tr"))
                .collect();
            let mut merged = false;
            let mut cols = 0usize;
            let mut cells_text = Vec::new();
            for row in &rows {
                let cells: Vec<ElemId> = doc
                    .children(*row)
                    .filter(|c| doc.is(*c, ns::A, "tc"))
                    .collect();
                cols = cols.max(cells.len());
                for cell in cells {
                    merged |= ["gridSpan", "rowSpan", "hMerge", "vMerge"]
                        .iter()
                        .any(|a| doc.attr(cell, "", a).is_some());
                    if let Some(body) = doc.child(cell, ns::A, "txBody") {
                        cells_text.push(drawingml_text(doc, body));
                    }
                }
            }
            prop(&mut n, "rows", rows.len() as u64);
            prop(&mut n, "columns", cols as u64);
            prop(&mut n, "hasMergedCells", merged);
            set_text(&mut n, &cells_text.join(" | "));
        }
        n.capabilities = vec![can("set_alt_text")];
        if table.is_some() {
            // A table is content by definition; the patcher refuses to hide one.
            n.capabilities.push(cannot(
                "set_decorative",
                "a table carries content and cannot be marked decorative",
            ));
            n.capabilities.push(can("set_table_header_row"));
        } else {
            n.capabilities.push(can("set_decorative"));
        }
        if let Some(body) = body {
            let fields = doc.descendants(body).any(|e| doc.is(e, ns::A, "fld"));
            n.capabilities.push(if fields {
                cannot("set_text", "the text contains a field such as a slide number or date")
            } else if doc
                .descendants(body)
                .filter(|e| doc.is(*e, ns::A, "t"))
                .count()
                == 0
                && !text.is_empty()
            {
                cannot("set_text", "the shape has no text run to edit")
            } else {
                can("set_text")
            });
        }
        if depth > 0 {
            prop(&mut n, "inGroup", true);
        }
        let is_title = n.semantics.role.as_deref() == Some("slideTitle");
        let node_id = b.push(n, Some(parent));
        if is_title {
            titles.push((node_id.clone(), text.clone()));
        }
        if depth == 0 {
            order.push(node_id.clone());
        }
        if local == "grpSp" {
            let inner = match xfrm.and_then(|x| {
                Some((frame_of(doc, x, "off", "ext")?, frame_of(doc, x, "chOff", "chExt")?))
            }) {
                Some((off_ext, child)) => space.for_group(off_ext, child),
                None => space,
            };
            shapes(b, doc, ctx, shape, &node_id, &my_path, inner, titles, order, depth + 1);
        }
    }
}

fn text_evidence(doc: &XmlDoc, ctx: &SlideCtx, shape: ElemId, body: ElemId, n: &mut Node) {
    let sppr = doc.child(shape, ns::P, "spPr");
    // One opaque colour is the only fill of the shape's own that is resolved.
    let shape_fill = sppr
        .and_then(|p| doc.path(p, ns::A, &["solidFill", "srgbClr"]))
        .filter(|c| doc.child(*c, ns::A, "alpha").is_none())
        .and_then(|c| doc.attr(c, "", "val"))
        .map(|v| v.to_uppercase());
    let no_fill = sppr.is_some_and(|p| doc.child(p, ns::A, "noFill").is_some());
    // Any other fill the shape states (a gradient, a pattern, a picture, a
    // theme or translucent colour) is what lies behind its text, and is not
    // resolved: the slide beneath it must not be taken for the background.
    let fill_unresolved = shape_fill.is_none()
        && !no_fill
        && sppr.is_some_and(|p| doc.children(p).any(|c| doc.local(c).ends_with("Fill")));
    let mut langs: Vec<String> = Vec::new();
    let mut groups: Vec<(Value, u32)> = Vec::new();
    let mut links: Vec<Value> = Vec::new();
    let mut max_size = 0u32;
    for run in doc.descendants(body).filter(|e| doc.is(*e, ns::A, "r")) {
        let text = doc
            .child(run, ns::A, "t")
            .map(|t| doc.text(t))
            .unwrap_or_default();
        let chars = text.encode_utf16().count() as u32;
        let rpr = doc.child(run, ns::A, "rPr");
        if let Some(lang) = rpr.and_then(|r| doc.attr(r, "", "lang")) {
            if !langs.contains(&lang) {
                langs.push(lang);
            }
        }
        if let Some(link) = rpr.and_then(|r| doc.child(r, ns::A, "hlinkClick")) {
            let target = doc.attr(link, ns::R, "id").and_then(|rid| {
                ctx.rels
                    .iter()
                    .find(|r| r.id == rid)
                    .map(|r| r.target.clone())
            });
            links.push(
                json!({"text": text, "target": target, "tooltip": doc.attr(link, "", "tooltip")}),
            );
        }
        if chars == 0 || text.trim().is_empty() {
            continue;
        }
        let color = rpr
            .and_then(|r| doc.path(r, ns::A, &["solidFill", "srgbClr"]))
            .and_then(|c| doc.attr(c, "", "val"))
            .map(|v| v.to_uppercase());
        let size = rpr
            .and_then(|r| doc.attr(r, "", "sz"))
            .and_then(|s| s.parse::<u32>().ok());
        max_size = max_size.max(size.unwrap_or(0));
        let (background, background_source) = match (&shape_fill, fill_unresolved, &ctx.background)
        {
            (Some(fill), ..) => (Some(fill.clone()), "shapeFill"),
            (None, true, _) => (None, "shapeFillUnresolved"),
            (None, false, Some(bg)) => (Some(bg.clone()), "slideBackground"),
            _ => (None, "inherited"),
        };
        let key = json!({
            "color": color, "colorSource": if color.is_some() { "stated" } else { "inherited" },
            "background": background, "backgroundSource": background_source,
            "sizePt": size.map(|s| f64::from(s) / 100.0),
            "bold": rpr.map(|r| truthy(doc.attr(r, "", "b"), false)).unwrap_or(false),
        });
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1 += chars,
            None => groups.push((key, chars)),
        }
    }
    if !groups.is_empty() {
        groups.sort_by(|a, b| b.1.cmp(&a.1));
        let list: Vec<Value> = groups
            .into_iter()
            .take(8)
            .map(|(mut k, chars)| {
                k["chars"] = json!(chars);
                k
            })
            .collect();
        prop(n, "textStyles", list);
    }
    if max_size > 0 {
        prop(n, "fontSizePt", f64::from(max_size) / 100.0);
    }
    if !links.is_empty() {
        prop(n, "links", links);
    }
    match langs.len() {
        0 => {},
        1 => n.semantics.lang = langs.pop(),
        _ => prop(n, "languages", langs),
    }
}
