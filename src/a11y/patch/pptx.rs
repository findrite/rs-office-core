// SPDX-License-Identifier: MIT OR Apache-2.0
//! PresentationML writers: table header row, reading order, shape text
//! language and constrained text edits.

use serde_json::{Value, json};

use super::*;
use crate::a11y::extract::pptx::{child_shapes, nv_props};

pub(super) fn apply(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    match op.kind.as_str() {
        "set_table_header_row" => set_table_header_row(staged, op),
        "set_reading_order" => set_reading_order(staged, op),
        "set_language" => set_shape_language(staged, op),
        "set_text" => set_text(staged, op),
        _ => Err(unsupported(op, "no PresentationML writer")),
    }
}

fn set_table_header_row(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind != NodeKind::Table {
        return Err(unsupported(op, "a header row belongs to a table"));
    }
    let header = value_bool(op, "header")?;
    let before = json!({"header": node.semantics.header_row.unwrap_or(false)});
    check_expected(op, &before)?;
    let restore = staged.edit_element(&node.source, |doc, frame, edit| {
        let tbl = doc
            .descendants(frame)
            .find(|e| doc.is(*e, ns::A, "tbl"))
            .ok_or_else(|| err(Code::TargetNotFound, "the frame holds no table"))?;
        let flag = if header { "1" } else { "0" };
        match doc.child(tbl, ns::A, "tblPr") {
            Some(tblpr) => edit.set_attr(tblpr, "", "", "firstRow", flag),
            None => {
                let name = edit.qualified(tbl, ns::A, "a", "tblPr");
                edit.prepend_child(tbl, &format!("<{name} firstRow=\"{flag}\"/>"));
            },
        }
        Ok(())
    })?;
    Ok(Applied {
        restores: vec![restore],
        changes_rendering: true,
        before,
        note: Some("the table style's header-row formatting follows this flag, so the first row can look different".to_string()),
    })
}

fn overlaps(a: [i64; 4], b: [i64; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// Reorder the top-level shapes of a slide. In PresentationML the order of
/// the shape tree is both the reading order and the stacking order, so a
/// reorder that swaps two overlapping shapes changes which one is on top.
/// Such a reorder is refused unless the request allows it.
fn set_reading_order(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind != NodeKind::Slide {
        return Err(unsupported(op, "reading order is set on a slide"));
    }
    let wanted: Vec<String> = op
        .value
        .get("order")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .ok_or_else(|| {
            err(
                Code::InvalidArgument,
                "set_reading_order needs value.order as a list of shape node ids",
            )
        })?;
    let allow = op
        .value
        .get("allowStackingChange")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let current: Vec<String> = node
        .props
        .get("readingOrder")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let before = json!({"order": current});
    check_expected(op, &before)?;
    let mut sorted_wanted = wanted.clone();
    sorted_wanted.sort();
    let mut sorted_current = current.clone();
    sorted_current.sort();
    if sorted_wanted != sorted_current {
        return Err(err(
            Code::InvalidArgument,
            "value.order must name every top-level shape of the slide exactly once",
        )
        .with_detail(json!({"expected": current})));
    }
    if wanted == current {
        return Err(err(Code::PreconditionFailed, "the slide already has this order"));
    }
    let position = |id: &str, list: &[String]| list.iter().position(|x| x == id).unwrap_or(0);
    let mut conflicts = Vec::new();
    for (i, a) in current.iter().enumerate() {
        for b in &current[i + 1..] {
            if position(a, &wanted) > position(b, &wanted) {
                let frame = |id: &str| staged.snapshot.node(id).and_then(|n| n.context.frame_emu);
                match (frame(a), frame(b)) {
                    (Some(fa), Some(fb)) if !overlaps(fa, fb) => {},
                    (Some(_), Some(_)) => conflicts.push(json!({"below": a, "above": b, "reason": "the shapes overlap"})),
                    _ => conflicts.push(json!({"below": a, "above": b, "reason": "the position of one of the shapes is not known"})),
                }
            }
        }
    }
    if !conflicts.is_empty() && !allow {
        return Err(err(
            Code::OperationBlocked,
            "the new order would change which of two overlapping shapes is drawn on top; review the slide and pass allowStackingChange to accept it",
        )
        .with_detail(json!({"conflicts": conflicts})));
    }
    let by_native: Vec<Option<String>> = current
        .iter()
        .map(|id| {
            staged.snapshot.node(id).and_then(|n| {
                n.source
                    .native_id
                    .clone()
                    .filter(|_| n.source.native_id_unique)
            })
        })
        .collect();
    let part = node.source.part.clone();
    let restore = staged
        .edit_part(&part, |doc, edit| {
            let tree = doc
                .path(doc.root(), ns::P, &["cSld", "spTree"])
                .ok_or_else(|| err(Code::TargetNotFound, "the slide has no shape tree"))?;
            let slots = child_shapes(doc, tree);
            if slots.len() != current.len() {
                return Err(err(
                    Code::TargetStale,
                    "the slide's shape tree no longer matches the snapshot",
                ));
            }
            for (i, (shape, _)) in slots.iter().enumerate() {
                if let Some(native) = &by_native[i] {
                    let id = nv_props(doc, *shape).and_then(|(cnv, _)| doc.attr(cnv, "", "id"));
                    if id.as_deref() != Some(native.as_str()) {
                        return Err(err(
                            Code::TargetStale,
                            "the slide's shape tree no longer matches the snapshot",
                        ));
                    }
                }
            }
            for (slot, id) in wanted.iter().enumerate() {
                let from = position(id, &current);
                if from != slot {
                    edit.replace(slots[slot].1, doc.outer(slots[from].1));
                }
            }
            Ok(())
        })?
        .ok_or_else(|| err(Code::PreconditionFailed, "the slide already has this order"))?;
    staged.restructured.insert(part);
    Ok(Applied {
        restores: vec![restore],
        changes_rendering: !conflicts.is_empty(),
        before,
        note: (!conflicts.is_empty())
            .then(|| format!("{} overlapping pair(s) changed stacking order", conflicts.len())),
    })
}

fn text_body(doc: &XmlDoc, shape: ElemId) -> Result<ElemId> {
    doc.child(shape, ns::P, "txBody")
        .ok_or_else(|| err(Code::OperationBlocked, "the shape has no text body"))
}

fn set_shape_language(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    let language = language_value(op)?;
    let before = json!({"language": node.semantics.lang});
    check_expected(op, &before)?;
    let restore = staged.edit_element(&node.source, |doc, shape, edit| {
        let body = text_body(doc, shape)?;
        let mut any = false;
        for e in doc.descendants(body) {
            if doc.ns(e) != ns::A {
                continue;
            }
            match doc.local(e) {
                "r" | "fld" => {
                    any = true;
                    match doc.child(e, ns::A, "rPr") {
                        Some(rpr) => edit.set_attr(rpr, "", "", "lang", &language),
                        None => {
                            let name = edit.qualified(e, ns::A, "a", "rPr");
                            edit.prepend_child(
                                e,
                                &format!("<{name} lang=\"{}\"/>", escape_attr(&language)),
                            );
                        },
                    }
                },
                "endParaRPr" => edit.set_attr(e, "", "", "lang", &language),
                _ => {},
            }
        }
        if !any {
            return Err(err(
                Code::OperationBlocked,
                "the shape has no text runs to carry a language",
            ));
        }
        Ok(())
    })?;
    Ok(Applied {
        restores: vec![restore],
        changes_rendering: false,
        before,
        note: None,
    })
}

/// The text of a body as the extractor reads it, with the `a:t` elements
/// that hold it.
fn body_pieces(doc: &XmlDoc, body: ElemId) -> (String, Vec<Piece>) {
    let mut text = String::new();
    let mut pieces = Vec::new();
    let mut first = true;
    for p in doc.children(body).filter(|c| doc.is(*c, ns::A, "p")) {
        if !first {
            text.push('\n');
        }
        first = false;
        for r in doc.children(p) {
            match doc.local(r) {
                "r" | "fld" => {
                    if let Some(t) = doc.child(r, ns::A, "t") {
                        let s = doc.text(t);
                        pieces.push(Piece {
                            elem: t,
                            start: text.encode_utf16().count(),
                            text: s.clone(),
                        });
                        text.push_str(&s);
                    }
                },
                "br" => text.push('\n'),
                _ => {},
            }
        }
    }
    (text, pieces)
}

fn set_text(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind == NodeKind::Table {
        return Err(unsupported(op, "table cells are edited in the authoring application"));
    }
    let new = value_str(op, "text")?.to_string();
    let mut old_text = String::new();
    let restore = staged.edit_element(&node.source, |doc, shape, edit| {
        let body = text_body(doc, shape)?;
        if doc.descendants(body).any(|e| doc.is(e, ns::A, "fld")) {
            return Err(err(Code::OperationBlocked, "the text contains a field"));
        }
        let (text, pieces) = body_pieces(doc, body);
        check_expected(op, &json!({"text": text}))?;
        if pieces.is_empty() {
            // An empty placeholder: one paragraph with no run yet. Give it one.
            let paragraph = doc
                .child(body, ns::A, "p")
                .filter(|_| text.is_empty() && !new.contains('\n'));
            let Some(paragraph) = paragraph else {
                return Err(err(Code::OperationBlocked, "the shape has no text run to edit"));
            };
            if new.is_empty() {
                return Ok(());
            }
            let end = doc.child(paragraph, ns::A, "endParaRPr");
            let lang = end
                .and_then(|e| doc.attr(e, "", "lang"))
                .map(|l| format!(" lang=\"{}\"", escape_attr(&l)))
                .unwrap_or_default();
            let a = edit.qualified(paragraph, ns::A, "a", "x");
            let a = a.strip_suffix('x').unwrap_or("");
            let run = format!("<{a}r><{a}rPr{lang}/><{a}t>{}</{a}t></{a}r>", escape_text(&new));
            match end {
                Some(end) => edit.insert_before(end, &run),
                None => edit.append_child(paragraph, &run),
            }
            return Ok(());
        }
        rewrite_pieces(&text, &new, &pieces, None, doc, edit)?;
        old_text = text;
        Ok(())
    })?;
    Ok(Applied {
        restores: vec![restore],
        changes_rendering: true,
        before: json!({"text": old_text}),
        note: None,
    })
}
