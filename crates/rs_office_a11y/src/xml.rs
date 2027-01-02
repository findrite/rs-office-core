// SPDX-License-Identifier: MIT OR Apache-2.0
//! A lossless, namespace-aware view of one XML part, and an editor that
//! changes it by splicing the source text.
//!
//! [`XmlDoc`] indexes the elements and attributes of a part by their byte
//! positions in the original text. [`XmlEdit`] records replacements against
//! those positions, so every byte the edit does not name is written back
//! exactly as it was read: unknown elements, extension namespaces,
//! compatibility markup, attribute order, quoting and whitespace.
//!
//! Names are matched by namespace URI and local name, never by prefix.

use std::collections::BTreeMap;
use std::ops::Range;

use super::error::{A11yError, Code};

/// Nesting deeper than this is refused rather than followed. Office markup
/// nests a few dozen levels at most, tables inside tables included.
pub const MAX_DEPTH: usize = 256;

/// The transitional form of a namespace URI. A strict-conformance package
/// (ISO/IEC 29500 Strict) names the same vocabularies under
/// `http://purl.oclc.org/ooxml/<area>/<name>`, where the transitional form is
/// `http://schemas.openxmlformats.org/<area>/2006/<name>`. Every other URI
/// is returned as it is.
pub fn transitional_uri(uri: &str) -> std::borrow::Cow<'_, str> {
    match uri
        .strip_prefix(super::ns::STRICT_PREFIX)
        .and_then(|rest| rest.split_once('/'))
    {
        Some((area, name)) => {
            std::borrow::Cow::Owned(format!("http://schemas.openxmlformats.org/{area}/2006/{name}"))
        },
        None => std::borrow::Cow::Borrowed(uri),
    }
}

/// Index of an element inside an [`XmlDoc`].
pub type ElemId = u32;

const NONE: u32 = u32::MAX;

#[derive(Debug, Clone)]
struct Elem {
    name: Range<u32>,
    local_start: u32,
    ns: u32,
    attrs: Range<u32>,
    decls: Range<u32>,
    parent: u32,
    first_child: u32,
    last_child: u32,
    next: u32,
    open: Range<u32>,
    close: Range<u32>,
    self_closing: bool,
}

#[derive(Debug, Clone)]
struct Attr {
    name: Range<u32>,
    local_start: u32,
    ns: u32,
    value: Range<u32>,
    span: Range<u32>,
}

/// One parsed XML part. The source text is kept and never altered.
#[derive(Debug, Clone)]
pub struct XmlDoc {
    src: String,
    elems: Vec<Elem>,
    attrs: Vec<Attr>,
    decls: Vec<(Range<u32>, u32)>,
    uris: Vec<String>,
    root: u32,
    /// Whether a strict-conformance namespace was declared in the part.
    strict: bool,
    /// Per element, its position among the siblings that share its local
    /// name. Filled on first use, in one pass over the part.
    ordinals: std::sync::OnceLock<Vec<u32>>,
}

fn bad(message: impl Into<String>) -> A11yError {
    A11yError::new(Code::InvalidXml, message)
}

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

fn find(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from > hay.len() {
        return None;
    }
    hay[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

/// Replace the five predefined entities and numeric character references.
pub fn unescape(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        let Some(semi) = tail.find(';').filter(|s| *s <= 12) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .map(|h| u32::from_str_radix(h, 16))
                .or_else(|| entity.strip_prefix('#').map(|d| d.parse::<u32>()))
                .and_then(|n| n.ok())
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &tail[semi + 1..];
            },
            None => {
                out.push('&');
                rest = &tail[1..];
            },
        }
    }
    out.push_str(rest);
    out
}

/// Escape text for use as element content.
pub fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if is_xml_char(c) => out.push(c),
            _ => {},
        }
    }
    out
}

/// Escape text for use inside a double-quoted attribute value. Line breaks and
/// tabs are written as character references so a reader does not fold them
/// into spaces.
pub fn escape_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            c if is_xml_char(c) => out.push(c),
            _ => {},
        }
    }
    out
}

fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

impl XmlDoc {
    /// Parse a part. Fails on text that is not well formed, on a document
    /// type declaration, and on nesting deeper than the limit.
    pub fn parse(bytes: &[u8]) -> Result<Self, A11yError> {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| A11yError::new(Code::UnsupportedEncoding, "the part is not UTF-8 text"))?;
        if text.len() >= NONE as usize {
            return Err(bad("the part is larger than this reader addresses"));
        }
        Self::parse_str(text.to_string())
    }

    fn parse_str(src: String) -> Result<Self, A11yError> {
        let mut doc = XmlDoc {
            src,
            elems: Vec::new(),
            attrs: Vec::new(),
            decls: Vec::new(),
            uris: vec![
                String::new(),
                "http://www.w3.org/XML/1998/namespace".to_string(),
            ],
            root: NONE,
            strict: false,
            ordinals: std::sync::OnceLock::new(),
        };
        let src = std::mem::take(&mut doc.src);
        let b = src.as_bytes();
        let mut stack: Vec<u32> = Vec::new();
        let mut i = 0usize;
        while i < b.len() {
            if b[i] != b'<' {
                i = find(b, i, b"<").unwrap_or(b.len());
                continue;
            }
            if b[i..].starts_with(b"<?") {
                i = find(b, i, b"?>").ok_or_else(|| bad("unterminated processing instruction"))?
                    + 2;
            } else if b[i..].starts_with(b"<!--") {
                i = find(b, i + 4, b"-->").ok_or_else(|| bad("unterminated comment"))? + 3;
            } else if b[i..].starts_with(b"<![CDATA[") {
                i = find(b, i, b"]]>").ok_or_else(|| bad("unterminated CDATA section"))? + 3;
            } else if b[i..].starts_with(b"<!") {
                return Err(bad("a document type declaration is not allowed in a package part"));
            } else if b[i..].starts_with(b"</") {
                let end = find(b, i, b">").ok_or_else(|| bad("unterminated end tag"))?;
                let name = src[i + 2..end].trim_end();
                let top = stack
                    .pop()
                    .ok_or_else(|| bad("an end tag has no start tag"))?;
                let open = &doc.elems[top as usize];
                if &src[open.name.start as usize..open.name.end as usize] != name {
                    return Err(bad(format!("end tag </{name}> does not match its start tag")));
                }
                doc.elems[top as usize].close = i as u32..(end + 1) as u32;
                i = end + 1;
            } else {
                let (id, next) = doc.read_start(&src, i, stack.last().copied())?;
                if doc.elems[id as usize].self_closing {
                    let at = next as u32;
                    doc.elems[id as usize].close = at..at;
                } else {
                    if stack.len() >= MAX_DEPTH {
                        return Err(bad("elements are nested too deeply"));
                    }
                    stack.push(id);
                }
                i = next;
            }
        }
        if !stack.is_empty() {
            return Err(bad("an element is never closed"));
        }
        if doc.root == NONE {
            return Err(bad("the part has no root element"));
        }
        doc.src = src;
        Ok(doc)
    }

    fn intern(&mut self, uri: &str) -> u32 {
        // A strict URI is held as its transitional form, so every reader asks
        // for one namespace whichever conformance class the file is in. The
        // source text is untouched.
        let mapped = transitional_uri(uri);
        if matches!(mapped, std::borrow::Cow::Owned(_)) {
            self.strict = true;
        }
        let uri = mapped.as_ref();
        if let Some(pos) = self.uris.iter().position(|u| u == uri) {
            return pos as u32;
        }
        self.uris.push(uri.to_string());
        (self.uris.len() - 1) as u32
    }

    fn lookup_prefix(&self, src: &str, mut elem: u32, prefix: &str) -> Option<u32> {
        if prefix == "xml" {
            return Some(1);
        }
        while elem != NONE {
            let e = &self.elems[elem as usize];
            for (p, uri) in self.decls[e.decls.start as usize..e.decls.end as usize]
                .iter()
                .rev()
            {
                if &src[p.start as usize..p.end as usize] == prefix {
                    return Some(*uri);
                }
            }
            elem = e.parent;
        }
        None
    }

    fn read_start(
        &mut self,
        src: &str,
        start: usize,
        parent: Option<u32>,
    ) -> Result<(u32, usize), A11yError> {
        let b = src.as_bytes();
        let mut i = start + 1;
        let name_start = i;
        while i < b.len() && !is_ws(b[i]) && b[i] != b'>' && b[i] != b'/' {
            i += 1;
        }
        if i == name_start {
            return Err(bad("a start tag has no name"));
        }
        let name = name_start as u32..i as u32;
        let attr_from = self.attrs.len() as u32;
        let decl_from = self.decls.len() as u32;
        let mut raw: Vec<Attr> = Vec::new();
        let self_closing;
        loop {
            while i < b.len() && is_ws(b[i]) {
                i += 1;
            }
            if i >= b.len() {
                return Err(bad("unterminated start tag"));
            }
            if b[i] == b'>' {
                self_closing = false;
                i += 1;
                break;
            }
            if b[i] == b'/' {
                if b.get(i + 1) != Some(&b'>') {
                    return Err(bad("a stray '/' in a start tag"));
                }
                self_closing = true;
                i += 2;
                break;
            }
            let span_start = i;
            while i < b.len() && !is_ws(b[i]) && b[i] != b'=' && b[i] != b'>' && b[i] != b'/' {
                i += 1;
            }
            let an = span_start as u32..i as u32;
            while i < b.len() && is_ws(b[i]) {
                i += 1;
            }
            if b.get(i) != Some(&b'=') {
                return Err(bad("an attribute has no value"));
            }
            i += 1;
            while i < b.len() && is_ws(b[i]) {
                i += 1;
            }
            let quote = *b.get(i).ok_or_else(|| bad("unterminated attribute"))?;
            if quote != b'"' && quote != b'\'' {
                return Err(bad("an attribute value is not quoted"));
            }
            let vs = i + 1;
            let ve = find(b, vs, &[quote]).ok_or_else(|| bad("unterminated attribute value"))?;
            i = ve + 1;
            raw.push(Attr {
                name: an,
                local_start: 0,
                ns: 0,
                value: vs as u32..ve as u32,
                span: span_start as u32..i as u32,
            });
        }
        // Namespace declarations first: they apply to this element's own name
        // and to its other attributes.
        for a in &raw {
            let n = &src[a.name.start as usize..a.name.end as usize];
            let prefix = if n == "xmlns" {
                Some(a.name.end..a.name.end)
            } else {
                n.strip_prefix("xmlns:")
                    .map(|_| a.name.start + 6..a.name.end)
            };
            if let Some(prefix) = prefix {
                let uri = unescape(&src[a.value.start as usize..a.value.end as usize]);
                let id = self.intern(&uri);
                self.decls.push((prefix, id));
            }
        }
        let id = self.elems.len() as u32;
        let parent_id = parent.unwrap_or(NONE);
        self.elems.push(Elem {
            name: name.clone(),
            local_start: name.start,
            ns: 0,
            attrs: attr_from..attr_from,
            decls: decl_from..self.decls.len() as u32,
            parent: parent_id,
            first_child: NONE,
            last_child: NONE,
            next: NONE,
            open: start as u32..i as u32,
            close: 0..0,
            self_closing,
        });
        let qname = &src[name.start as usize..name.end as usize];
        let (prefix, local_start) = match qname.find(':') {
            Some(c) => (&qname[..c], name.start + c as u32 + 1),
            None => ("", name.start),
        };
        let ns = match self.lookup_prefix(src, id, prefix) {
            Some(ns) => ns,
            None if prefix.is_empty() => 0,
            None => return Err(bad(format!("the prefix '{prefix}' is not declared"))),
        };
        for mut a in raw {
            let n = &src[a.name.start as usize..a.name.end as usize];
            match n.find(':') {
                Some(c) => {
                    let p = &n[..c];
                    a.local_start = a.name.start + c as u32 + 1;
                    a.ns = if p == "xmlns" {
                        0
                    } else {
                        self.lookup_prefix(src, id, p)
                            .ok_or_else(|| bad(format!("the prefix '{p}' is not declared")))?
                    };
                },
                None => a.local_start = a.name.start,
            }
            self.attrs.push(a);
        }
        let e = &mut self.elems[id as usize];
        e.local_start = local_start;
        e.ns = ns;
        e.attrs = attr_from..self.attrs.len() as u32;
        match parent {
            Some(p) => {
                let last = self.elems[p as usize].last_child;
                if last == NONE {
                    self.elems[p as usize].first_child = id;
                } else {
                    self.elems[last as usize].next = id;
                }
                self.elems[p as usize].last_child = id;
            },
            None => {
                if self.root != NONE {
                    return Err(bad("the part has more than one root element"));
                }
                self.root = id;
            },
        }
        Ok((id, i))
    }

    /// The original text of the part.
    pub fn source(&self) -> &str {
        &self.src
    }

    /// The root element.
    pub fn root(&self) -> ElemId {
        self.root
    }

    /// Number of elements in the part.
    pub fn len(&self) -> usize {
        self.elems.len()
    }

    /// Whether the part has no elements. Always false for a parsed part.
    pub fn is_empty(&self) -> bool {
        self.elems.is_empty()
    }

    /// Local name of an element.
    pub fn local(&self, e: ElemId) -> &str {
        let el = &self.elems[e as usize];
        &self.src[el.local_start as usize..el.name.end as usize]
    }

    /// Qualified name of an element, as written.
    pub fn qname(&self, e: ElemId) -> &str {
        let el = &self.elems[e as usize];
        &self.src[el.name.start as usize..el.name.end as usize]
    }

    /// Namespace URI of an element; empty when it has none.
    pub fn ns(&self, e: ElemId) -> &str {
        &self.uris[self.elems[e as usize].ns as usize]
    }

    /// Whether an element has this namespace URI and local name.
    pub fn is(&self, e: ElemId, ns: &str, local: &str) -> bool {
        self.local(e) == local && self.ns(e) == ns
    }

    /// Parent of an element.
    pub fn parent(&self, e: ElemId) -> Option<ElemId> {
        let p = self.elems[e as usize].parent;
        (p != NONE).then_some(p)
    }

    /// Child elements in document order.
    pub fn children(&self, e: ElemId) -> Children<'_> {
        Children {
            doc: self,
            next: self.elems[e as usize].first_child,
        }
    }

    /// First child with this namespace URI and local name.
    pub fn child(&self, e: ElemId, ns: &str, local: &str) -> Option<ElemId> {
        self.children(e).find(|c| self.is(*c, ns, local))
    }

    /// Follow a path of child names in one namespace.
    pub fn path(&self, e: ElemId, ns: &str, locals: &[&str]) -> Option<ElemId> {
        locals
            .iter()
            .try_fold(e, |at, local| self.child(at, ns, local))
    }

    /// Every descendant, in document order, the element itself excluded.
    pub fn descendants(&self, e: ElemId) -> Descendants<'_> {
        let end = self.subtree_end(e);
        Descendants {
            next: e + 1,
            end,
            _doc: self,
        }
    }

    /// One past the last element of the subtree rooted at `e`. Elements are
    /// stored in document order, so a subtree is a contiguous run.
    fn subtree_end(&self, e: ElemId) -> u32 {
        let mut at = e;
        loop {
            let el = &self.elems[at as usize];
            if el.next != NONE {
                return el.next;
            }
            if el.parent == NONE {
                return self.elems.len() as u32;
            }
            at = el.parent;
        }
    }

    /// Value of an attribute by namespace URI and local name. An attribute
    /// written without a prefix has no namespace: pass an empty `ns`.
    pub fn attr(&self, e: ElemId, ns: &str, local: &str) -> Option<String> {
        self.attr_index(e, ns, local).map(|i| {
            let a = &self.attrs[i];
            unescape(&self.src[a.value.start as usize..a.value.end as usize])
        })
    }

    /// Value of an attribute in the element's own namespace or in none. OOXML
    /// writes `w:val` in WordprocessingML and a bare `val` in DrawingML; this
    /// reads either.
    pub fn attr_any(&self, e: ElemId, local: &str) -> Option<String> {
        let ns = self.ns(e).to_string();
        self.attr(e, "", local).or_else(|| self.attr(e, &ns, local))
    }

    fn attr_index(&self, e: ElemId, ns: &str, local: &str) -> Option<usize> {
        let el = &self.elems[e as usize];
        (el.attrs.start as usize..el.attrs.end as usize).find(|i| {
            let a = &self.attrs[*i];
            let name = &self.src[a.name.start as usize..a.name.end as usize];
            !name.starts_with("xmlns")
                && &self.src[a.local_start as usize..a.name.end as usize] == local
                && self.uris[a.ns as usize] == ns
        })
    }

    /// Every attribute as `(namespace URI, local name, value)`, namespace
    /// declarations excluded.
    pub fn attrs(&self, e: ElemId) -> Vec<(&str, &str, String)> {
        let el = &self.elems[e as usize];
        self.attrs[el.attrs.start as usize..el.attrs.end as usize]
            .iter()
            .filter(|a| !self.src[a.name.start as usize..a.name.end as usize].starts_with("xmlns"))
            .map(|a| {
                (
                    self.uris[a.ns as usize].as_str(),
                    &self.src[a.local_start as usize..a.name.end as usize],
                    unescape(&self.src[a.value.start as usize..a.value.end as usize]),
                )
            })
            .collect()
    }

    /// Text directly inside an element and inside every descendant, entities
    /// decoded and CDATA unwrapped.
    pub fn text(&self, e: ElemId) -> String {
        let el = &self.elems[e as usize];
        if el.self_closing {
            return String::new();
        }
        let inner = &self.src[el.open.end as usize..el.close.start as usize];
        if !inner.contains('<') {
            return unescape(inner);
        }
        let mut out = String::new();
        let b = inner.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'<' {
                if b[i..].starts_with(b"<![CDATA[") {
                    let end = find(b, i, b"]]>").unwrap_or(b.len());
                    out.push_str(&inner[i + 9..end]);
                    i = (end + 3).min(b.len());
                } else if b[i..].starts_with(b"<!--") {
                    i = find(b, i, b"-->").map(|p| p + 3).unwrap_or(b.len());
                } else {
                    i = find(b, i, b">").map(|p| p + 1).unwrap_or(b.len());
                }
            } else {
                let end = find(b, i, b"<").unwrap_or(b.len());
                out.push_str(&unescape(&inner[i..end]));
                i = end;
            }
        }
        out
    }

    /// The source text of an element, start tag to end tag.
    pub fn outer(&self, e: ElemId) -> &str {
        let r = self.outer_range(e);
        &self.src[r]
    }

    /// Byte range of an element in the source.
    pub fn outer_range(&self, e: ElemId) -> Range<usize> {
        let el = &self.elems[e as usize];
        el.open.start as usize..el.close.end.max(el.open.end) as usize
    }

    /// The prefix bound to a namespace URI at an element, if one is in scope.
    /// `Some("")` is the default namespace.
    pub fn prefix_for(&self, e: ElemId, ns: &str) -> Option<&str> {
        let mut at = e;
        loop {
            let el = &self.elems[at as usize];
            for (p, uri) in self.decls[el.decls.start as usize..el.decls.end as usize]
                .iter()
                .rev()
            {
                if self.uris[*uri as usize] == ns {
                    let prefix = &self.src[p.start as usize..p.end as usize];
                    // A nearer declaration may rebind the same prefix.
                    if self
                        .lookup_prefix(&self.src, e, prefix)
                        .map(|u| self.uris[u as usize].as_str())
                        == Some(ns)
                    {
                        return Some(prefix);
                    }
                }
            }
            if el.parent == NONE {
                return None;
            }
            at = el.parent;
        }
    }

    /// Whether the part declares a strict-conformance namespace.
    pub fn is_strict(&self) -> bool {
        self.strict
    }

    /// Position of an element among its parent's children with the same
    /// local name, counted from zero. The namespace is left out on purpose:
    /// a locator step carries the local name only, so [`XmlDoc::resolve`]
    /// must count the same siblings this does.
    pub fn ordinal(&self, e: ElemId) -> usize {
        self.ordinals.get_or_init(|| self.count_ordinals())[e as usize] as usize
    }

    /// One pass over every parent: each child gets the number of earlier
    /// siblings with its local name.
    fn count_ordinals(&self) -> Vec<u32> {
        let mut out = vec![0u32; self.elems.len()];
        let mut seen: std::collections::HashMap<&str, u32> = std::collections::HashMap::new();
        for parent in 0..self.elems.len() as u32 {
            if self.elems[parent as usize].first_child == NONE {
                continue;
            }
            seen.clear();
            for child in self.children(parent) {
                let count = seen.entry(self.local(child)).or_insert(0);
                out[child as usize] = *count;
                *count += 1;
            }
        }
        out
    }

    /// A structural locator from the root to the element, one
    /// `local[ordinal]` step per level. It identifies the element in this
    /// revision of the part only.
    pub fn locator(&self, e: ElemId) -> String {
        let mut steps = Vec::new();
        let mut at = Some(e);
        while let Some(id) = at {
            steps.push(format!("{}[{}]", self.local(id), self.ordinal(id)));
            at = self.parent(id);
        }
        steps.reverse();
        format!("/{}", steps.join("/"))
    }

    /// Resolve a locator written by [`XmlDoc::locator`].
    pub fn resolve(&self, locator: &str) -> Option<ElemId> {
        let mut steps = locator.strip_prefix('/')?.split('/');
        let (local, ordinal) = parse_step(steps.next()?)?;
        if self.local(self.root) != local || ordinal != 0 {
            return None;
        }
        let mut at = self.root;
        for step in steps {
            let (local, ordinal) = parse_step(step)?;
            at = self
                .children(at)
                .filter(|c| self.local(*c) == local)
                .nth(ordinal)?;
        }
        Some(at)
    }
}

fn parse_step(step: &str) -> Option<(&str, usize)> {
    let open = step.rfind('[')?;
    let ordinal = step[open + 1..].strip_suffix(']')?.parse().ok()?;
    Some((&step[..open], ordinal))
}

/// Iterator over the child elements of one element.
pub struct Children<'a> {
    doc: &'a XmlDoc,
    next: u32,
}

impl Iterator for Children<'_> {
    type Item = ElemId;
    fn next(&mut self) -> Option<ElemId> {
        if self.next == NONE {
            return None;
        }
        let id = self.next;
        self.next = self.doc.elems[id as usize].next;
        Some(id)
    }
}

/// Iterator over every descendant of one element.
pub struct Descendants<'a> {
    next: u32,
    end: u32,
    _doc: &'a XmlDoc,
}

impl Iterator for Descendants<'_> {
    type Item = ElemId;
    fn next(&mut self) -> Option<ElemId> {
        if self.next >= self.end {
            return None;
        }
        self.next += 1;
        Some(self.next - 1)
    }
}

/// Edits recorded against one [`XmlDoc`] and applied together.
pub struct XmlEdit<'a> {
    doc: &'a XmlDoc,
    splices: Vec<(Range<usize>, String, u32)>,
    appended: BTreeMap<ElemId, String>,
    prepended: BTreeMap<ElemId, String>,
    new_attrs: BTreeMap<ElemId, String>,
    seq: u32,
}

impl<'a> XmlEdit<'a> {
    /// Start an empty set of edits.
    pub fn new(doc: &'a XmlDoc) -> Self {
        XmlEdit {
            doc,
            splices: Vec::new(),
            appended: BTreeMap::new(),
            prepended: BTreeMap::new(),
            new_attrs: BTreeMap::new(),
            seq: 0,
        }
    }

    fn splice(&mut self, range: Range<usize>, text: String) {
        self.seq += 1;
        self.splices.push((range, text, self.seq));
    }

    /// A qualified name for `local` in `ns` usable at `e`. When the namespace
    /// has no prefix in scope, a declaration for `preferred` is added to `e`.
    pub fn qualified(&mut self, e: ElemId, ns: &str, preferred: &str, local: &str) -> String {
        if ns.is_empty() {
            return local.to_string();
        }
        match self.doc.prefix_for(e, ns) {
            Some("") => local.to_string(),
            Some(prefix) => format!("{prefix}:{local}"),
            None => {
                let decl = format!(" xmlns:{preferred}=\"{}\"", escape_attr(ns));
                let pending = self.new_attrs.entry(e).or_default();
                if !pending.contains(&decl) {
                    pending.push_str(&decl);
                }
                format!("{preferred}:{local}")
            },
        }
    }

    /// Set an attribute, replacing its value when present and adding it to
    /// the end of the start tag otherwise. An unprefixed attribute has an
    /// empty `ns`.
    pub fn set_attr(&mut self, e: ElemId, ns: &str, preferred: &str, local: &str, value: &str) {
        if let Some(i) = self.doc.attr_index(e, ns, local) {
            let a = &self.doc.attrs[i];
            let quote = self.doc.src.as_bytes()[a.value.start as usize - 1];
            let mut escaped = escape_attr(value);
            if quote == b'\'' {
                escaped = escaped.replace('\'', "&apos;");
            }
            self.splice(a.value.start as usize..a.value.end as usize, escaped);
            return;
        }
        // An attribute in a namespace needs a prefix even where that
        // namespace is the default one: unprefixed attributes have none.
        let name = if ns.is_empty() {
            local.to_string()
        } else if ns == "http://www.w3.org/XML/1998/namespace" {
            // The `xml` prefix is bound by definition and is never declared.
            format!("xml:{local}")
        } else {
            match self.doc.prefix_for(e, ns) {
                Some(p) if !p.is_empty() => format!("{p}:{local}"),
                _ => {
                    let decl = format!(" xmlns:{preferred}=\"{}\"", escape_attr(ns));
                    let pending = self.new_attrs.entry(e).or_default();
                    if !pending.contains(&decl) {
                        pending.push_str(&decl);
                    }
                    format!("{preferred}:{local}")
                },
            }
        };
        let text = format!(" {name}=\"{}\"", escape_attr(value));
        self.new_attrs.entry(e).or_default().push_str(&text);
    }

    /// Remove an attribute and the whitespace before it. Does nothing when
    /// the attribute is absent.
    pub fn remove_attr(&mut self, e: ElemId, ns: &str, local: &str) {
        if let Some(i) = self.doc.attr_index(e, ns, local) {
            let a = &self.doc.attrs[i];
            let b = self.doc.src.as_bytes();
            let mut start = a.span.start as usize;
            while start > 0 && is_ws(b[start - 1]) {
                start -= 1;
            }
            self.splice(start..a.span.end as usize, String::new());
        }
    }

    /// Add markup as the last child of an element.
    pub fn append_child(&mut self, parent: ElemId, xml: &str) {
        self.appended.entry(parent).or_default().push_str(xml);
    }

    /// Add markup as the first child of an element.
    pub fn prepend_child(&mut self, parent: ElemId, xml: &str) {
        self.prepended.entry(parent).or_default().push_str(xml);
    }

    /// Add markup immediately before an element.
    pub fn insert_before(&mut self, e: ElemId, xml: &str) {
        let at = self.doc.outer_range(e).start;
        self.splice(at..at, xml.to_string());
    }

    /// Add markup immediately after an element.
    pub fn insert_after(&mut self, e: ElemId, xml: &str) {
        let at = self.doc.outer_range(e).end;
        self.splice(at..at, xml.to_string());
    }

    /// Add a child at the place a schema sequence gives it: before the first
    /// existing child whose local name comes later in `order`. A child whose
    /// name is not in `order` is left in front of the new one.
    pub fn insert_ordered(&mut self, parent: ElemId, local: &str, order: &[&str], xml: &str) {
        let rank = order
            .iter()
            .position(|n| *n == local)
            .unwrap_or(order.len());
        let later = self.doc.children(parent).find(|c| {
            order
                .iter()
                .position(|n| *n == self.doc.local(*c))
                .is_some_and(|r| r > rank)
        });
        match later {
            Some(c) => self.insert_before(c, xml),
            None => self.append_child(parent, xml),
        }
    }

    /// Replace an element with markup.
    pub fn replace(&mut self, e: ElemId, xml: &str) {
        let r = self.doc.outer_range(e);
        self.splice(r, xml.to_string());
    }

    /// Remove an element.
    pub fn remove(&mut self, e: ElemId) {
        let r = self.doc.outer_range(e);
        self.splice(r, String::new());
    }

    /// Replace everything inside an element with text.
    pub fn set_text(&mut self, e: ElemId, text: &str) {
        self.set_inner(e, &escape_text(text));
    }

    /// Replace everything inside an element with markup.
    pub fn set_inner(&mut self, e: ElemId, xml: &str) {
        let el = &self.doc.elems[e as usize];
        if el.self_closing {
            let name = self.doc.qname(e).to_string();
            let end = el.open.end as usize;
            self.splice(end - 2..end, format!(">{xml}</{name}>"));
        } else {
            self.splice(el.open.end as usize..el.close.start as usize, xml.to_string());
        }
    }

    /// Whether any edit has been recorded.
    pub fn is_empty(&self) -> bool {
        self.splices.is_empty()
            && self.appended.is_empty()
            && self.prepended.is_empty()
            && self.new_attrs.is_empty()
    }

    /// Produce the edited text. Fails when two edits name overlapping text,
    /// and when the result is no longer well formed.
    pub fn apply(mut self) -> Result<String, A11yError> {
        let doc = self.doc;
        let mut ids: Vec<ElemId> = self.new_attrs.keys().copied().collect();
        ids.extend(self.appended.keys().copied());
        ids.extend(self.prepended.keys().copied());
        ids.sort_unstable();
        ids.dedup();
        for e in ids {
            let el = &doc.elems[e as usize];
            let attrs = self.new_attrs.remove(&e).unwrap_or_default();
            let first = self.prepended.remove(&e).unwrap_or_default();
            let last = self.appended.remove(&e).unwrap_or_default();
            let tag_end = el.open.end as usize;
            if el.self_closing {
                let slash = tag_end - 2;
                if first.is_empty() && last.is_empty() {
                    self.splice(slash..slash, attrs);
                } else {
                    let name = doc.qname(e).to_string();
                    self.splice(slash..tag_end, format!("{attrs}>{first}{last}</{name}>"));
                }
            } else {
                if !attrs.is_empty() {
                    self.splice(tag_end - 1..tag_end - 1, attrs);
                }
                if !first.is_empty() {
                    self.splice(tag_end..tag_end, first);
                }
                if !last.is_empty() {
                    let at = el.close.start as usize;
                    self.splice(at..at, last);
                }
            }
        }
        self.splices.sort_by(|a, b| {
            a.0.start
                .cmp(&b.0.start)
                .then(a.0.end.cmp(&b.0.end))
                .then(a.2.cmp(&b.2))
        });
        let src = doc.source();
        let mut out = String::with_capacity(src.len() + 256);
        let mut at = 0usize;
        for (range, text, _) in &self.splices {
            if range.start < at {
                return Err(A11yError::new(
                    Code::PatchConflict,
                    "two edits change the same text of one part",
                ));
            }
            out.push_str(&src[at..range.start]);
            out.push_str(text);
            at = range.end;
        }
        out.push_str(&src[at..]);
        XmlDoc::parse(out.as_bytes()).map_err(|e| {
            A11yError::new(
                Code::PatchInvalid,
                format!("the edited part is not well formed: {}", e.message),
            )
        })?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locator_finds_its_element_among_siblings_of_another_namespace() {
        let doc = XmlDoc::parse(
            br#"<r xmlns:a="urn:one" xmlns:b="urn:two"><a:x n="0"/><b:x n="1"/><a:x n="2"/><b:y/><a:x n="3"/></r>"#,
        )
        .unwrap();
        for e in doc.descendants(doc.root()) {
            let locator = doc.locator(e);
            assert_eq!(doc.resolve(&locator), Some(e), "{locator} resolved to another element");
        }
        let third = doc.children(doc.root()).nth(2).unwrap();
        assert_eq!(doc.locator(third), "/r[0]/x[2]");
    }

    #[test]
    fn a_strict_namespace_is_read_as_its_transitional_form() {
        let doc = XmlDoc::parse(
            br#"<w:document xmlns:w="http://purl.oclc.org/ooxml/wordprocessingml/main" xmlns:r="http://purl.oclc.org/ooxml/officeDocument/relationships"><w:body r:id="rId1"/></w:document>"#,
        )
        .unwrap();
        assert!(doc.is_strict());
        let body = doc
            .child(doc.root(), crate::ns::W, "body")
            .expect("the body is found under the transitional URI");
        assert_eq!(doc.attr(body, crate::ns::R, "id").as_deref(), Some("rId1"));
        assert!(doc.source().contains("purl.oclc.org"), "the source text is not rewritten");
        let plain = XmlDoc::parse(br#"<a xmlns="urn:x"/>"#).unwrap();
        assert!(!plain.is_strict());
    }

    const W: &str = "urn:w";
    const X: &str = "urn:ext";

    fn doc(xml: &str) -> XmlDoc {
        XmlDoc::parse(xml.as_bytes()).unwrap()
    }

    #[test]
    fn names_resolve_by_namespace_whatever_the_prefix() {
        let d = doc(
            r#"<a:r xmlns:a="urn:w"><b:t xmlns:b="urn:w" a:val="1" val="2">x &amp; y</b:t></a:r>"#,
        );
        let t = d.child(d.root(), W, "t").unwrap();
        assert_eq!(d.attr(t, W, "val").as_deref(), Some("1"));
        assert_eq!(d.attr(t, "", "val").as_deref(), Some("2"));
        assert_eq!(d.text(t), "x & y");
    }

    #[test]
    fn an_attribute_change_leaves_every_other_byte_alone() {
        let src = "<?xml version='1.0'?>\n<w:d xmlns:w=\"urn:w\" xmlns:x=\"urn:ext\">\n  <w:p  w:id = '7'   x:keep=\"a&#10;b\"><x:unknown><![CDATA[<raw>]]></x:unknown><!-- note --></w:p>\n</w:d>";
        let d = doc(src);
        let p = d.child(d.root(), W, "p").unwrap();
        let mut e = XmlEdit::new(&d);
        e.set_attr(p, W, "w", "id", "it's 8");
        let out = e.apply().unwrap();
        assert_eq!(out, src.replace("'7'", "'it&apos;s 8'"));
    }

    #[test]
    fn a_new_attribute_in_an_undeclared_namespace_brings_its_declaration() {
        let d = doc(r#"<w:d xmlns:w="urn:w"><w:p/></w:d>"#);
        let p = d.child(d.root(), W, "p").unwrap();
        let mut e = XmlEdit::new(&d);
        e.set_attr(p, X, "x", "flag", "1");
        let out = e.apply().unwrap();
        assert_eq!(out, r#"<w:d xmlns:w="urn:w"><w:p xmlns:x="urn:ext" x:flag="1"/></w:d>"#);
        let again = doc(&out);
        let p = again.child(again.root(), W, "p").unwrap();
        assert_eq!(again.attr(p, X, "flag").as_deref(), Some("1"));
    }

    #[test]
    fn a_child_goes_where_the_schema_sequence_puts_it() {
        let d = doc(r#"<w:pPr xmlns:w="urn:w"><w:keepNext/><w:jc w:val="left"/></w:pPr>"#);
        let mut e = XmlEdit::new(&d);
        e.insert_ordered(
            d.root(),
            "pStyle",
            &["pStyle", "keepNext", "jc", "outlineLvl"],
            "<w:pStyle/>",
        );
        e.insert_ordered(
            d.root(),
            "outlineLvl",
            &["pStyle", "keepNext", "jc", "outlineLvl"],
            "<w:outlineLvl/>",
        );
        assert_eq!(
            e.apply().unwrap(),
            r#"<w:pPr xmlns:w="urn:w"><w:pStyle/><w:keepNext/><w:jc w:val="left"/><w:outlineLvl/></w:pPr>"#
        );
    }

    #[test]
    fn appending_to_an_empty_element_opens_it() {
        let d = doc(r#"<a xmlns="urn:w"><b/></a>"#);
        let b = d.child(d.root(), W, "b").unwrap();
        let mut e = XmlEdit::new(&d);
        e.append_child(b, "<c/>");
        e.set_attr(b, "", "", "k", "v");
        assert_eq!(e.apply().unwrap(), r#"<a xmlns="urn:w"><b k="v"><c/></b></a>"#);
    }

    #[test]
    fn overlapping_edits_are_refused() {
        let d = doc(r#"<a><b k="v"/></a>"#);
        let b = d.children(d.root()).next().unwrap();
        let mut e = XmlEdit::new(&d);
        e.remove(b);
        e.set_attr(b, "", "", "k", "w");
        assert_eq!(e.apply().unwrap_err().code, Code::PatchConflict);
    }

    #[test]
    fn a_locator_finds_the_same_element_again() {
        let d = doc(r#"<a><b/><c/><b><d/><d id="x"/></b></a>"#);
        let target = d
            .descendants(d.root())
            .find(|e| d.attr(*e, "", "id").is_some())
            .unwrap();
        let loc = d.locator(target);
        assert_eq!(loc, "/a[0]/b[1]/d[1]");
        assert_eq!(d.resolve(&loc), Some(target));
        assert_eq!(d.resolve("/a[0]/b[2]/d[0]"), None);
    }

    #[test]
    fn malformed_text_is_an_error_not_a_panic() {
        for bad in [
            "",
            "<a>",
            "<a></b>",
            "<a b=1/>",
            "<!DOCTYPE a><a/>",
            "<a/><b/>",
            "<p:a/>",
            "<a b=\"1/>",
        ] {
            assert!(XmlDoc::parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
