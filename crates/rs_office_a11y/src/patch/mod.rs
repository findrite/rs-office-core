// SPDX-License-Identifier: MIT OR Apache-2.0
//! Applies typed operations to a staged package.
//!
//! An operation names a node of the snapshot of the revision it was made
//! against. The node's source reference is resolved again inside the staged
//! package; the operation then edits that one element through
//! [`XmlEdit`](super::xml::XmlEdit), which rewrites only the text it names.
//! Each applied operation records, for every element or part it changed, the
//! text before and after. Undo puts the earlier text back only when the
//! current text still equals the later one, so reversing an old change never
//! overwrites a newer change to the same target.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{Value, json};

use super::error::{A11yError, Code, Result};
use super::extract;
use super::model::*;
use super::ns;
use super::package::{Package, sha256_hex};
use super::xml::{ElemId, XmlDoc, XmlEdit, escape_attr, escape_text};

mod docx;
mod pptx;
mod xlsx;

/// Every operation kind with a native writer, by format.
pub fn supported_operations(format: Format) -> &'static [&'static str] {
    match format {
        Format::Docx => &[
            "set_alt_text",
            "set_decorative",
            "set_title",
            "set_language",
            "set_heading_level",
            "set_table_header_row",
            "set_hyperlink_tooltip",
            "set_text",
            "make_list",
            "set_text_color",
        ],
        Format::Pptx => &[
            "set_alt_text",
            "set_decorative",
            "set_title",
            "set_language",
            "set_table_header_row",
            "set_reading_order",
            "set_text",
        ],
        Format::Xlsx => &[
            "set_alt_text",
            "set_decorative",
            "set_title",
            "set_language",
            "set_hyperlink_tooltip",
            "rename_sheet",
            "set_text",
        ],
    }
}

/// How to put back what one operation changed.
#[derive(Debug, Clone)]
pub enum Restore {
    /// One element of a part.
    Element {
        /// Part name.
        part: String,
        /// Source reference of the element, valid before and after.
        source: SourceRef,
        /// Element text before the operation.
        before: String,
        /// Element text after the operation.
        after: String,
    },
    /// A whole part. `before` is absent when the operation created the part.
    Part {
        /// Part name.
        part: String,
        /// Bytes before the operation.
        before: Option<Arc<Vec<u8>>>,
        /// Bytes after the operation.
        after: Option<Arc<Vec<u8>>>,
    },
}

/// What applying one operation did.
#[derive(Debug, Clone)]
pub struct Applied {
    /// How to reverse it.
    pub restores: Vec<Restore>,
    /// Whether the document can look different afterwards.
    pub changes_rendering: bool,
    /// The values before, in the shape of the operation's `value`.
    pub before: Value,
    /// A note for the result, when the operation did something worth saying.
    pub note: Option<String>,
}

/// A package being changed by one change set.
pub struct Staged<'a> {
    /// The package under change; a clone that shares bytes with the base.
    pub package: Package,
    /// The snapshot the operations were made against.
    pub snapshot: &'a DocumentSnapshot,
    /// Parts whose element order an earlier operation of this change set
    /// altered, which makes structural locators into them unsafe.
    pub restructured: BTreeSet<String>,
}

pub(crate) fn err(code: Code, message: impl Into<String>) -> A11yError {
    A11yError::new(code, message)
}

pub(crate) fn unsupported(op: &Operation, why: impl std::fmt::Display) -> A11yError {
    err(Code::OperationUnsupported, format!("{} is not supported here: {why}", op.kind))
}

impl<'a> Staged<'a> {
    /// Start a transaction over a package.
    pub fn new(package: &Package, snapshot: &'a DocumentSnapshot) -> Self {
        Staged {
            package: package.clone(),
            snapshot,
            restructured: BTreeSet::new(),
        }
    }

    /// The node an operation targets.
    pub fn target(&self, op: &Operation) -> Result<&'a Node> {
        let id = op
            .target_id
            .as_deref()
            .ok_or_else(|| err(Code::InvalidArgument, format!("{} needs a targetId", op.kind)))?;
        let node = self.snapshot.node(id).ok_or_else(|| {
            err(
                Code::TargetNotFound,
                format!("no node '{id}' in revision {}", self.snapshot.revision),
            )
        })?;
        if let Some(cap) = node
            .capabilities
            .iter()
            .find(|c| c.kind == op.kind && !c.supported)
        {
            return Err(unsupported(
                op,
                cap.reason
                    .as_deref()
                    .unwrap_or("the target does not allow it"),
            ));
        }
        if let Some(recorded) = op.expected_fingerprint.as_deref() {
            if recorded != node.source.fingerprint {
                return Err(err(
                    Code::TargetStale,
                    format!("'{id}' is no longer the content the request was made for"),
                )
                .with_detail(json!({"expectedFingerprint": recorded, "fingerprint": node.source.fingerprint})));
            }
        }
        Ok(node)
    }

    /// Find the element a source reference names in the staged part.
    pub fn locate(&self, doc: &XmlDoc, source: &SourceRef) -> Result<ElemId> {
        let by_native =
            |nsu: &str, local: &str, attr_ns: &str, attr: &str, id: &str| -> Result<ElemId> {
                let mut hits = std::iter::once(doc.root())
                    .chain(doc.descendants(doc.root()))
                    .filter(|e| {
                        doc.is(*e, nsu, local) && doc.attr(*e, attr_ns, attr).as_deref() == Some(id)
                    });
                let first = hits.next().ok_or_else(|| {
                    err(
                        Code::TargetNotFound,
                        format!("{} has no {local} with {attr} = {id}", source.part),
                    )
                })?;
                if hits.next().is_some() {
                    return Err(err(
                        Code::TargetAmbiguous,
                        format!("{} has several {local} elements with {attr} = {id}", source.part),
                    ));
                }
                Ok(first)
            };
        if let (Some(kind), Some(id), true) = (
            source.native_id_kind.as_deref(),
            source.native_id.as_deref(),
            source.native_id_unique,
        ) {
            match kind {
                "w14:paraId" => return by_native(ns::W, "p", ns::W14, "paraId", id),
                "wp:docPr/@id" => return by_native(ns::WP, "docPr", "", "id", id),
                "xdr:cNvPr/@id" => return by_native(ns::XDR, "cNvPr", "", "id", id),
                "c/@r" => return by_native(ns::S, "c", "", "r", id),
                "p:cNvPr/@id" => {
                    let cnv = by_native(ns::P, "cNvPr", "", "id", id)?;
                    return doc
                        .parent(cnv)
                        .and_then(|nv| doc.parent(nv))
                        .ok_or_else(|| err(Code::TargetNotFound, "the shape has no container"));
                },
                _ => {},
            }
        }
        if self.restructured.contains(&source.part) {
            return Err(err(
                Code::TargetAmbiguous,
                "the target has no unique native id and an earlier operation of this change set reordered its part",
            ));
        }
        doc.resolve(&source.locator).ok_or_else(|| {
            err(
                Code::TargetNotFound,
                format!("{} has no element at {}", source.part, source.locator),
            )
        })
    }

    /// Edit inside one element of a part and record how to undo it. `scope`
    /// names the element whose text is recorded; `f` may edit it and its
    /// descendants only.
    pub fn edit_element(
        &mut self,
        source: &SourceRef,
        f: impl FnOnce(&XmlDoc, ElemId, &mut XmlEdit) -> Result<()>,
    ) -> Result<Restore> {
        let doc = self.package.xml(&source.part)?;
        let elem = self.locate(&doc, source)?;
        let before = doc.outer(elem).to_string();
        let mut edit = XmlEdit::new(&doc);
        f(&doc, elem, &mut edit)?;
        let text = edit.apply()?;
        let after_doc = XmlDoc::parse(text.as_bytes())?;
        let after_elem = self.locate(&after_doc, source)?;
        let after = after_doc.outer(after_elem).to_string();
        self.package.set(&source.part, text.into_bytes())?;
        Ok(Restore::Element {
            part: source.part.clone(),
            source: source.clone(),
            before,
            after,
        })
    }

    /// Replace a whole part and record how to undo it.
    pub fn edit_part(
        &mut self,
        part: &str,
        f: impl FnOnce(&XmlDoc, &mut XmlEdit) -> Result<()>,
    ) -> Result<Option<Restore>> {
        let doc = self.package.xml(part)?;
        let before = self.package.share(part);
        let mut edit = XmlEdit::new(&doc);
        f(&doc, &mut edit)?;
        if edit.is_empty() {
            return Ok(None);
        }
        let text = edit.apply()?;
        self.package.set(part, text.into_bytes())?;
        Ok(Some(Restore::Part {
            part: part.trim_start_matches('/').to_string(),
            before,
            after: self.package.share(part),
        }))
    }
}

/// Compare the state a requester recorded with the state found. Only the
/// keys the requester gave are compared; `null` matches an absent value.
pub(crate) fn check_expected(op: &Operation, actual: &Value) -> Result<()> {
    let Some(Value::Object(expected)) = &op.expected else {
        return Ok(());
    };
    for (key, want) in expected {
        let have = actual.get(key).cloned().unwrap_or(Value::Null);
        let same = match (want, &have) {
            (Value::Null, Value::String(s)) | (Value::String(s), Value::Null) => s.is_empty(),
            (Value::Null, Value::Bool(false)) | (Value::Bool(false), Value::Null) => true,
            (a, b) => a == b,
        };
        if !same {
            return Err(err(
                Code::PreconditionFailed,
                format!("{key} is no longer what the request expected"),
            )
            .with_detail(json!({"property": key, "expected": want, "actual": have})));
        }
    }
    Ok(())
}

pub(crate) fn value_str<'v>(op: &'v Operation, key: &str) -> Result<&'v str> {
    op.value.get(key).and_then(Value::as_str).ok_or_else(|| {
        err(Code::InvalidArgument, format!("{} needs value.{key} as a string", op.kind))
    })
}

pub(crate) fn value_bool(op: &Operation, key: &str) -> Result<bool> {
    op.value.get(key).and_then(Value::as_bool).ok_or_else(|| {
        err(Code::InvalidArgument, format!("{} needs value.{key} as true or false", op.kind))
    })
}

/// Apply one operation to the staged package.
pub fn apply(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let format = staged.snapshot.format;
    if !supported_operations(format).contains(&op.kind.as_str()) {
        let known = [Format::Docx, Format::Pptx, Format::Xlsx]
            .iter()
            .any(|f| supported_operations(*f).contains(&op.kind.as_str()));
        return Err(if known {
            unsupported(
                op,
                format!(
                    "{} files have no native representation this engine writes for it",
                    format.extension()
                ),
            )
        } else {
            err(
                Code::OperationUnsupported,
                format!("'{}' is not an operation kind this engine knows", op.kind),
            )
        });
    }
    match op.kind.as_str() {
        "set_title" => set_core_property(staged, op, ns::DC, "dc", "title", "title"),
        "set_language" if op.target_id.is_none() => set_document_language(staged, op),
        "set_alt_text" => set_alt_text(staged, op),
        "set_decorative" => set_decorative(staged, op),
        _ => match format {
            Format::Docx => docx::apply(staged, op),
            Format::Pptx => pptx::apply(staged, op),
            Format::Xlsx => xlsx::apply(staged, op),
        },
    }
}

/// The element that carries `descr`, `title` and the decorative extension
/// for a drawing node.
fn drawing_props_source(staged: &Staged, node: &Node) -> SourceRef {
    let _ = staged;
    node.source.clone()
}

fn props_elem(format: Format, doc: &XmlDoc, elem: ElemId) -> Result<ElemId> {
    if format == Format::Pptx {
        return extract::pptx::nv_props(doc, elem)
            .map(|p| p.0)
            .ok_or_else(|| err(Code::TargetNotFound, "the shape has no non-visual properties"));
    }
    Ok(elem)
}

fn is_drawing(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Image
            | NodeKind::Shape
            | NodeKind::Group
            | NodeKind::Chart
            | NodeKind::GraphicFrame
            | NodeKind::Connector
            | NodeKind::Table
    )
}

fn set_alt_text(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    let format = staged.snapshot.format;
    if format == Format::Docx && node.kind == NodeKind::Table {
        return docx::set_table_description(staged, op, node);
    }
    if !is_drawing(node.kind) || (format != Format::Pptx && node.kind == NodeKind::Table) {
        return Err(unsupported(
            op,
            "only pictures, shapes, charts, groups and tables carry alternative text",
        ));
    }
    let description = value_str(op, "description")?.to_string();
    let title = op
        .value
        .get("title")
        .and_then(Value::as_str)
        .map(str::to_string);
    let before = json!({
        "description": node.semantics.alt_text, "title": node.semantics.title, "decorative": node.semantics.decorative.unwrap_or(false),
        "altText": node.semantics.alt_text,
    });
    check_expected(op, &before)?;
    let source = drawing_props_source(staged, node);
    let was_decorative = node.semantics.decorative == Some(true);
    let restore = staged.edit_element(&source, |doc, elem, edit| {
        let props = props_elem(format, doc, elem)?;
        edit.set_attr(props, "", "", "descr", &description);
        if let Some(title) = &title {
            edit.set_attr(props, "", "", "title", title);
        }
        if was_decorative && !description.is_empty() {
            clear_decorative(doc, props, edit);
        }
        Ok(())
    })?;
    Ok(Applied {
        restores: vec![restore],
        changes_rendering: false,
        before,
        note: (was_decorative && !description.is_empty()).then(|| "the object was marked decorative; the mark was removed because it now has a description".to_string()),
    })
}

fn clear_decorative(doc: &XmlDoc, props: ElemId, edit: &mut XmlEdit) {
    let Some(mark) = extract::decorative_elem(doc, props) else {
        return;
    };
    let Some(ext) = doc.parent(mark) else { return };
    let Some(list) = doc.parent(ext) else { return };
    if doc.children(list).count() == 1 {
        edit.remove(list);
    } else {
        edit.remove(ext);
    }
}

fn set_decorative(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    let format = staged.snapshot.format;
    if !is_drawing(node.kind) || node.kind == NodeKind::Table {
        return Err(unsupported(
            op,
            "only pictures, shapes, charts and groups can be marked decorative",
        ));
    }
    let decorative = value_bool(op, "decorative")?;
    let before = json!({"decorative": node.semantics.decorative.unwrap_or(false), "description": node.semantics.alt_text, "altText": node.semantics.alt_text});
    check_expected(op, &before)?;
    let source = drawing_props_source(staged, node);
    let restore = staged.edit_element(&source, |doc, elem, edit| {
        let props = props_elem(format, doc, elem)?;
        match (decorative, extract::decorative_elem(doc, props)) {
            (true, Some(mark)) => edit.set_attr(mark, "", "", "val", "1"),
            (true, None) => {
                let a = |edit: &mut XmlEdit, local: &str| edit.qualified(props, ns::A, "a", local);
                let ext = a(edit, "ext");
                let mark = format!(
                    "<{ext} uri=\"{}\"><adec:decorative xmlns:adec=\"{}\" val=\"1\"/></{ext}>",
                    ns::ADEC_EXT_URI,
                    ns::ADEC
                );
                match doc.child(props, ns::A, "extLst") {
                    Some(list) => edit.append_child(list, &mark),
                    None => {
                        let list = a(edit, "extLst");
                        edit.append_child(props, &format!("<{list}>{mark}</{list}>"));
                    },
                }
                // Office clears the description of an object it marks decorative.
                if doc.attr(props, "", "descr").is_some_and(|d| !d.is_empty()) {
                    edit.set_attr(props, "", "", "descr", "");
                }
            },
            (false, Some(_)) => clear_decorative(doc, props, edit),
            (false, None) => {},
        }
        Ok(())
    })?;
    Ok(Applied {
        restores: vec![restore],
        changes_rendering: false,
        before,
        note: (decorative && node.semantics.alt_text.is_some()).then(|| {
            "the description was cleared, as Office does for a decorative object".to_string()
        }),
    })
}

const CORE_TEMPLATE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"></cp:coreProperties>";

/// Set one element of the core properties, creating the part when the
/// package has none.
pub(crate) fn set_core_property(
    staged: &mut Staged,
    op: &Operation,
    nsu: &str,
    prefix: &str,
    local: &str,
    key: &str,
) -> Result<Applied> {
    let value = value_str(op, key)?.to_string();
    let meta = &staged.snapshot.metadata;
    let current = match local {
        "title" => meta.title.clone(),
        "language" => meta.language.clone(),
        _ => None,
    };
    let before = json!({ key: current });
    check_expected(op, &before)?;
    let mut restores = Vec::new();
    let part = match extract::core_part(&staged.package) {
        Some(part) => part,
        None => {
            let types = staged.package.share("[Content_Types].xml");
            let rels = staged.package.share("_rels/.rels");
            staged.package.add_part(
                "docProps/core.xml",
                CORE_TEMPLATE.as_bytes().to_vec(),
                "application/vnd.openxmlformats-package.core-properties+xml",
                "",
                Some("http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties"),
            )?;
            restores.push(Restore::Part {
                part: "[Content_Types].xml".to_string(),
                before: types,
                after: staged.package.share("[Content_Types].xml"),
            });
            restores.push(Restore::Part {
                part: "_rels/.rels".to_string(),
                before: rels,
                after: staged.package.share("_rels/.rels"),
            });
            "docProps/core.xml".to_string()
        },
    };
    let created = !restores.is_empty();
    let before_bytes = if created {
        None
    } else {
        staged.package.share(&part)
    };
    let doc = staged.package.xml(&part)?;
    let mut edit = XmlEdit::new(&doc);
    match doc.child(doc.root(), nsu, local) {
        Some(e) => edit.set_text(e, &value),
        None => {
            let name = edit.qualified(doc.root(), nsu, prefix, local);
            edit.append_child(doc.root(), &format!("<{name}>{}</{name}>", escape_text(&value)));
        },
    }
    let text = edit.apply()?;
    staged.package.set(&part, text.into_bytes())?;
    restores.push(Restore::Part {
        part: part.clone(),
        before: before_bytes,
        after: staged.package.share(&part),
    });
    Ok(Applied {
        restores,
        changes_rendering: false,
        before,
        note: created.then(|| "the package had no core properties part; one was added".to_string()),
    })
}

fn valid_language(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let primary = parts.next().unwrap_or("");
    (2..=8).contains(&primary.len())
        && primary.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub(crate) fn language_value(op: &Operation) -> Result<String> {
    let tag = value_str(op, "language")?;
    if !valid_language(tag) {
        return Err(err(
            Code::InvalidArgument,
            format!("'{tag}' is not a language tag such as en-US"),
        ));
    }
    Ok(tag.to_string())
}

fn set_document_language(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    language_value(op)?;
    let mut applied = set_core_property(staged, op, ns::DC, "dc", "language", "language")?;
    if staged.snapshot.format == Format::Docx {
        let extra = docx::set_default_language(staged, op)?;
        applied.before["defaultTextLanguage"] =
            json!(staged.snapshot.metadata.default_text_language);
        applied.restores.extend(extra);
    } else {
        applied.note = Some("the package language property was set; languages stated on individual text runs are unchanged".to_string());
    }
    Ok(applied)
}

/// One editable stretch of text: the element holding it, where it starts in
/// the target's text in UTF-16 units, and its content.
pub(crate) struct Piece {
    pub elem: ElemId,
    pub start: usize,
    pub text: String,
}

/// Rewrite the text held by `pieces` from `old` to `new`, touching only the
/// pieces the difference falls in. Text before and after the difference
/// stays in the element it was in, so its formatting is kept. Characters
/// between pieces, such as paragraph separators, cannot be added or removed.
pub(crate) fn rewrite_pieces(
    old: &str,
    new: &str,
    pieces: &[Piece],
    preserve_space: Option<(&str, &str)>,
    doc: &XmlDoc,
    edit: &mut XmlEdit,
) -> Result<()> {
    let a: Vec<u16> = old.encode_utf16().collect();
    let b: Vec<u16> = new.encode_utf16().collect();
    let mut prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    // Never split a surrogate pair.
    if prefix > 0 && (0xD800..0xDC00).contains(&a[prefix - 1]) {
        prefix -= 1;
    }
    let max_suffix = a.len().min(b.len()) - prefix;
    let mut suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    if suffix > 0 && (0xDC00..0xE000).contains(&a[a.len() - suffix]) {
        suffix -= 1;
    }
    let (del_from, del_to) = (prefix, a.len() - suffix);
    let inserted = String::from_utf16_lossy(&b[prefix..b.len() - suffix]);
    if del_from == del_to && inserted.is_empty() {
        return Ok(());
    }
    let covered = |at: usize| {
        pieces
            .iter()
            .any(|p| at >= p.start && at < p.start + p.text.encode_utf16().count())
    };
    if (del_from..del_to).any(|at| !covered(at))
        || inserted.contains('\n')
        || inserted.contains('\t')
    {
        return Err(err(
            Code::OperationBlocked,
            "the edit adds or removes a paragraph break, line break or tab; only text inside existing runs can be changed",
        ));
    }
    // The piece that receives the inserted text. Text typed where two runs
    // meet takes the formatting of the run before it, as it does in Office;
    // text that replaces something goes where the replaced text began.
    let len = |p: &Piece| p.text.encode_utf16().count();
    let ends_here = || {
        pieces
            .iter()
            .rposition(|p| len(p) > 0 && p.start + len(p) == del_from)
    };
    let contains = || {
        pieces
            .iter()
            .position(|p| del_from >= p.start && del_from < p.start + len(p))
    };
    let host = if del_from == del_to {
        ends_here().or_else(contains)
    } else {
        contains().or_else(ends_here)
    };
    let host = host
        .or_else(|| pieces.iter().position(|p| p.start >= del_from))
        .ok_or_else(|| {
            err(Code::OperationBlocked, "there is no text run at the place of the edit")
        })?;
    for (index, piece) in pieces.iter().enumerate() {
        let units: Vec<u16> = piece.text.encode_utf16().collect();
        let (start, end) = (piece.start, piece.start + units.len());
        let cut_from = del_from.clamp(start, end) - start;
        let cut_to = del_to.clamp(start, end) - start;
        if cut_from == cut_to && index != host {
            continue;
        }
        let mut out = String::from_utf16_lossy(&units[..cut_from]);
        if index == host {
            out.push_str(&inserted);
        }
        out.push_str(&String::from_utf16_lossy(&units[cut_to..]));
        if out == piece.text {
            continue;
        }
        edit.set_text(piece.elem, &out);
        if let Some((nsu, prefix)) = preserve_space {
            let _ = nsu;
            if (out.starts_with(' ') || out.ends_with(' '))
                && doc.attr(piece.elem, ns::XML, "space").is_none()
            {
                edit.set_attr(piece.elem, ns::XML, prefix, "space", "preserve");
            }
        }
    }
    Ok(())
}

/// Undo or redo the restores of one ledger entry against the current package.
/// `forward` false puts the earlier text back; true puts the later text back.
/// Nothing is changed unless every restore can be made.
pub fn revert(package: &Package, restores: &[Restore], forward: bool) -> Result<Package> {
    let mut next = package.clone();
    let blocked = |part: &str| {
        err(
            Code::UndoBlocked,
            format!("{part} was changed again after this change; undo the later change first"),
        )
    };
    for restore in restores.iter().rev() {
        match restore {
            Restore::Element {
                part,
                source,
                before,
                after,
            } => {
                let (from, to) = if forward {
                    (before, after)
                } else {
                    (after, before)
                };
                let doc = next.xml(part)?;
                let staged_view = Staged {
                    package: next.clone(),
                    snapshot: &EMPTY,
                    restructured: BTreeSet::new(),
                };
                let elem = staged_view
                    .locate(&doc, source)
                    .map_err(|_| blocked(part))?;
                if doc.outer(elem) != from {
                    return Err(blocked(part));
                }
                let mut edit = XmlEdit::new(&doc);
                edit.replace(elem, to);
                next.set(part, edit.apply()?.into_bytes())?;
            },
            Restore::Part {
                part,
                before,
                after,
            } => {
                let (from, to) = if forward {
                    (before, after)
                } else {
                    (after, before)
                };
                let current = next.share(part);
                let same = match (&current, from) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    return Err(blocked(part));
                }
                match to {
                    Some(bytes) => next.restore(part, bytes.clone()),
                    None => next.remove(part),
                }
            },
        }
    }
    Ok(next)
}

static EMPTY: std::sync::LazyLock<DocumentSnapshot> =
    std::sync::LazyLock::new(|| DocumentSnapshot {
        schema_version: SCHEMA_VERSION,
        engine_version: String::new(),
        document_id: String::new(),
        format: Format::Docx,
        package_hash: String::new(),
        revision: 0,
        layout_revision: None,
        metadata: Metadata::default(),
        parts: Vec::new(),
        roots: Vec::new(),
        nodes: Vec::new(),
        coverage: Vec::new(),
    });

/// What a fresh snapshot shows for the property an operation set, and
/// whether it matches the request. `None` when the property cannot be read
/// back for this operation.
pub fn observe(op: &Operation, after: &DocumentSnapshot) -> Option<(Value, bool)> {
    let node = op.target_id.as_deref().and_then(|id| after.node(id));
    let text = |key: &str| {
        op.value
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let none_if_empty = |s: Option<String>| s.filter(|v| !v.is_empty());
    match op.kind.as_str() {
        "set_title" => {
            let seen = after.metadata.title.clone();
            Some((json!({"title": seen}), seen == none_if_empty(text("title"))))
        },
        "set_language" => match node {
            None => {
                let seen = after.metadata.language.clone();
                let text_default = after.metadata.default_text_language.clone();
                let ok = seen == text("language")
                    && (after.format != Format::Docx || text_default == text("language"));
                Some((json!({"language": seen, "defaultTextLanguage": text_default}), ok))
            },
            Some(n) => {
                Some((json!({"language": n.semantics.lang}), n.semantics.lang == text("language")))
            },
        },
        "set_alt_text" => {
            let n = node?;
            let ok = n.semantics.alt_text == none_if_empty(text("description"))
                && (text("title").is_none() || n.semantics.title == none_if_empty(text("title")));
            Some((
                json!({"description": n.semantics.alt_text, "title": n.semantics.title, "decorative": n.semantics.decorative.unwrap_or(false)}),
                ok,
            ))
        },
        "set_decorative" => {
            let n = node?;
            let seen = n.semantics.decorative.unwrap_or(false);
            Some((
                json!({"decorative": seen}),
                Some(seen) == op.value.get("decorative").and_then(Value::as_bool),
            ))
        },
        "set_text_color" => {
            let n = node?;
            let want = op
                .value
                .get("color")
                .and_then(Value::as_str)?
                .trim_start_matches('#')
                .to_ascii_uppercase();
            let from = op
                .value
                .get("from")
                .and_then(Value::as_str)
                .map(|f| f.trim_start_matches('#').to_ascii_uppercase());
            let colors: Vec<String> = n
                .props
                .get("textStyles")
                .and_then(Value::as_array)
                .map(|styles| {
                    styles
                        .iter()
                        .filter_map(|s| s["color"].as_str())
                        .map(str::to_ascii_uppercase)
                        .collect()
                })
                .unwrap_or_default();
            let ok =
                colors.contains(&want) && from.is_none_or(|f| f == want || !colors.contains(&f));
            Some((json!({"colors": colors}), ok))
        },
        "make_list" => {
            // Every item must read back as a native list item, all of one list.
            let ids: Vec<&str> = op
                .value
                .get("items")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let lists: Vec<Option<[u32; 2]>> = ids
                .iter()
                .map(|id| after.node(id).and_then(|n| n.semantics.list))
                .collect();
            let same = lists.first().copied().flatten().is_some()
                && lists
                    .iter()
                    .all(|l| l.map(|l| l[0]) == lists[0].map(|l| l[0]));
            Some((json!({"list": node?.semantics.list, "items": lists.len()}), same))
        },
        "set_heading_level" => {
            let n = node?;
            let want = op
                .value
                .get("level")
                .and_then(Value::as_u64)
                .map(|l| l as u8);
            Some((
                json!({"level": n.semantics.level, "levelSource": n.semantics.level_source, "styleId": n.semantics.style_id}),
                n.semantics.level == want,
            ))
        },
        "set_table_header_row" => {
            let n = node?;
            Some((
                json!({"header": n.semantics.header_row}),
                n.semantics.header_row == op.value.get("header").and_then(Value::as_bool),
            ))
        },
        "set_hyperlink_tooltip" => {
            let n = node?;
            Some((
                json!({"tooltip": n.semantics.title}),
                n.semantics.title == none_if_empty(text("tooltip")),
            ))
        },
        "rename_sheet" => {
            let n = node?;
            Some((json!({"name": n.semantics.name}), n.semantics.name == text("name")))
        },
        "set_text" => {
            let n = node?;
            Some((
                json!({"text": n.text}),
                n.text == text("text") || (n.text.is_none() && text("text").as_deref() == Some("")),
            ))
        },
        "set_reading_order" => {
            let n = node?;
            let seen = n.props.get("readingOrder").cloned().unwrap_or(Value::Null);
            let ok = Some(&seen) == op.value.get("order");
            Some((json!({"order": seen}), ok))
        },
        _ => None,
    }
}

/// Hash of a part, for reports.
pub fn part_hash(package: &Package, part: &str) -> Option<String> {
    package.get(part).map(sha256_hex)
}

#[allow(dead_code)]
pub(crate) fn attr_text(value: &str) -> String {
    escape_attr(value)
}
