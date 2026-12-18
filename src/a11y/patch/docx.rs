// SPDX-License-Identifier: MIT OR Apache-2.0
//! WordprocessingML writers: heading level, table header row, table
//! description, language, hyperlink tooltip and constrained text edits.

use serde_json::{Value, json};

use super::*;
use crate::a11y::extract::docx::{Styles, inline};

/// Child order of `w:pPr` (CT_PPr), ECMA-376 Part 1 §17.3.1.26.
const PPR_ORDER: &[&str] = &[
    "pStyle",
    "keepNext",
    "keepLines",
    "pageBreakBefore",
    "framePr",
    "widowControl",
    "numPr",
    "suppressLineNumbers",
    "pBdr",
    "shd",
    "tabs",
    "suppressAutoHyphens",
    "kinsoku",
    "wordWrap",
    "overflowPunct",
    "topLinePunct",
    "autoSpaceDE",
    "autoSpaceDN",
    "bidi",
    "adjustRightInd",
    "snapToGrid",
    "spacing",
    "ind",
    "contextualSpacing",
    "mirrorIndents",
    "suppressOverlap",
    "jc",
    "textDirection",
    "textAlignment",
    "textboxTightWrap",
    "outlineLvl",
    "divId",
    "cnfStyle",
    "rPr",
    "sectPr",
    "pPrChange",
];

/// Child order of `w:rPr` (CT_RPr), ECMA-376 Part 1 §17.3.2.28.
const RPR_ORDER: &[&str] = &[
    "rStyle",
    "rFonts",
    "b",
    "bCs",
    "i",
    "iCs",
    "caps",
    "smallCaps",
    "strike",
    "dstrike",
    "outline",
    "shadow",
    "emboss",
    "imprint",
    "noProof",
    "snapToGrid",
    "vanish",
    "webHidden",
    "color",
    "spacing",
    "w",
    "kern",
    "position",
    "sz",
    "szCs",
    "highlight",
    "u",
    "effect",
    "bdr",
    "shd",
    "fitText",
    "vertAlign",
    "rtl",
    "cs",
    "em",
    "lang",
    "eastAsianLayout",
    "specVanish",
    "oMath",
    "rPrChange",
];

/// Child order of `w:tblPr` (CT_TblPr), ECMA-376 Part 1 §17.4.60.
const TBLPR_ORDER: &[&str] = &[
    "tblStyle",
    "tblpPr",
    "tblOverlap",
    "bidiVisual",
    "tblStyleRowBandSize",
    "tblStyleColBandSize",
    "tblW",
    "jc",
    "tblCellSpacing",
    "tblInd",
    "tblBorders",
    "shd",
    "tblLayout",
    "tblCellMar",
    "tblLook",
    "tblCaption",
    "tblDescription",
    "tblPrChange",
];

pub(super) fn apply(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    match op.kind.as_str() {
        "set_heading_level" => set_heading_level(staged, op),
        "set_table_header_row" => set_table_header_row(staged, op),
        "set_hyperlink_tooltip" => set_hyperlink_tooltip(staged, op),
        "set_language" => set_paragraph_language(staged, op),
        "set_text" => set_text(staged, op),
        "make_list" => make_list(staged, op),
        "set_text_color" => set_text_color(staged, op),
        _ => Err(unsupported(op, "no WordprocessingML writer")),
    }
}

/// The prefix bound to the WordprocessingML namespace at an element, with
/// its colon, declaring `w` there when none is in scope.
fn w(edit: &mut XmlEdit, at: ElemId) -> String {
    let q = edit.qualified(at, ns::W, "w", "x");
    q.strip_suffix('x').unwrap_or("").to_string()
}

/// Set `<w:{local} w:val="…"/>` inside a property container, in schema order.
fn set_val(
    doc: &XmlDoc,
    edit: &mut XmlEdit,
    container: ElemId,
    local: &str,
    order: &[&str],
    value: &str,
) {
    match doc.child(container, ns::W, local) {
        Some(e) => edit.set_attr(e, ns::W, "w", "val", value),
        None => {
            let p = w(edit, container);
            edit.insert_ordered(
                container,
                local,
                order,
                &format!("<{p}{local} {p}val=\"{}\"/>", escape_attr(value)),
            );
        },
    }
}

fn styles_of(staged: &Staged) -> Result<(Styles, String)> {
    let main = staged
        .package
        .main_part()
        .ok_or_else(|| err(Code::InvalidPackage, "the package has no main part"))?;
    Ok((Styles::read(&staged.package, &main), main))
}

fn set_heading_level(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind != NodeKind::Paragraph {
        return Err(unsupported(op, "a heading level belongs to a paragraph"));
    }
    let level = match op.value.get("level") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().filter(|l| (1..=9).contains(l)).ok_or_else(|| {
            err(Code::InvalidArgument, "value.level is 1 to 9, or null to remove the heading")
        })? as u8),
    };
    let mode = op
        .value
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("style");
    if !matches!(mode, "style" | "outline") {
        return Err(err(Code::InvalidArgument, "value.mode is 'style' or 'outline'"));
    }
    let before = json!({"level": node.semantics.level, "levelSource": node.semantics.level_source, "styleId": node.semantics.style_id});
    check_expected(op, &before)?;
    let (styles, _) = styles_of(staged)?;
    let mut restores = Vec::new();
    let mut note = None;
    let mut changes_rendering = false;

    // Which style to point the paragraph at, creating a bare one when the
    // document defines none for the level.
    let mut style_for_level: Option<String> = None;
    let mut use_outline = mode == "outline";
    if let (Some(level), false) = (level, use_outline) {
        match styles.id_by_name(&format!("heading {level}")) {
            Some(id) => {
                changes_rendering = true;
                style_for_level = Some(id.to_string());
            },
            None => match &styles.part {
                Some(part) => {
                    let mut id = format!("Heading{level}");
                    if styles.by_id.contains_key(&id) {
                        id = format!("A11yHeading{level}");
                    }
                    let base = styles.default_paragraph.clone();
                    let new_id = id.clone();
                    let restore = staged.edit_part(part, |doc, edit| {
                        let p = w(edit, doc.root());
                        let based = base.as_deref().map(|b| format!("<{p}basedOn {p}val=\"{0}\"/><{p}next {p}val=\"{0}\"/>", escape_attr(b))).unwrap_or_default();
                        edit.append_child(
                            doc.root(),
                            &format!(
                                "<{p}style {p}type=\"paragraph\" {p}styleId=\"{new_id}\"><{p}name {p}val=\"heading {level}\"/>{based}<{p}uiPriority {p}val=\"9\"/><{p}qFormat/><{p}pPr><{p}keepNext/><{p}outlineLvl {p}val=\"{}\"/></{p}pPr></{p}style>",
                                level - 1
                            ),
                        );
                        Ok(())
                    })?;
                    restores.extend(restore);
                    changes_rendering = node.semantics.style_id.is_some();
                    note = Some(format!(
                        "the document defined no 'heading {level}' style; one was added that carries the outline level and no formatting, so the paragraph keeps its look"
                    ));
                    style_for_level = Some(id);
                },
                None => {
                    use_outline = true;
                    note = Some("the document has no styles part; the level was written as an outline level on the paragraph".to_string());
                },
            },
        }
    }
    let removing_heading_style = level.is_none()
        && node
            .semantics
            .level_source
            .as_deref()
            .is_some_and(|s| s.starts_with("style"));
    if removing_heading_style {
        changes_rendering = true;
    }
    let restore = staged.edit_element(&node.source, |doc, p, edit| {
        let px = w(edit, p);
        let ppr = doc.child(p, ns::W, "pPr");
        match (level, &style_for_level, ppr) {
            (Some(_), Some(style), Some(ppr)) => {
                set_val(doc, edit, ppr, "pStyle", PPR_ORDER, style);
                if let Some(o) = doc.child(ppr, ns::W, "outlineLvl") {
                    edit.remove(o);
                }
            },
            (Some(_), Some(style), None) => edit.prepend_child(
                p,
                &format!("<{px}pPr><{px}pStyle {px}val=\"{}\"/></{px}pPr>", escape_attr(style)),
            ),
            (Some(level), None, Some(ppr)) if use_outline => {
                set_val(doc, edit, ppr, "outlineLvl", PPR_ORDER, &(level - 1).to_string())
            },
            (Some(level), None, None) if use_outline => edit.prepend_child(
                p,
                &format!("<{px}pPr><{px}outlineLvl {px}val=\"{}\"/></{px}pPr>", level - 1),
            ),
            (None, _, Some(ppr)) => {
                if let Some(o) = doc.child(ppr, ns::W, "outlineLvl") {
                    edit.remove(o);
                }
                if removing_heading_style {
                    if let Some(s) = doc.child(ppr, ns::W, "pStyle") {
                        edit.remove(s);
                    }
                }
            },
            _ => {},
        }
        Ok(())
    })?;
    restores.push(restore);
    Ok(Applied {
        restores,
        changes_rendering,
        before,
        note,
    })
}

fn set_table_header_row(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if !matches!(node.kind, NodeKind::Table | NodeKind::TableRow) {
        return Err(unsupported(op, "a header row belongs to a table or a table row"));
    }
    let header = value_bool(op, "header")?;
    let before = json!({"header": node.semantics.header_row.unwrap_or(false)});
    check_expected(op, &before)?;
    let is_table = node.kind == NodeKind::Table;
    let restore = staged.edit_element(&node.source, |doc, elem, edit| {
        let row = if is_table {
            doc.child(elem, ns::W, "tr")
                .ok_or_else(|| err(Code::OperationBlocked, "the table has no rows"))?
        } else {
            elem
        };
        let p = w(edit, row);
        let trpr = doc.child(row, ns::W, "trPr");
        let mark = trpr.and_then(|t| doc.child(t, ns::W, "tblHeader"));
        match (header, trpr, mark) {
            (true, _, Some(mark)) => edit.set_attr(mark, ns::W, "w", "val", "1"),
            (true, Some(trpr), None) => edit.append_child(trpr, &format!("<{p}tblHeader/>")),
            (true, None, _) => {
                let xml = format!("<{p}trPr><{p}tblHeader/></{p}trPr>");
                match doc.child(row, ns::W, "tblPrEx") {
                    Some(ex) => edit.insert_after(ex, &xml),
                    None => edit.prepend_child(row, &xml),
                }
            },
            (false, _, Some(mark)) => edit.remove(mark),
            (false, _, None) => {},
        }
        Ok(())
    })?;
    Ok(Applied {
        restores: vec![restore],
        changes_rendering: true,
        before,
        note: Some(
            "a header row repeats at the top of each page the table continues on".to_string(),
        ),
    })
}

pub(super) fn set_table_description(
    staged: &mut Staged,
    op: &Operation,
    node: &Node,
) -> Result<Applied> {
    let description = value_str(op, "description")?.to_string();
    let title = op
        .value
        .get("title")
        .and_then(Value::as_str)
        .map(str::to_string);
    let before = json!({"description": node.semantics.alt_text, "altText": node.semantics.alt_text, "title": node.semantics.title});
    check_expected(op, &before)?;
    let restore = staged.edit_element(&node.source, |doc, tbl, edit| {
        let tblpr = doc
            .child(tbl, ns::W, "tblPr")
            .ok_or_else(|| err(Code::OperationBlocked, "the table has no properties element"))?;
        set_val(doc, edit, tblpr, "tblDescription", TBLPR_ORDER, &description);
        if let Some(title) = &title {
            set_val(doc, edit, tblpr, "tblCaption", TBLPR_ORDER, title);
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

fn set_hyperlink_tooltip(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind != NodeKind::Hyperlink {
        return Err(unsupported(op, "a tooltip belongs to a hyperlink"));
    }
    let tooltip = value_str(op, "tooltip")?.to_string();
    let before = json!({"tooltip": node.semantics.title});
    check_expected(op, &before)?;
    let restore = staged.edit_element(&node.source, |_, link, edit| {
        if tooltip.is_empty() {
            edit.remove_attr(link, ns::W, "tooltip");
        } else {
            edit.set_attr(link, ns::W, "w", "tooltip", &tooltip);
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

fn own_runs(doc: &XmlDoc, p: ElemId) -> Vec<ElemId> {
    doc.descendants(p)
        .filter(|r| doc.is(*r, ns::W, "r"))
        .filter(|r| {
            let mut at = *r;
            loop {
                match doc.parent(at) {
                    Some(up) if up == p => return true,
                    Some(up) if doc.is(up, ns::W, "p") || doc.is(up, ns::MC, "Fallback") => {
                        return false;
                    },
                    Some(up) => at = up,
                    None => return false,
                }
            }
        })
        .collect()
}

fn set_paragraph_language(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind != NodeKind::Paragraph {
        return Err(unsupported(
            op,
            "a text language is set on a paragraph, or on the document when no target is given",
        ));
    }
    let language = language_value(op)?;
    let before = json!({"language": node.semantics.lang});
    check_expected(op, &before)?;
    let restore = staged.edit_element(&node.source, |doc, p, edit| {
        let runs = own_runs(doc, p);
        if runs.is_empty() {
            return Err(err(
                Code::OperationBlocked,
                "the paragraph has no runs to carry a language",
            ));
        }
        for r in runs {
            let px = w(edit, r);
            match doc.child(r, ns::W, "rPr") {
                Some(rpr) => set_val(doc, edit, rpr, "lang", RPR_ORDER, &language),
                None => edit.prepend_child(
                    r,
                    &format!(
                        "<{px}rPr><{px}lang {px}val=\"{}\"/></{px}rPr>",
                        escape_attr(&language)
                    ),
                ),
            }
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

/// Set the default text language in `w:docDefaults` of the styles part.
pub(super) fn set_default_language(staged: &mut Staged, op: &Operation) -> Result<Vec<Restore>> {
    let language = language_value(op)?;
    let (styles, _) = styles_of(staged)?;
    let Some(part) = styles.part else {
        return Ok(Vec::new());
    };
    let restore = staged.edit_part(&part, |doc, edit| {
        let root = doc.root();
        let p = w(edit, root);
        let lang = format!("<{p}lang {p}val=\"{}\"/>", escape_attr(&language));
        let defaults = doc.child(root, ns::W, "docDefaults");
        let rpr_default = defaults.and_then(|d| doc.child(d, ns::W, "rPrDefault"));
        let rpr = rpr_default.and_then(|d| doc.child(d, ns::W, "rPr"));
        match (defaults, rpr_default, rpr) {
            (_, _, Some(rpr)) => set_val(doc, edit, rpr, "lang", RPR_ORDER, &language),
            (_, Some(rd), None) => edit.prepend_child(rd, &format!("<{p}rPr>{lang}</{p}rPr>")),
            (Some(d), None, _) => edit.prepend_child(d, &format!("<{p}rPrDefault><{p}rPr>{lang}</{p}rPr></{p}rPrDefault>")),
            (None, ..) => edit.prepend_child(root, &format!("<{p}docDefaults><{p}rPrDefault><{p}rPr>{lang}</{p}rPr></{p}rPrDefault></{p}docDefaults>")),
        }
        Ok(())
    })?;
    Ok(restore.into_iter().collect())
}

fn set_text(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind != NodeKind::Paragraph {
        return Err(unsupported(op, "text is edited one paragraph at a time"));
    }
    let new = value_str(op, "text")?.to_string();
    let (styles, _) = styles_of(staged)?;
    let mut old_text = String::new();
    let restore = staged.edit_element(&node.source, |doc, p, edit| {
        let content = inline(doc, &styles, p);
        if content.fields
            || content.tracked
            || content.controls
            || !content.links.is_empty()
            || !content.drawings.is_empty()
            || content.special
        {
            return Err(err(
                Code::OperationBlocked,
                "the paragraph holds content other than plain text runs",
            ));
        }
        check_expected(op, &json!({"text": content.text}))?;
        let pieces: Vec<Piece> = content
            .pieces
            .iter()
            .map(|(elem, start, text)| Piece {
                elem: *elem,
                start: *start as usize,
                text: text.clone(),
            })
            .collect();
        if pieces.is_empty() {
            return Err(err(Code::OperationBlocked, "the paragraph has no text run to edit"));
        }
        rewrite_pieces(&content.text, &new, &pieces, Some((ns::XML, "xml")), doc, edit)?;
        old_text = content.text;
        Ok(())
    })?;
    Ok(Applied {
        restores: vec![restore],
        changes_rendering: true,
        before: json!({"text": old_text}),
        note: None,
    })
}

const NUMBERING_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
const NUMBERING_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
const NUMBERING_TEMPLATE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"></w:numbering>"#;

/// The most paragraphs one `make_list` takes.
const MAX_LIST_ITEMS: usize = 2000;

/// Turn paragraphs that were typed as a list into a native one.
///
/// `value.items` are paragraph node ids in document order (the target is the
/// first), `value.kind` is `bullet` or `number`. One numbering definition
/// and one instance of it are added to the numbering part, which is created
/// when the document has none, and every item is pointed at that instance
/// (`w:numPr`, ECMA-376 Part 1 §17.3.1.19). With `value.stripLabels` the
/// bullet or number typed at the start of each item is removed, so the item
/// is not marked twice; an item whose label cannot be removed from plain
/// text runs stops the operation.
fn make_list(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    use crate::a11y::check::docx::{TypedLabel, typed_list_label};

    let first = staged.target(op)?;
    let kind = op
        .value
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("bullet");
    if !matches!(kind, "bullet" | "number") {
        return Err(err(Code::InvalidArgument, "value.kind is 'bullet' or 'number'"));
    }
    let strip = op
        .value
        .get("stripLabels")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let ids: Vec<&str> = match op.value.get("items").and_then(Value::as_array) {
        Some(items) => items.iter().filter_map(Value::as_str).collect(),
        None => vec![first.id.as_str()],
    };
    if ids.is_empty() || ids.len() > MAX_LIST_ITEMS || ids[0] != first.id {
        return Err(err(
            Code::InvalidArgument,
            format!("value.items lists 1 to {MAX_LIST_ITEMS} paragraphs, the target first"),
        ));
    }
    let mut items: Vec<&Node> = Vec::with_capacity(ids.len());
    for id in &ids {
        let node = staged
            .snapshot
            .node(id)
            .ok_or_else(|| err(Code::TargetNotFound, format!("no node '{id}' in this revision")))?;
        if node.kind != NodeKind::Paragraph || node.source.part != first.source.part {
            return Err(unsupported(op, "a list is made of paragraphs of one part"));
        }
        if node.semantics.list.is_some() {
            return Err(err(
                Code::OperationBlocked,
                format!("'{id}' is already a native list item"),
            ));
        }
        if items.iter().any(|n| n.id == node.id) {
            return Err(err(Code::InvalidArgument, format!("'{id}' is listed twice")));
        }
        items.push(node);
    }
    check_expected(op, &json!({"list": first.semantics.list}))?;

    // How the list counts, from the label typed on the first item.
    let first_label = typed_list_label(first.text.as_deref().unwrap_or("")).map(|(l, _)| l);
    let (format, text, start) = match (kind, first_label) {
        ("bullet", _) => ("bullet", "\u{2022}".to_string(), 1),
        (_, Some(TypedLabel::LowerLetter { value, paren })) => {
            ("lowerLetter", if paren { "%1)" } else { "%1." }.to_string(), value)
        },
        (_, Some(TypedLabel::UpperLetter { value, paren })) => {
            ("upperLetter", if paren { "%1)" } else { "%1." }.to_string(), value)
        },
        (_, Some(TypedLabel::Decimal { value, paren })) => {
            ("decimal", if paren { "%1)" } else { "%1." }.to_string(), value)
        },
        _ => ("decimal", "%1.".to_string(), 1),
    };

    let mut restores = Vec::new();
    let main = first.source.part.clone();
    let numbering = match staged
        .package
        .rels(&main)
        .iter()
        .find(|r| r.kind() == "numbering" && !r.external)
    {
        Some(rel) => Package::resolve(&main, &rel.target),
        None => {
            let part = match main.rfind('/') {
                Some(slash) => format!("{}/numbering.xml", &main[..slash]),
                None => "numbering.xml".to_string(),
            };
            let rels_name = Package::rels_name(&main);
            let types = staged.package.share("[Content_Types].xml");
            let rels = staged.package.share(&rels_name);
            staged.package.add_part(
                &part,
                NUMBERING_TEMPLATE.as_bytes().to_vec(),
                NUMBERING_TYPE,
                &main,
                Some(NUMBERING_REL),
            )?;
            restores.push(Restore::Part {
                part: "[Content_Types].xml".to_string(),
                before: types,
                after: staged.package.share("[Content_Types].xml"),
            });
            restores.push(Restore::Part {
                part: rels_name.clone(),
                before: rels,
                after: staged.package.share(&rels_name),
            });
            restores.push(Restore::Part {
                part: part.clone(),
                before: None,
                after: staged.package.share(&part),
            });
            part
        },
    };

    // New ids above every one in use.
    let ndoc = staged.package.xml(&numbering)?;
    let max_of = |local: &str, attr: &str| {
        ndoc.children(ndoc.root())
            .filter(|c| ndoc.is(*c, ns::W, local))
            .filter_map(|c| ndoc.attr(c, ns::W, attr)?.parse::<u32>().ok())
            .max()
    };
    let abstract_id = max_of("abstractNum", "abstractNumId").map_or(0, |m| m + 1);
    let num_id = max_of("num", "numId").map_or(1, |m| m + 1);
    drop(ndoc);
    let restore = staged.edit_part(&numbering, |doc, edit| {
        let p = w(edit, doc.root());
        let definition = format!(
            "<{p}abstractNum {p}abstractNumId=\"{abstract_id}\"><{p}multiLevelType {p}val=\"singleLevel\"/><{p}lvl {p}ilvl=\"0\"><{p}start {p}val=\"{start}\"/><{p}numFmt {p}val=\"{format}\"/><{p}lvlText {p}val=\"{}\"/><{p}lvlJc {p}val=\"left\"/><{p}pPr><{p}ind {p}left=\"720\" {p}hanging=\"360\"/></{p}pPr></{p}lvl></{p}abstractNum>",
            escape_attr(&text)
        );
        let instance = format!(
            "<{p}num {p}numId=\"{num_id}\"><{p}abstractNumId {p}val=\"{abstract_id}\"/></{p}num>"
        );
        // CT_Numbering: picture bullets, then every definition, then every
        // instance, then numIdMacAtCleanup (§17.9.17).
        let children: Vec<ElemId> = doc.children(doc.root()).collect();
        let first_after_definitions = children
            .iter()
            .copied()
            .find(|c| doc.is(*c, ns::W, "num") || doc.is(*c, ns::W, "numIdMacAtCleanup"));
        match first_after_definitions {
            Some(at) => edit.insert_before(at, &definition),
            None => edit.append_child(doc.root(), &definition),
        }
        match children.iter().copied().find(|c| doc.is(*c, ns::W, "numIdMacAtCleanup")) {
            Some(at) => edit.insert_before(at, &instance),
            None => edit.append_child(doc.root(), &instance),
        }
        Ok(())
    })?;
    restores.extend(restore);

    let (styles, _) = styles_of(staged)?;
    for node in &items {
        let restore = staged.edit_element(&node.source, |doc, para, edit| {
            let px = w(edit, para);
            let num_pr = format!(
                "<{px}numPr><{px}ilvl {px}val=\"0\"/><{px}numId {px}val=\"{num_id}\"/></{px}numPr>"
            );
            match doc.child(para, ns::W, "pPr") {
                Some(ppr) => {
                    if doc.child(ppr, ns::W, "numPr").is_some() {
                        return Err(err(
                            Code::OperationBlocked,
                            format!("'{}' already carries list numbering", node.id),
                        ));
                    }
                    edit.insert_ordered(ppr, "numPr", PPR_ORDER, &num_pr);
                },
                None => edit.prepend_child(para, &format!("<{px}pPr>{num_pr}</{px}pPr>")),
            }
            if !strip {
                return Ok(());
            }
            let content = inline(doc, &styles, para);
            let Some((_, label_chars)) = typed_list_label(&content.text) else {
                return Ok(());
            };
            if content.tracked {
                return Err(err(
                    Code::OperationBlocked,
                    format!("'{}' holds tracked changes; accept or reject them before its typed label can be removed", node.id),
                ));
            }
            let label: String = content.text.chars().take(label_chars).collect();
            // A tab after the label is an element of its own, not text.
            let typed = label.trim_end_matches('\t');
            let tabs = label.len() - typed.len();
            let pieces: Vec<Piece> = content
                .pieces
                .iter()
                .map(|(elem, start, text)| Piece {
                    elem: *elem,
                    start: *start as usize,
                    text: text.clone(),
                })
                .collect();
            if typed.contains('\t') || typed.contains('\n') {
                return Err(err(
                    Code::OperationBlocked,
                    format!("the typed label of '{}' is not plain text", node.id),
                ));
            }
            // Everything after the typed part stays; only the label goes.
            let rest: String = content.text.chars().skip(typed.chars().count()).collect();
            rewrite_pieces(&content.text, &rest, &pieces, Some((ns::XML, "xml")), doc, edit)?;
            // Remove the tab that followed the label: the first `w:tab`
            // after the label's text and before any other text.
            let mut label_left = typed.chars().count();
            let mut tabs_left = tabs;
            'runs: for run in own_runs(doc, para) {
                for child in doc.children(run) {
                    if tabs_left == 0 {
                        break 'runs;
                    }
                    if doc.is(child, ns::W, "t") {
                        let len = doc.text(child).chars().count();
                        if len > label_left {
                            break 'runs;
                        }
                        label_left -= len;
                    } else if doc.is(child, ns::W, "tab") {
                        if label_left > 0 {
                            break 'runs;
                        }
                        edit.remove(child);
                        tabs_left -= 1;
                    }
                }
            }
            Ok(())
        })?;
        restores.push(restore);
    }
    Ok(Applied {
        restores,
        changes_rendering: true,
        before: json!({"list": null}),
        note: Some(format!(
            "{} paragraph(s) now use one native {} list; the marker and its indent are drawn by the application",
            items.len(),
            if kind == "bullet" {
                "bulleted"
            } else {
                "numbered"
            }
        )),
    })
}

/// Give the text of a paragraph a colour (`w:color`, §17.3.2.6).
///
/// `value.color` is six hex digits. With `value.from`, only the runs that
/// state that colour are changed, so other colours used in the paragraph
/// stay; when no run states it, the colour comes from the paragraph or its
/// style, and it is then written on every run that states none of its own.
/// Without `value.from` every run is changed. A theme colour reference on a
/// changed run is removed, since it would win over the value.
fn set_text_color(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind != NodeKind::Paragraph {
        return Err(unsupported(op, "a text colour is set on a paragraph's runs"));
    }
    let color = value_str(op, "color")?
        .trim()
        .trim_start_matches('#')
        .to_ascii_uppercase();
    if color.len() != 6 || !color.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(err(
            Code::InvalidArgument,
            "value.color is six hex digits, for example 1F4E79",
        ));
    }
    let from = op
        .value
        .get("from")
        .and_then(Value::as_str)
        .map(|f| f.trim().trim_start_matches('#').to_ascii_uppercase())
        .filter(|f| !f.is_empty());
    let mut changed = 0usize;
    let mut before_colors: Vec<Value> = Vec::new();
    let restore = staged.edit_element(&node.source, |doc, para, edit| {
        let runs = own_runs(doc, para);
        let stated = |run: ElemId| {
            doc.child(run, ns::W, "rPr")
                .and_then(|rpr| doc.child(rpr, ns::W, "color"))
                .and_then(|c| doc.attr(c, ns::W, "val"))
                .map(|v| v.to_ascii_uppercase())
        };
        let any_states_from = from
            .as_ref()
            .is_some_and(|f| runs.iter().any(|r| stated(*r).as_ref() == Some(f)));
        for run in runs {
            let now = stated(run);
            let take = match (&from, any_states_from) {
                (None, _) => true,
                (Some(f), true) => now.as_ref() == Some(f),
                (Some(_), false) => now.is_none(),
            };
            if !take {
                continue;
            }
            before_colors.push(json!(now));
            changed += 1;
            match doc.child(run, ns::W, "rPr") {
                Some(rpr) => {
                    set_val(doc, edit, rpr, "color", RPR_ORDER, &color);
                    if let Some(c) = doc.child(rpr, ns::W, "color") {
                        for attr in ["themeColor", "themeTint", "themeShade"] {
                            if doc.attr(c, ns::W, attr).is_some() {
                                edit.remove_attr(c, ns::W, attr);
                            }
                        }
                    }
                },
                None => {
                    let px = w(edit, run);
                    edit.prepend_child(
                        run,
                        &format!("<{px}rPr><{px}color {px}val=\"{color}\"/></{px}rPr>"),
                    );
                },
            }
        }
        if changed == 0 {
            return Err(err(
                Code::OperationBlocked,
                "no run of the paragraph uses the colour to be replaced",
            ));
        }
        Ok(())
    })?;
    Ok(Applied {
        restores: vec![restore],
        changes_rendering: true,
        before: json!({"colors": before_colors}),
        note: Some(format!("{changed} run(s) now state the colour {color}")),
    })
}
