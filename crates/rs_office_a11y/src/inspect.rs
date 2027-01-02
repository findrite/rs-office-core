// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a package is made of, for a person looking at it: its parts, how
//! they refer to one another, the text of a part, and exactly what differs
//! between two packages. Nothing here interprets the document; that is
//! [`crate::extract`]. Nothing here changes it.

use serde::Serialize;

use super::package::{Package, rels_source, sha256_hex};

/// One relationship of a part.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelView {
    /// Relationship id.
    pub id: String,
    /// Last segment of the type URI, for example `image`.
    pub kind: String,
    /// Type URI.
    pub rel_type: String,
    /// Target as written.
    pub target: String,
    /// Whether the target is outside the package. An external target is
    /// listed and never fetched.
    pub external: bool,
    /// The part an internal target resolves to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Whether that part is in the package.
    pub exists: bool,
}

/// One entry of a package.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartView {
    /// Entry name.
    pub name: String,
    /// Unpacked size.
    pub bytes: u64,
    /// Content type, from `[Content_Types].xml`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// `xml`, `relationships`, `media` or `binary`.
    pub kind: String,
    /// SHA-256 of the unpacked bytes.
    pub sha256: String,
    /// Relationships this part is the source of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relationships: Vec<RelView>,
}

fn kind_of(name: &str, content_type: Option<&str>) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".rels") {
        "relationships"
    } else if lower.ends_with(".xml")
        || lower.ends_with(".vml")
        || content_type.is_some_and(|c| c.ends_with("+xml"))
    {
        "xml"
    } else if lower.contains("/media/") {
        "media"
    } else {
        "binary"
    }
}

fn rel_views(package: &Package, source: &str) -> Vec<RelView> {
    package
        .rels(source)
        .into_iter()
        .map(|r| {
            let part = (!r.external && !r.target.is_empty() && !r.target.starts_with('#'))
                .then(|| Package::resolve(source, &r.target))
                .map(|p| p.split('#').next().unwrap_or("").to_string());
            RelView {
                id: r.id.clone(),
                kind: r.kind().to_string(),
                exists: part.as_deref().is_some_and(|p| package.has(p)),
                rel_type: r.rel_type,
                target: r.target,
                external: r.external,
                part,
            }
        })
        .collect()
}

/// Every entry of the package, in the order of the file, each with the
/// relationships it is the source of. The package's own relationships are
/// listed on the entry `_rels/.rels`.
pub fn parts(package: &Package) -> Vec<PartView> {
    package
        .names()
        .map(|name| {
            let data = package.get(name).unwrap_or(&[]);
            let content_type = package.content_type(name);
            let relationships = if name == "_rels/.rels" {
                rel_views(package, "")
            } else if name.ends_with(".rels") {
                Vec::new()
            } else {
                rel_views(package, name)
            };
            PartView {
                name: name.to_string(),
                bytes: data.len() as u64,
                kind: kind_of(name, content_type.as_deref()).to_string(),
                content_type,
                sha256: sha256_hex(data),
                relationships,
            }
        })
        .collect()
}

/// The text of a part, up to `max_bytes`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartText {
    /// Entry name.
    pub name: String,
    /// The text, cut at a character boundary.
    pub text: String,
    /// Size of the whole part.
    pub bytes: u64,
    /// Whether `text` is less than the whole part.
    pub truncated: bool,
}

/// The text of an XML part. `None` when there is no such part or it is not
/// UTF-8 text.
pub fn part_text(package: &Package, name: &str, max_bytes: usize) -> Option<PartText> {
    let data = package.get(name)?;
    let text = std::str::from_utf8(data).ok()?;
    let mut end = text.len().min(max_bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Some(PartText {
        name: name.to_string(),
        text: text[..end].to_string(),
        bytes: data.len() as u64,
        truncated: end < text.len(),
    })
}

/// How one part differs between two packages.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartDiff {
    /// Entry name.
    pub name: String,
    /// `added`, `removed` or `changed`.
    pub status: String,
    /// Sizes before and after.
    pub bytes_before: u64,
    /// Size after.
    pub bytes_after: u64,
    /// For a changed text part: byte offset where the two first differ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    /// The text that was there, between the common start and the common end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The text that is there now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Up to 120 bytes of unchanged text on each side, to place the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_before: Option<String>,
    /// Unchanged text after the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_after: Option<String>,
}

const CONTEXT: usize = 120;

fn floor_boundary(s: &str, mut at: usize) -> usize {
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn ceil_boundary(s: &str, mut at: usize) -> usize {
    while at < s.len() && !s.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// Every part that differs between two packages, and for text parts the
/// one span that changed: the text between the longest common start and the
/// longest common end. A patch that sets one attribute shows as that
/// attribute; relationship parts are included, so an edit that added or
/// dropped a relationship cannot hide.
pub fn diff(before: &Package, after: &Package) -> Vec<PartDiff> {
    let mut names: Vec<&str> = before.names().chain(after.names()).collect();
    names.sort_unstable();
    names.dedup();
    let mut out = Vec::new();
    for name in names {
        let (a, b) = (before.get(name), after.get(name));
        if a == b {
            continue;
        }
        let mut d = PartDiff {
            name: name.to_string(),
            status: match (a, b) {
                (None, Some(_)) => "added",
                (Some(_), None) => "removed",
                _ => "changed",
            }
            .to_string(),
            bytes_before: a.map_or(0, |x| x.len() as u64),
            bytes_after: b.map_or(0, |x| x.len() as u64),
            at: None,
            before: None,
            after: None,
            context_before: None,
            context_after: None,
        };
        if let (Some(Ok(x)), Some(Ok(y))) = (a.map(std::str::from_utf8), b.map(std::str::from_utf8))
        {
            let prefix = x.bytes().zip(y.bytes()).take_while(|(p, q)| p == q).count();
            let prefix = floor_boundary(x, prefix).min(floor_boundary(y, prefix));
            let suffix = x[prefix..]
                .bytes()
                .rev()
                .zip(y[prefix..].bytes().rev())
                .take_while(|(p, q)| p == q)
                .count();
            let (mut xe, mut ye) = (x.len() - suffix, y.len() - suffix);
            xe = ceil_boundary(x, xe);
            ye = ceil_boundary(y, ye);
            d.at = Some(prefix as u64);
            d.before = Some(x[prefix..xe].to_string());
            d.after = Some(y[prefix..ye].to_string());
            d.context_before =
                Some(x[floor_boundary(x, prefix.saturating_sub(CONTEXT))..prefix].to_string());
            d.context_after =
                Some(x[xe..ceil_boundary(x, (xe + CONTEXT).min(x.len()))].to_string());
        }
        out.push(d);
    }
    out
}

/// The source part of a relationship part, for grouping in a tree.
pub fn owner_of(rels_name: &str) -> String {
    rels_source(rels_name)
}
