// SPDX-License-Identifier: MIT OR Apache-2.0
//! An OOXML package held as its ZIP entries, in their original order and with
//! their original uncompressed bytes.
//!
//! Nothing is parsed on the way in and nothing is re-serialised on the way
//! out: content types, relationship parts, binary media and parts this crate
//! does not understand are stored and written back as the bytes they were.
//! Only an entry a patch replaced differs after a save. The ZIP container is
//! rebuilt, so the file itself is not byte-identical.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use zip::CompressionMethod;
use zip::read::ZipArchive;
use zip::write::{SimpleFileOptions, ZipWriter};

use super::error::{A11yError, Code, Result};
use super::model::Format;
use super::xml::XmlDoc;

/// Most entries a package may have.
pub const MAX_ENTRIES: usize = 20_000;
/// Most bytes a package may unpack to.
pub const MAX_TOTAL_BYTES: u64 = 1 << 30;
/// Most bytes one entry may unpack to.
pub const MAX_ENTRY_BYTES: u64 = 512 << 20;

/// Bounds on what is unpacked from a file someone else made. Exceeding any
/// of them is [`Code::LimitExceeded`], decided before or while the entry is
/// inflated, never after the memory is spent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Most bytes the file itself may have.
    pub max_input_bytes: u64,
    /// Most entries.
    pub max_entries: usize,
    /// Most bytes all entries may unpack to.
    pub max_total_bytes: u64,
    /// Most bytes one entry may unpack to.
    pub max_entry_bytes: u64,
    /// Most unpacked bytes per byte of file. Office packages compress about
    /// ten to one; a file built to exhaust memory compresses a thousand to
    /// one.
    pub max_ratio: u64,
    /// The ratio is not applied below this many unpacked bytes, so a small
    /// and very repetitive part is not mistaken for an attack.
    pub ratio_floor_bytes: u64,
}

impl Default for Limits {
    /// Limits for a native process.
    fn default() -> Self {
        Limits {
            max_input_bytes: 512 << 20,
            max_entries: MAX_ENTRIES,
            max_total_bytes: MAX_TOTAL_BYTES,
            max_entry_bytes: MAX_ENTRY_BYTES,
            max_ratio: 200,
            ratio_floor_bytes: 32 << 20,
        }
    }
}

impl Limits {
    /// Limits for a browser tab or an add-in task pane, where the whole
    /// package sits in one WebAssembly memory.
    pub fn browser() -> Self {
        Limits {
            max_input_bytes: 100 << 20,
            max_entries: 5_000,
            max_total_bytes: 300 << 20,
            max_entry_bytes: 150 << 20,
            max_ratio: 100,
            ratio_floor_bytes: 16 << 20,
        }
    }
}

/// Something wrong with a package as a container, whoever caused it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Problem {
    /// A part that must be XML is not well formed.
    Unreadable {
        /// The part.
        part: String,
        /// What the reader said.
        detail: String,
    },
    /// Two relationships of one part share an id.
    DuplicateId {
        /// The relationship part.
        part: String,
        /// The id.
        id: String,
    },
    /// An internal relationship points at a part that is not in the package.
    MissingTarget {
        /// The relationship part.
        part: String,
        /// The relationship id.
        id: String,
        /// The missing part.
        target: String,
    },
    /// A part has no content type.
    NoContentType {
        /// The part.
        part: String,
    },
    /// The package is not a DOCX, PPTX or XLSX document.
    Format {
        /// What the reader said.
        detail: String,
    },
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::Unreadable { part, detail } => write!(f, "{part} cannot be read: {detail}"),
            Problem::DuplicateId { part, id } => {
                write!(f, "{part} has two relationships with the id {id}")
            },
            Problem::MissingTarget { part, id, target } => {
                write!(f, "{part}: relationship {id} points at a missing part {target}")
            },
            Problem::NoContentType { part } => write!(f, "the part {part} has no content type"),
            Problem::Format { detail } => f.write_str(detail),
        }
    }
}

const NS_CT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const NS_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// One relationship of a part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rel {
    /// Relationship id, unique within its source part.
    pub id: String,
    /// Relationship type URI.
    pub rel_type: String,
    /// Target as written.
    pub target: String,
    /// Whether the target is outside the package.
    pub external: bool,
}

impl Rel {
    /// Last path segment of the type URI, the part every schema edition shares.
    pub fn kind(&self) -> &str {
        self.rel_type.rsplit('/').next().unwrap_or("")
    }
}

#[derive(Debug, Clone)]
struct Entry {
    name: String,
    data: Arc<Vec<u8>>,
}

/// A package as ordered entries. Cloning shares the entry bytes.
#[derive(Debug, Clone)]
pub struct Package {
    entries: Vec<Entry>,
    index: BTreeMap<String, usize>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 of some bytes, as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

impl Package {
    /// Read a package from the bytes of a file.
    pub fn read(bytes: &[u8]) -> Result<Self> {
        Self::read_with(bytes, &Limits::default())
    }

    /// Read a package under the given limits.
    pub fn read_with(bytes: &[u8], limits: &Limits) -> Result<Self> {
        let over = |what: String| A11yError::new(Code::LimitExceeded, what);
        if bytes.len() as u64 > limits.max_input_bytes {
            return Err(over(format!(
                "the file is {} bytes, more than the {} this reader accepts",
                bytes.len(),
                limits.max_input_bytes
            )));
        }
        // What the file may unpack to, from its own size.
        let ratio_budget = (bytes.len() as u64)
            .saturating_mul(limits.max_ratio)
            .max(limits.ratio_floor_bytes);
        let invalid = |e: &dyn std::fmt::Display| {
            A11yError::new(
                Code::InvalidPackage,
                format!("the file is not a readable ZIP package: {e}"),
            )
        };
        let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| invalid(&e))?;
        // The reader keeps one entry per name and drops the others without
        // a word. Two entries of one name are two documents in one file:
        // which is read depends on the reader, so neither is.
        if archive.has_duplicate_names() {
            return Err(A11yError::new(
                Code::InvalidPackage,
                "the package has two entries of the same name",
            ));
        }
        if archive.len() > limits.max_entries {
            return Err(over(format!(
                "the package has {} entries, more than the {} this reader accepts",
                archive.len(),
                limits.max_entries
            )));
        }
        let mut entries = Vec::with_capacity(archive.len());
        let mut index = BTreeMap::new();
        let mut total = 0u64;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i).map_err(|e| invalid(&e))?;
            if file.is_dir() {
                continue;
            }
            let name = file.name().map_err(|e| invalid(&e))?.to_string();
            if file.size() > limits.max_entry_bytes {
                return Err(over(format!("the entry {name} is too large")));
            }
            // The size an entry declares is not trusted: the read itself is
            // cut off one byte past whichever bound is nearest.
            let left = limits
                .max_entry_bytes
                .min(limits.max_total_bytes.saturating_sub(total))
                .min(ratio_budget.saturating_sub(total));
            let mut data = Vec::with_capacity(file.size().min(left).min(16 << 20) as usize);
            (&mut file)
                .take(left + 1)
                .read_to_end(&mut data)
                .map_err(|e| invalid(&e))?;
            total += data.len() as u64;
            if data.len() as u64 > limits.max_entry_bytes {
                return Err(over(format!("the entry {name} is too large")));
            }
            if total > limits.max_total_bytes {
                return Err(over("the package is too large when unpacked".to_string()));
            }
            if total > ratio_budget {
                return Err(over(format!(
                    "the package unpacks to more than {} times its size; a compression ratio like that is not an Office document",
                    limits.max_ratio
                )));
            }
            if index.insert(name.clone(), entries.len()).is_some() {
                return Err(A11yError::new(
                    Code::InvalidPackage,
                    format!("the package has two entries named {name}"),
                ));
            }
            entries.push(Entry {
                name,
                data: Arc::new(data),
            });
        }
        if !index.contains_key("[Content_Types].xml") {
            return Err(A11yError::new(
                Code::InvalidPackage,
                "the package has no [Content_Types].xml",
            ));
        }
        Ok(Package { entries, index })
    }

    /// Write the package as a ZIP file, entries in their original order.
    pub fn write(&self) -> Result<Vec<u8>> {
        let fail = |e: &dyn std::fmt::Display| {
            A11yError::new(Code::PatchInvalid, format!("the package could not be written: {e}"))
        };
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for entry in &self.entries {
            zip.start_file(entry.name.as_str(), options)
                .map_err(|e| fail(&e))?;
            zip.write_all(&entry.data).map_err(|e| fail(&e))?;
        }
        Ok(zip.finish().map_err(|e| fail(&e))?.into_inner())
    }

    /// A hash of the package content: every entry name and its uncompressed
    /// bytes, in name order. It does not depend on ZIP compression or entry
    /// order, so the same content saved twice has the same hash.
    pub fn hash(&self) -> String {
        let mut hasher = Sha256::new();
        for (name, at) in &self.index {
            let data = &self.entries[*at].data;
            hasher.update((name.len() as u64).to_le_bytes());
            hasher.update(name.as_bytes());
            hasher.update((data.len() as u64).to_le_bytes());
            hasher.update(data.as_slice());
        }
        hex(&hasher.finalize())
    }

    /// Entry names in package order. A name has no leading slash.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// Bytes of a part. `part` may be written with or without a leading slash.
    pub fn get(&self, part: &str) -> Option<&[u8]> {
        self.index
            .get(part.trim_start_matches('/'))
            .map(|i| self.entries[*i].data.as_slice())
    }

    /// Whether a part exists.
    pub fn has(&self, part: &str) -> bool {
        self.index.contains_key(part.trim_start_matches('/'))
    }

    /// Replace the bytes of an existing part.
    pub fn set(&mut self, part: &str, data: Vec<u8>) -> Result<()> {
        let at = *self
            .index
            .get(part.trim_start_matches('/'))
            .ok_or_else(|| {
                A11yError::new(Code::TargetNotFound, format!("the package has no part {part}"))
            })?;
        self.entries[at].data = Arc::new(data);
        Ok(())
    }

    /// Add a new part with its content type and, when `rel_type` is given, a
    /// relationship from `rel_source` (the package itself when empty).
    /// `[Content_Types].xml` and the relationships part are edited in place,
    /// so what they already hold is kept as written. Returns the id of the
    /// new relationship.
    pub fn add_part(
        &mut self,
        part: &str,
        data: Vec<u8>,
        content_type: &str,
        rel_source: &str,
        rel_type: Option<&str>,
    ) -> Result<Option<String>> {
        use super::xml::{XmlEdit, escape_attr};
        let part = part.trim_start_matches('/').to_string();
        if self.has(&part) {
            return Err(A11yError::new(
                Code::PatchConflict,
                format!("the package already has a part {part}"),
            ));
        }
        let types = self.xml("[Content_Types].xml")?;
        let mut edit = XmlEdit::new(&types);
        let element = edit.qualified(types.root(), NS_CT, "ct", "Override");
        edit.append_child(
            types.root(),
            &format!(
                "<{element} PartName=\"/{}\" ContentType=\"{}\"/>",
                escape_attr(&part),
                escape_attr(content_type)
            ),
        );
        let types_xml = edit.apply()?;
        let mut rid = None;
        let mut rels_update = None;
        if let Some(rel_type) = rel_type {
            let rels_name = Self::rels_name(rel_source);
            let existing = self.rels(rel_source);
            let mut n = existing.len() + 1;
            while existing.iter().any(|r| r.id == format!("rId{n}")) {
                n += 1;
            }
            let id = format!("rId{n}");
            let target = if rel_source.is_empty() {
                part.clone()
            } else {
                format!("/{part}")
            };
            let rel = format!(
                "Id=\"{id}\" Type=\"{}\" Target=\"{}\"/>",
                escape_attr(rel_type),
                escape_attr(&target)
            );
            let xml = if self.has(&rels_name) {
                let doc = self.xml(&rels_name)?;
                let mut e = XmlEdit::new(&doc);
                let element = e.qualified(doc.root(), NS_REL, "rel", "Relationship");
                e.append_child(doc.root(), &format!("<{element} {rel}"));
                (e.apply()?, false)
            } else {
                (
                    format!(
                        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"{NS_REL}\"><Relationship {rel}</Relationships>"
                    ),
                    true,
                )
            };
            rels_update = Some((rels_name, xml));
            rid = Some(id);
        }
        self.set("[Content_Types].xml", types_xml.into_bytes())?;
        if let Some((name, (xml, new))) = rels_update {
            if new {
                self.push_entry(name, xml.into_bytes());
            } else {
                self.set(&name, xml.into_bytes())?;
            }
        }
        self.push_entry(part, data);
        Ok(rid)
    }

    fn push_entry(&mut self, name: String, data: Vec<u8>) {
        self.index.insert(name.clone(), self.entries.len());
        self.entries.push(Entry {
            name,
            data: Arc::new(data),
        });
    }

    /// Remove a part added earlier. Its content type and relationship are
    /// restored by putting back the parts that named it.
    pub fn remove(&mut self, part: &str) {
        let part = part.trim_start_matches('/');
        if let Some(at) = self.index.remove(part) {
            self.entries.remove(at);
            self.index = self
                .entries
                .iter()
                .enumerate()
                .map(|(i, e)| (e.name.clone(), i))
                .collect();
        }
    }

    /// The shared bytes of a part, for keeping a copy without copying.
    pub fn share(&self, part: &str) -> Option<Arc<Vec<u8>>> {
        self.index
            .get(part.trim_start_matches('/'))
            .map(|i| self.entries[*i].data.clone())
    }

    /// Put back bytes obtained from [`Package::share`], adding the part when
    /// it is absent.
    pub fn restore(&mut self, part: &str, data: Arc<Vec<u8>>) {
        let part = part.trim_start_matches('/');
        match self.index.get(part) {
            Some(at) => self.entries[*at].data = data,
            None => {
                self.index.insert(part.to_string(), self.entries.len());
                self.entries.push(Entry {
                    name: part.to_string(),
                    data,
                });
            },
        }
    }

    /// Parse a part as XML.
    pub fn xml(&self, part: &str) -> Result<XmlDoc> {
        let bytes = self.get(part).ok_or_else(|| {
            A11yError::new(Code::TargetNotFound, format!("the package has no part {part}"))
        })?;
        XmlDoc::parse(bytes).map_err(|mut e| {
            e.message = format!("{part}: {}", e.message);
            e
        })
    }

    /// Content type of a part from `[Content_Types].xml`: an override for the
    /// part when there is one, otherwise the default for its extension.
    pub fn content_type(&self, part: &str) -> Option<String> {
        let doc = self.xml("[Content_Types].xml").ok()?;
        let name = format!("/{}", part.trim_start_matches('/'));
        let root = doc.root();
        for c in doc.children(root) {
            if doc.is(c, NS_CT, "Override")
                && doc
                    .attr(c, "", "PartName")
                    .is_some_and(|p| p.eq_ignore_ascii_case(&name))
            {
                return doc.attr(c, "", "ContentType");
            }
        }
        let ext = name.rsplit('.').next()?;
        doc.children(root)
            .find(|c| {
                doc.is(*c, NS_CT, "Default")
                    && doc
                        .attr(*c, "", "Extension")
                        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            })
            .and_then(|c| doc.attr(c, "", "ContentType"))
    }

    /// Every content type override as `(part name without slash, type)`.
    pub fn overrides(&self) -> Vec<(String, String)> {
        let Ok(doc) = self.xml("[Content_Types].xml") else {
            return Vec::new();
        };
        doc.children(doc.root())
            .filter(|c| doc.is(*c, NS_CT, "Override"))
            .filter_map(|c| {
                Some((
                    doc.attr(c, "", "PartName")?
                        .trim_start_matches('/')
                        .to_string(),
                    doc.attr(c, "", "ContentType")?,
                ))
            })
            .collect()
    }

    /// Name of the relationships part of a source part; the package's own
    /// when `part` is empty.
    pub fn rels_name(part: &str) -> String {
        let part = part.trim_start_matches('/');
        match part.rfind('/') {
            Some(slash) => format!("{}/_rels/{}.rels", &part[..slash], &part[slash + 1..]),
            None if part.is_empty() => "_rels/.rels".to_string(),
            None => format!("_rels/{part}.rels"),
        }
    }

    /// Relationships of a part; of the package itself when `part` is empty.
    pub fn rels(&self, part: &str) -> Vec<Rel> {
        let Ok(doc) = self.xml(&Self::rels_name(part)) else {
            return Vec::new();
        };
        doc.children(doc.root())
            .filter(|c| doc.is(*c, NS_REL, "Relationship"))
            .filter_map(|c| {
                Some(Rel {
                    id: doc.attr(c, "", "Id")?,
                    rel_type: doc.attr(c, "", "Type").unwrap_or_default(),
                    target: doc.attr(c, "", "Target").unwrap_or_default(),
                    external: doc
                        .attr(c, "", "TargetMode")
                        .is_some_and(|m| m.eq_ignore_ascii_case("External")),
                })
            })
            .collect()
    }

    /// Resolve an internal relationship target against its source part.
    pub fn resolve(source: &str, target: &str) -> String {
        if let Some(absolute) = target.strip_prefix('/') {
            return absolute.to_string();
        }
        let source = source.trim_start_matches('/');
        let mut segments: Vec<&str> = match source.rfind('/') {
            Some(slash) => source[..slash].split('/').collect(),
            None => Vec::new(),
        };
        for step in target.split('/') {
            match step {
                "" | "." => {},
                ".." => {
                    segments.pop();
                },
                other => segments.push(other),
            }
        }
        segments.join("/")
    }

    /// The part a relationship of `source` with this id points at.
    pub fn rel_target(&self, source: &str, id: &str) -> Option<String> {
        self.rels(source)
            .into_iter()
            .find(|r| r.id == id && !r.external)
            .map(|r| Self::resolve(source, &r.target))
    }

    /// The main part: the target of the package's officeDocument relationship.
    pub fn main_part(&self) -> Option<String> {
        self.rels("")
            .into_iter()
            .find(|r| r.kind() == "officeDocument" && !r.external)
            .map(|r| Self::resolve("", &r.target))
            .filter(|p| self.has(p))
    }

    /// The format, decided by the content type of the main part, never by a
    /// file name.
    pub fn format(&self) -> Result<Format> {
        let unsupported = || {
            A11yError::new(
                Code::UnsupportedFormat,
                "the package is not a DOCX, PPTX or XLSX document",
            )
        };
        let main = self.main_part().ok_or_else(unsupported)?;
        let ct = self.content_type(&main).unwrap_or_default();
        if ct.contains("wordprocessingml") || ct.contains("ms-word") {
            Ok(Format::Docx)
        } else if ct.contains("presentationml") || ct.contains("ms-powerpoint") {
            Ok(Format::Pptx)
        } else if ct.contains("spreadsheetml") || ct.contains("ms-excel") {
            Ok(Format::Xlsx)
        } else {
            Err(unsupported())
        }
    }

    /// Names of the entries whose bytes differ between two packages, plus
    /// those present in only one.
    pub fn changed_parts(&self, other: &Package) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (name, at) in &self.index {
            match other.index.get(name) {
                Some(o) if Arc::ptr_eq(&self.entries[*at].data, &other.entries[*o].data) => {},
                Some(o) if self.entries[*at].data == other.entries[*o].data => {},
                _ => out.push(name.clone()),
            }
        }
        out.extend(
            other
                .index
                .keys()
                .filter(|n| !self.index.contains_key(*n))
                .cloned(),
        );
        out
    }

    /// Everything wrong with the package as a container: content types and
    /// relationship parts that are not well formed, relationship ids used
    /// twice in one part, internal targets that do not exist, parts with no
    /// content type. Sorted, so two packages can be compared.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        if let Err(e) = self.xml("[Content_Types].xml") {
            out.push(Problem::Unreadable {
                part: "[Content_Types].xml".to_string(),
                detail: e.message,
            });
        }
        for name in self.names() {
            if name.ends_with(".rels") {
                let doc = match self.xml(name) {
                    Ok(doc) => doc,
                    Err(e) => {
                        out.push(Problem::Unreadable {
                            part: name.to_string(),
                            detail: e.message,
                        });
                        continue;
                    },
                };
                let mut seen = std::collections::BTreeSet::new();
                for c in doc.children(doc.root()) {
                    if let Some(id) = doc.attr(c, "", "Id") {
                        if !seen.insert(id.clone()) {
                            out.push(Problem::DuplicateId {
                                part: name.to_string(),
                                id,
                            });
                        }
                    }
                }
                let source = rels_source(name);
                for rel in self.rels(&source) {
                    if !rel.external && !rel.target.is_empty() && !rel.target.starts_with('#') {
                        let target = Self::resolve(&source, &rel.target);
                        let target = target.split('#').next().unwrap_or("");
                        if !target.is_empty()
                            && !self.has(target)
                            && !self.has(&percent_decode(target))
                        {
                            out.push(Problem::MissingTarget {
                                part: name.to_string(),
                                id: rel.id.clone(),
                                target: target.to_string(),
                            });
                        }
                    }
                }
            } else if name != "[Content_Types].xml" && self.content_type(name).is_none() {
                out.push(Problem::NoContentType {
                    part: name.to_string(),
                });
            }
        }
        if let Err(e) = self.format() {
            out.push(Problem::Format { detail: e.message });
        }
        out.sort();
        out.dedup();
        out
    }

    /// Check what a package needs for an application to open it. Fails on
    /// the first of [`Package::problems`].
    pub fn validate(&self) -> Result<()> {
        match self.problems().into_iter().next() {
            Some(problem) => Err(A11yError::new(Code::PatchInvalid, problem.to_string())),
            None => Ok(()),
        }
    }

    /// Check an edited package against the one it was made from. Damage the
    /// base already had is the file's own and does not stop a change; only a
    /// problem the edit added does.
    pub fn validate_against(&self, base: &Package) -> Result<()> {
        let before = base.problems();
        let added: Vec<String> = self
            .problems()
            .into_iter()
            .filter(|p| !before.contains(p))
            .map(|p| p.to_string())
            .collect();
        if added.is_empty() {
            Ok(())
        } else {
            Err(A11yError::new(Code::PatchInvalid, added.join("; ")))
        }
    }

    /// Whether the main part is in the strict-conformance namespaces.
    pub fn is_strict(&self) -> bool {
        self.main_part()
            .and_then(|main| self.xml(&main).ok())
            .is_some_and(|doc| doc.is_strict())
    }

    /// Whether the package carries a digital signature. Any change to a
    /// signed part invalidates the signature.
    pub fn is_signed(&self) -> bool {
        self.names().any(|n| n.starts_with("_xmlsignatures/"))
            || self
                .rels("")
                .iter()
                .any(|r| r.rel_type.ends_with("/digital-signature/origin"))
    }

    /// Whether the package holds a VBA project. It is never read or changed.
    pub fn has_macros(&self) -> bool {
        self.names().any(|n| n.ends_with("vbaProject.bin"))
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && s.is_char_boundary(i + 1) && s.is_char_boundary(i + 3)
        {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The source part a relationships part belongs to; empty for the package's own.
pub fn rels_source(rels_name: &str) -> String {
    let Some((dir, file)) = rels_name
        .rsplit_once("/_rels/")
        .or_else(|| rels_name.strip_prefix("_rels/").map(|f| ("", f)))
    else {
        return String::new();
    };
    let file = file.strip_suffix(".rels").unwrap_or(file);
    if dir.is_empty() {
        file.to_string()
    } else {
        format!("{dir}/{file}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relationship_part_names_and_targets_resolve() {
        assert_eq!(Package::rels_name(""), "_rels/.rels");
        assert_eq!(Package::rels_name("/word/document.xml"), "word/_rels/document.xml.rels");
        assert_eq!(rels_source("word/_rels/document.xml.rels"), "word/document.xml");
        assert_eq!(rels_source("_rels/.rels"), "");
        assert_eq!(
            Package::resolve("ppt/slides/slide1.xml", "../media/image1.png"),
            "ppt/media/image1.png"
        );
        assert_eq!(
            Package::resolve("ppt/slides/slide1.xml", "/ppt/media/a.png"),
            "ppt/media/a.png"
        );
        assert_eq!(Package::resolve("", "word/document.xml"), "word/document.xml");
    }
}
