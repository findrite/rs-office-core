// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reads the native structure and accessibility properties of a package into
//! a [`DocumentSnapshot`]. One extractor per format; what they share is here.

use serde_json::{Map, Value};

use super::error::Result;
use super::model::*;
use super::ns;
use super::package::{Package, sha256_hex};
use super::xml::{ElemId, XmlDoc};

pub mod docx;
pub mod pptx;
pub mod xlsx;

/// Text longer than this many characters is cut in the snapshot.
pub const TEXT_CAP: usize = 4000;

/// Read a snapshot of a package at a revision.
pub fn snapshot(package: &Package, document_id: &str, revision: u64) -> Result<DocumentSnapshot> {
    let format = package.format()?;
    let mut b = Builder::new(package);
    for problem in package.problems() {
        b.gap(
            "package-damage",
            format!("{problem}. The file arrived like this; it is reported and left as it is."),
            None,
        );
    }
    if package.is_signed() {
        b.gap(
            "digital-signature",
            "the document is digitally signed; it is checked, and never rewritten, because a change would invalidate the signature",
            None,
        );
    }
    if package.has_macros() {
        b.gap(
            "macros",
            "the document holds a VBA project; it is not read and is kept byte for byte",
            None,
        );
    }
    b.metadata = core_properties(package);
    if let Some(core) = core_part(package) {
        b.interpreted(&core);
    }
    match format {
        Format::Docx => docx::extract(package, &mut b)?,
        Format::Pptx => pptx::extract(package, &mut b)?,
        Format::Xlsx => xlsx::extract(package, &mut b)?,
    }
    Ok(b.finish(document_id, format, revision))
}

/// Accumulates nodes while an extractor walks a package.
pub struct Builder<'a> {
    package: &'a Package,
    /// Package metadata.
    pub metadata: Metadata,
    nodes: Vec<Node>,
    index: std::collections::HashMap<String, usize>,
    roots: Vec<String>,
    interpreted: std::collections::BTreeSet<String>,
    gaps: Vec<CoverageGap>,
}

impl<'a> Builder<'a> {
    fn new(package: &'a Package) -> Self {
        Builder {
            package,
            metadata: Metadata::default(),
            nodes: Vec::new(),
            index: std::collections::HashMap::new(),
            roots: Vec::new(),
            interpreted: std::collections::BTreeSet::new(),
            gaps: Vec::new(),
        }
    }

    /// Record that nodes were read from a part.
    pub fn interpreted(&mut self, part: &str) {
        self.interpreted
            .insert(part.trim_start_matches('/').to_string());
    }

    /// Record something that was not read.
    pub fn gap(&mut self, area: &str, detail: impl Into<String>, part: Option<&str>) {
        let gap = CoverageGap {
            area: area.to_string(),
            detail: detail.into(),
            part: part.map(str::to_string),
        };
        if !self.gaps.contains(&gap) {
            self.gaps.push(gap);
        }
    }

    /// Parse a part, recording a gap instead of failing when it cannot be read.
    pub fn xml(&mut self, part: &str) -> Option<XmlDoc> {
        match self.package.xml(part) {
            Ok(doc) => {
                if doc.is_strict() {
                    self.gap(
                        "strict-conformance",
                        "the part is in the strict conformance class; it is read through the transitional names of the same elements and is not rewritten",
                        Some(part),
                    );
                }
                Some(doc)
            },
            Err(e) => {
                self.gap("unreadable-part", e.message, Some(part));
                None
            },
        }
    }

    /// Add a node, as a child of `parent` when one is given and as a root
    /// otherwise. A second node with an id already used gets a numeric
    /// suffix, so ids stay unique whatever the file contains.
    pub fn push(&mut self, mut node: Node, parent: Option<&str>) -> String {
        if self.index.contains_key(&node.id) {
            let mut n = 2;
            while self.index.contains_key(&format!("{}~{n}", node.id)) {
                n += 1;
            }
            node.id = format!("{}~{n}", node.id);
        }
        let id = node.id.clone();
        match parent.and_then(|p| self.index.get(p).copied()) {
            Some(at) => {
                node.parent = Some(self.nodes[at].id.clone());
                self.nodes[at].children.push(id.clone());
            },
            None => self.roots.push(id.clone()),
        }
        self.index.insert(id.clone(), self.nodes.len());
        self.nodes.push(node);
        id
    }

    /// A node already added.
    pub fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.index.get(id).map(|i| &mut self.nodes[*i])
    }

    /// Number of nodes so far.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether no node has been added yet.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    fn finish(self, document_id: &str, format: Format, revision: u64) -> DocumentSnapshot {
        let parts = self
            .package
            .names()
            .map(|name| {
                let bytes = self.package.get(name).unwrap_or_default();
                PartInfo {
                    name: name.to_string(),
                    content_type: self.package.content_type(name),
                    bytes: bytes.len() as u64,
                    sha256: sha256_hex(bytes),
                    interpreted: self.interpreted.contains(name),
                }
            })
            .collect();
        DocumentSnapshot {
            schema_version: SCHEMA_VERSION,
            engine_version: ENGINE_VERSION.to_string(),
            document_id: document_id.to_string(),
            format,
            package_hash: self.package.hash(),
            revision,
            layout_revision: None,
            metadata: self.metadata,
            parts,
            roots: self.roots,
            nodes: self.nodes,
            coverage: self.gaps,
        }
    }
}

/// 64-bit FNV-1a, as 16 hex digits. A fingerprint detects that a target is no
/// longer what it was; it is not a security hash.
pub fn fingerprint(pieces: &[&str]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for piece in pieces {
        for b in piece.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0x1f;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// A source reference for an element.
pub fn source(
    part: &str,
    doc: &XmlDoc,
    e: ElemId,
    native: Option<(&str, &str, bool)>,
    text: &str,
) -> SourceRef {
    SourceRef {
        part: part.to_string(),
        locator: doc.locator(e),
        native_id: native.map(|n| n.1.to_string()),
        native_id_kind: native.map(|n| n.0.to_string()),
        native_id_unique: native.is_none_or(|n| n.2),
        fingerprint: fingerprint(&[doc.qname(e), native.map(|n| n.1).unwrap_or(""), text]),
    }
}

/// A node with the fields every node needs and the rest empty.
pub fn node(id: String, kind: NodeKind, source: SourceRef) -> Node {
    Node {
        id,
        kind,
        source,
        parent: None,
        children: Vec::new(),
        context: Context::default(),
        text: None,
        text_length: None,
        semantics: Semantics::default(),
        props: Map::new(),
        capabilities: Vec::new(),
    }
}

/// Store text on a node, cut to [`TEXT_CAP`] characters.
pub fn set_text(node: &mut Node, text: &str) {
    node.text_length = Some(text.encode_utf16().count() as u32);
    node.text = Some(if text.chars().count() > TEXT_CAP {
        text.chars().take(TEXT_CAP).collect()
    } else {
        text.to_string()
    });
}

/// A supported capability.
pub fn can(kind: &str) -> Capability {
    Capability {
        kind: kind.to_string(),
        supported: true,
        reason: None,
    }
}

/// An unsupported capability and why.
pub fn cannot(kind: &str, reason: &str) -> Capability {
    Capability {
        kind: kind.to_string(),
        supported: false,
        reason: Some(reason.to_string()),
    }
}

/// Insert a property.
pub fn prop(node: &mut Node, key: &str, value: impl Into<Value>) {
    node.props.insert(key.to_string(), value.into());
}

/// Read an OOXML boolean attribute value.
pub fn truthy(value: Option<String>, when_absent: bool) -> bool {
    match value.as_deref() {
        None => when_absent,
        Some("0" | "false" | "off") => false,
        Some(_) => true,
    }
}

/// The non-visual drawing properties shared by every DrawingML object:
/// `wp:docPr` in a document, `p:cNvPr` on a slide, `xdr:cNvPr` on a sheet.
#[derive(Debug, Clone, Default)]
pub struct DrawingProps {
    /// The element itself.
    pub elem: ElemId,
    /// `id` attribute.
    pub id: Option<String>,
    /// `name` attribute.
    pub name: Option<String>,
    /// `descr` attribute: the alternative text.
    pub descr: Option<String>,
    /// `title` attribute.
    pub title: Option<String>,
    /// `hidden` attribute.
    pub hidden: bool,
    /// Whether the decorative extension marks the object decorative.
    pub decorative: Option<bool>,
    /// Relationship id of a click hyperlink on the object.
    pub link: Option<String>,
}

/// Read non-visual drawing properties from a `docPr` or `cNvPr` element.
pub fn drawing_props(doc: &XmlDoc, e: ElemId) -> DrawingProps {
    let decorative = decorative_elem(doc, e).map(|d| truthy(doc.attr(d, "", "val"), true));
    DrawingProps {
        elem: e,
        id: doc.attr(e, "", "id"),
        name: doc.attr(e, "", "name"),
        descr: doc.attr(e, "", "descr"),
        title: doc.attr(e, "", "title"),
        hidden: truthy(doc.attr(e, "", "hidden"), false),
        decorative,
        link: doc
            .child(e, ns::A, "hlinkClick")
            .and_then(|h| doc.attr(h, ns::R, "id")),
    }
}

/// The `adec:decorative` element under a `docPr` or `cNvPr`, when present.
pub fn decorative_elem(doc: &XmlDoc, props: ElemId) -> Option<ElemId> {
    let list = doc.child(props, ns::A, "extLst")?;
    doc.children(list)
        .filter(|x| doc.is(*x, ns::A, "ext"))
        .find_map(|x| doc.child(x, ns::ADEC, "decorative"))
}

/// Apply drawing properties to a node's semantics.
pub fn apply_drawing(node: &mut Node, d: &DrawingProps) {
    node.semantics.alt_text = d.descr.clone().filter(|s| !s.is_empty());
    node.semantics.title = d.title.clone().filter(|s| !s.is_empty());
    node.semantics.name = d.name.clone();
    node.semantics.decorative = d.decorative;
    if d.hidden {
        node.semantics.hidden = Some(true);
    }
}

/// Text of a DrawingML text body: paragraphs joined by line breaks.
pub fn drawingml_text(doc: &XmlDoc, body: ElemId) -> String {
    let mut paragraphs = Vec::new();
    for p in doc.children(body).filter(|c| doc.is(*c, ns::A, "p")) {
        let mut text = String::new();
        for r in doc.children(p) {
            match doc.local(r) {
                "r" | "fld" => {
                    if let Some(t) = doc.child(r, ns::A, "t") {
                        text.push_str(&doc.text(t));
                    }
                },
                "br" => text.push('\n'),
                _ => {},
            }
        }
        paragraphs.push(text);
    }
    paragraphs.join("\n")
}

/// The largest coordinate or extent DrawingML allows, in EMU: the bound of
/// `ST_Coordinate`.
pub const MAX_EMU: i64 = 27_273_042_329_600;

/// A coordinate or extent in EMU. A number beyond what the format allows is
/// not a position: it is read as absent, so that no sum of two positions can
/// pass what the type holds.
pub fn emu(value: &str) -> Option<i64> {
    value
        .parse::<i64>()
        .ok()
        .filter(|v| (-MAX_EMU..=MAX_EMU).contains(v))
}

/// Read `docProps/core.xml`, through the package relationship that names it.
pub fn core_properties(package: &Package) -> Metadata {
    let mut m = Metadata::default();
    let Some(part) = core_part(package) else {
        return m;
    };
    let Ok(doc) = package.xml(&part) else {
        return m;
    };
    let root = doc.root();
    let read = |nsu: &str, local: &str| {
        doc.child(root, nsu, local)
            .map(|e| doc.text(e))
            .filter(|s| !s.trim().is_empty())
    };
    m.title = read(ns::DC, "title");
    m.language = read(ns::DC, "language");
    m.creator = read(ns::DC, "creator");
    m.subject = read(ns::DC, "subject");
    m.description = read(ns::DC, "description");
    m
}

/// Name of the core properties part, when the package has one.
pub fn core_part(package: &Package) -> Option<String> {
    package
        .rels("")
        .into_iter()
        .find(|r| r.kind() == "core-properties" && !r.external)
        .map(|r| Package::resolve("", &r.target))
        .filter(|p| package.has(p))
}

/// Colours of a theme's colour scheme by slot name (`dk1`, `lt1`, `accent1`…),
/// as six hex digits.
pub fn theme_colors(
    package: &Package,
    theme_part: &str,
) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let Ok(doc) = package.xml(theme_part) else {
        return out;
    };
    let Some(scheme) = doc.path(doc.root(), ns::A, &["themeElements", "clrScheme"]) else {
        return out;
    };
    for slot in doc.children(scheme) {
        let Some(c) = doc.children(slot).next() else {
            continue;
        };
        let hex = match doc.local(c) {
            "srgbClr" => doc.attr(c, "", "val"),
            "sysClr" => doc.attr(c, "", "lastClr"),
            _ => None,
        };
        if let Some(hex) = hex.filter(|h| h.len() == 6) {
            out.insert(doc.local(slot).to_string(), hex.to_uppercase());
        }
    }
    out
}
