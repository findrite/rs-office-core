// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native structure and accessibility properties of a WordprocessingML
//! package: stories, paragraphs, tables, drawings and hyperlinks, with the
//! styles they resolve through.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::*;
use crate::a11y::xml::{ElemId, XmlDoc};

/// One style from `styles.xml`.
#[derive(Debug, Clone, Default)]
pub struct Style {
    /// `w:styleId`.
    pub id: String,
    /// `w:name`.
    pub name: String,
    /// `w:type`: `paragraph`, `character`, `table`, `numbering`.
    pub kind: String,
    /// `w:basedOn`.
    pub based_on: Option<String>,
    /// `w:outlineLvl`, zero-based.
    pub outline: Option<u8>,
    /// Run formatting the style sets itself.
    pub run: RunFormat,
    /// Paragraph shading fill the style sets.
    pub shade: Option<String>,
}

/// Run formatting, each field absent when not stated at that level.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunFormat {
    /// Bold.
    pub bold: Option<bool>,
    /// Size in half-points.
    pub size: Option<u32>,
    /// Colour as six hex digits, or `auto`.
    pub color: Option<String>,
    /// Background as six hex digits.
    pub background: Option<String>,
    /// Language tag.
    pub lang: Option<String>,
    /// Character style id.
    pub style: Option<String>,
}

impl RunFormat {
    fn or(self, base: &RunFormat) -> RunFormat {
        RunFormat {
            bold: self.bold.or(base.bold),
            size: self.size.or(base.size),
            color: self.color.or_else(|| base.color.clone()),
            background: self.background.or_else(|| base.background.clone()),
            lang: self.lang.or_else(|| base.lang.clone()),
            style: self.style,
        }
    }
}

/// The style sheet of a document.
#[derive(Debug, Clone, Default)]
pub struct Styles {
    /// Styles by id.
    pub by_id: HashMap<String, Style>,
    /// Id of the default paragraph style.
    pub default_paragraph: Option<String>,
    /// Run formatting from `w:docDefaults`.
    pub defaults: RunFormat,
    /// Theme colours by slot.
    pub theme: HashMap<String, String>,
    /// Name of the styles part.
    pub part: Option<String>,
}

const HIGHLIGHTS: &[(&str, &str)] = &[
    ("yellow", "FFFF00"),
    ("green", "00FF00"),
    ("cyan", "00FFFF"),
    ("magenta", "FF00FF"),
    ("blue", "0000FF"),
    ("red", "FF0000"),
    ("darkBlue", "000080"),
    ("darkCyan", "008080"),
    ("darkGreen", "008000"),
    ("darkMagenta", "800080"),
    ("darkRed", "800000"),
    ("darkYellow", "808000"),
    ("darkGray", "808080"),
    ("lightGray", "C0C0C0"),
    ("black", "000000"),
    ("white", "FFFFFF"),
];

fn theme_slot(name: &str) -> &str {
    match name {
        "dark1" | "text1" => "dk1",
        "light1" | "background1" => "lt1",
        "dark2" | "text2" => "dk2",
        "light2" | "background2" => "lt2",
        "hyperlink" => "hlink",
        "followedHyperlink" => "folHlink",
        other => other,
    }
}

fn hex6(s: &str) -> Option<String> {
    (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| s.to_uppercase())
}

impl Styles {
    /// Read the style sheet the main part points at.
    pub fn read(package: &Package, main: &str) -> Styles {
        let mut styles = Styles::default();
        let rels = package.rels(main);
        if let Some(theme) = rels.iter().find(|r| r.kind() == "theme") {
            styles.theme = theme_colors(package, &Package::resolve(main, &theme.target));
        }
        let Some(part) = rels
            .iter()
            .find(|r| r.kind() == "styles")
            .map(|r| Package::resolve(main, &r.target))
        else {
            return styles;
        };
        let Ok(doc) = package.xml(&part) else {
            return styles;
        };
        styles.part = Some(part);
        let root = doc.root();
        if let Some(rpr) = doc.path(root, ns::W, &["docDefaults", "rPrDefault", "rPr"]) {
            styles.defaults = styles.run_format(&doc, rpr);
        }
        for s in doc.children(root).filter(|c| doc.is(*c, ns::W, "style")) {
            let Some(id) = doc.attr(s, ns::W, "styleId") else {
                continue;
            };
            let val = |local: &str| {
                doc.child(s, ns::W, local)
                    .and_then(|e| doc.attr(e, ns::W, "val"))
            };
            let ppr = doc.child(s, ns::W, "pPr");
            let style = Style {
                id: id.clone(),
                name: val("name").unwrap_or_default(),
                kind: doc.attr(s, ns::W, "type").unwrap_or_default(),
                based_on: val("basedOn"),
                outline: ppr
                    .and_then(|p| doc.child(p, ns::W, "outlineLvl"))
                    .and_then(|o| doc.attr(o, ns::W, "val"))
                    .and_then(|v| v.parse().ok()),
                run: doc
                    .child(s, ns::W, "rPr")
                    .map(|r| styles.run_format(&doc, r))
                    .unwrap_or_default(),
                shade: ppr
                    .and_then(|p| doc.child(p, ns::W, "shd"))
                    .and_then(|e| doc.attr(e, ns::W, "fill"))
                    .and_then(|f| hex6(&f)),
            };
            if style.kind == "paragraph" && truthy(doc.attr(s, ns::W, "default"), false) {
                styles.default_paragraph = Some(id.clone());
            }
            styles.by_id.insert(id, style);
        }
        styles
    }

    /// Read the formatting a `w:rPr` states itself.
    pub fn run_format(&self, doc: &XmlDoc, rpr: ElemId) -> RunFormat {
        let child = |local: &str| doc.child(rpr, ns::W, local);
        let color = child("color").and_then(|c| {
            let val = doc.attr(c, ns::W, "val");
            match val.as_deref().and_then(hex6) {
                Some(hex) => Some(hex),
                None => doc
                    .attr(c, ns::W, "themeColor")
                    .and_then(|t| self.theme.get(theme_slot(&t)).cloned())
                    .or_else(|| val.filter(|v| v == "auto")),
            }
        });
        let shade = child("shd")
            .and_then(|s| doc.attr(s, ns::W, "fill"))
            .and_then(|f| hex6(&f));
        let highlight = child("highlight")
            .and_then(|h| doc.attr(h, ns::W, "val"))
            .and_then(|v| {
                HIGHLIGHTS
                    .iter()
                    .find(|(n, _)| *n == v)
                    .map(|(_, hex)| hex.to_string())
            });
        RunFormat {
            bold: child("b").map(|b| truthy(doc.attr(b, ns::W, "val"), true)),
            size: child("sz")
                .and_then(|s| doc.attr(s, ns::W, "val"))
                .and_then(|v| v.parse().ok()),
            color,
            background: highlight.or(shade),
            lang: child("lang").and_then(|l| doc.attr(l, ns::W, "val")),
            style: child("rStyle").and_then(|s| doc.attr(s, ns::W, "val")),
        }
    }

    fn chain(&self, id: Option<&str>) -> Vec<&Style> {
        let mut out = Vec::new();
        let mut at = id.and_then(|i| self.by_id.get(i));
        while let Some(style) = at {
            if out.len() >= 20 {
                break;
            }
            out.push(style);
            at = style.based_on.as_deref().and_then(|b| self.by_id.get(b));
        }
        out
    }

    /// The run formatting a style gives, through its `basedOn` chain.
    pub fn resolved_run(&self, id: Option<&str>) -> RunFormat {
        self.chain(id)
            .into_iter()
            .fold(RunFormat::default(), |acc, s| acc.or(&s.run))
    }

    /// Heading level a paragraph style gives, and how it states it: a
    /// built-in `heading N` name, or an outline level somewhere in its chain.
    pub fn heading_level(&self, id: Option<&str>) -> Option<(u8, &'static str)> {
        let chain = self.chain(id);
        for style in &chain {
            let name = style.name.to_ascii_lowercase();
            if let Some(n) = name
                .strip_prefix("heading ")
                .and_then(|n| n.trim().parse::<u8>().ok())
            {
                if (1..=9).contains(&n) {
                    return Some((n, "style"));
                }
            }
        }
        chain
            .iter()
            .find_map(|s| s.outline)
            .filter(|o| *o < 9)
            .map(|o| (o + 1, "styleOutlineLevel"))
    }

    /// Whether a paragraph style is the built-in `Title` or based on it.
    pub fn is_title(&self, id: Option<&str>) -> bool {
        self.chain(id)
            .iter()
            .any(|s| s.name.eq_ignore_ascii_case("title"))
    }

    /// Paragraph shading a style gives through its chain.
    pub fn shade(&self, id: Option<&str>) -> Option<String> {
        self.chain(id).into_iter().find_map(|s| s.shade.clone())
    }

    /// Id of the style with a built-in name, compared without case.
    pub fn id_by_name(&self, name: &str) -> Option<&str> {
        self.by_id
            .values()
            .find(|s| s.name.eq_ignore_ascii_case(name))
            .map(|s| s.id.as_str())
    }
}

/// What the inline content of one paragraph holds.
#[derive(Debug, Default)]
pub struct Inline {
    /// Visible text.
    pub text: String,
    /// `(w:t element, start offset in UTF-16 units, text)` for each text run piece.
    pub pieces: Vec<(ElemId, u32, String)>,
    /// `(formatting, character count)` per run.
    pub runs: Vec<(RunFormat, u32)>,
    /// `w:drawing` elements of the paragraph's own runs.
    pub drawings: Vec<ElemId>,
    /// `w:pict` elements of the paragraph's own runs.
    pub legacy: Vec<ElemId>,
    /// `(w:hyperlink element, text)`.
    pub links: Vec<(ElemId, String)>,
    /// Field characters or simple fields are present.
    pub fields: bool,
    /// Tracked insertions, deletions or moves are present.
    pub tracked: bool,
    /// Content controls are present.
    pub controls: bool,
    /// Text outside plain `w:t` elements is present: tabs, breaks, symbols.
    pub special: bool,
}

/// Read the inline content of a paragraph without entering text boxes.
pub fn inline(doc: &XmlDoc, styles: &Styles, p: ElemId) -> Inline {
    let mut out = Inline::default();
    walk_inline(doc, styles, p, &mut out, None);
    out
}

fn walk_inline(doc: &XmlDoc, styles: &Styles, e: ElemId, out: &mut Inline, link: Option<usize>) {
    for c in doc.children(e) {
        let nsu = doc.ns(c);
        let local = doc.local(c);
        if nsu == ns::MC && local == "AlternateContent" {
            if let Some(choice) = doc.child(c, ns::MC, "Choice") {
                walk_inline(doc, styles, choice, out, link);
            }
            continue;
        }
        if nsu != ns::W {
            continue;
        }
        match local {
            "r" => run(doc, styles, c, out, link),
            "hyperlink" => {
                out.links.push((c, String::new()));
                let at = out.links.len() - 1;
                walk_inline(doc, styles, c, out, Some(at));
            },
            "ins" | "moveTo" => {
                out.tracked = true;
                walk_inline(doc, styles, c, out, link);
            },
            "del" | "moveFrom" => out.tracked = true,
            "fldSimple" => {
                out.fields = true;
                walk_inline(doc, styles, c, out, link);
            },
            "sdt" => {
                out.controls = true;
                if let Some(content) = doc.child(c, ns::W, "sdtContent") {
                    walk_inline(doc, styles, content, out, link);
                }
            },
            "smartTag" | "customXml" | "bdo" | "dir" => walk_inline(doc, styles, c, out, link),
            _ => {},
        }
    }
}

fn run(doc: &XmlDoc, styles: &Styles, r: ElemId, out: &mut Inline, link: Option<usize>) {
    let format = doc
        .child(r, ns::W, "rPr")
        .map(|rpr| styles.run_format(doc, rpr))
        .unwrap_or_default();
    let before = out.text.encode_utf16().count() as u32;
    let push = |out: &mut Inline, s: &str| {
        out.text.push_str(s);
        if let Some(at) = link {
            out.links[at].1.push_str(s);
        }
    };
    for c in doc.children(r) {
        if doc.ns(c) == ns::MC && doc.local(c) == "AlternateContent" {
            if let Some(choice) = doc.child(c, ns::MC, "Choice") {
                out.drawings.extend(
                    doc.children(choice)
                        .filter(|d| doc.is(*d, ns::W, "drawing")),
                );
            }
            continue;
        }
        if doc.ns(c) != ns::W {
            continue;
        }
        match doc.local(c) {
            "t" => {
                let text = doc.text(c);
                let start = out.text.encode_utf16().count() as u32;
                push(out, &text);
                out.pieces.push((c, start, text));
            },
            "tab" => {
                out.special = true;
                push(out, "\t");
            },
            "br" | "cr" => {
                out.special = true;
                push(out, "\n");
            },
            "noBreakHyphen" => {
                out.special = true;
                push(out, "\u{2011}");
            },
            "sym" => out.special = true,
            "drawing" => out.drawings.push(c),
            "pict" | "object" => out.legacy.push(c),
            "fldChar" | "instrText" => out.fields = true,
            "footnoteReference" | "endnoteReference" | "commentReference" => out.special = true,
            _ => {},
        }
    }
    let chars = out.text.encode_utf16().count() as u32 - before;
    if chars > 0 {
        out.runs.push((format, chars));
    }
}

/// The non-visual properties element of a `w:drawing`, and whether the
/// drawing floats.
pub fn drawing_docpr(doc: &XmlDoc, drawing: ElemId) -> Option<(ElemId, ElemId, bool)> {
    let holder = doc
        .children(drawing)
        .find(|c| doc.ns(*c) == ns::WP && matches!(doc.local(*c), "inline" | "anchor"))?;
    let docpr = doc.child(holder, ns::WP, "docPr")?;
    Some((holder, docpr, doc.local(holder) == "anchor"))
}

struct Walk<'a> {
    part: &'a str,
    story: &'a str,
    story_id: String,
    styles: &'a Styles,
    docpr_counts: HashMap<String, u32>,
    para_ids: HashMap<String, u32>,
    page_background: Option<String>,
}

fn is_w(doc: &XmlDoc, e: ElemId, local: &str) -> bool {
    doc.is(e, ns::W, local)
}

fn ancestor(doc: &XmlDoc, mut e: ElemId, nsu: &str, local: &str) -> Option<ElemId> {
    while let Some(p) = doc.parent(e) {
        if doc.is(p, nsu, local) {
            return Some(p);
        }
        e = p;
    }
    None
}

/// Extract a WordprocessingML package.
pub fn extract(package: &Package, b: &mut Builder) -> Result<()> {
    let Some(main) = package.main_part() else {
        return Ok(());
    };
    let styles = Styles::read(package, &main);
    if let Some(part) = &styles.part {
        b.interpreted(part);
    }
    b.metadata.default_text_language = styles.defaults.lang.clone();
    let rels = package.rels(&main);
    let mut stories: Vec<(String, &str)> = vec![(main.clone(), "body")];
    for rel in &rels {
        let story = match rel.kind() {
            "header" => "header",
            "footer" => "footer",
            "footnotes" => "footnotes",
            "endnotes" => "endnotes",
            "comments" => "comments",
            _ => continue,
        };
        if !rel.external {
            let part = Package::resolve(&main, &rel.target);
            if !stories.iter().any(|s| s.0 == part) {
                stories.push((part, story));
            }
        }
    }
    for (part, story) in &stories {
        let Some(doc) = b.xml(part) else { continue };
        b.interpreted(part);
        story_part(package, b, &doc, part, story, &styles);
    }
    for rel in rels
        .iter()
        .filter(|r| matches!(r.kind(), "glossaryDocument" | "subDocument" | "aFChunk"))
    {
        b.gap(
            "docx-embedded-content",
            format!("{} content is preserved but not read", rel.kind()),
            Some(&Package::resolve(&main, &rel.target)),
        );
    }
    Ok(())
}

fn story_part(
    package: &Package,
    b: &mut Builder,
    doc: &XmlDoc,
    part: &str,
    story: &str,
    styles: &Styles,
) {
    let root = doc.root();
    let mut walk = Walk {
        part,
        story,
        story_id: part.to_string(),
        styles,
        docpr_counts: HashMap::new(),
        para_ids: HashMap::new(),
        page_background: None,
    };
    for e in doc.descendants(root) {
        if doc.is(e, ns::WP, "docPr") {
            if let Some(id) = doc.attr(e, "", "id") {
                *walk.docpr_counts.entry(id).or_default() += 1;
            }
        } else if is_w(doc, e, "p") {
            if let Some(id) = doc.attr(e, ns::W14, "paraId") {
                *walk.para_ids.entry(id).or_default() += 1;
            }
        }
    }
    walk.page_background = doc
        .child(root, ns::W, "background")
        .and_then(|bg| doc.attr(bg, ns::W, "color"))
        .and_then(|c| hex6(&c));

    let mut story_node = node(part.to_string(), NodeKind::Story, source(part, doc, root, None, ""));
    story_node.context.story = Some(story.to_string());
    story_node.capabilities = vec![can("set_title"), can("set_language")];
    b.push(story_node, None);

    let mut owners: HashMap<ElemId, String> = HashMap::new();
    let mut ordinal = 0u32;
    let mut tables = 0u32;
    let mut skip_until = 0u32;
    let rels = package.rels(part);
    for e in doc.descendants(root) {
        let is_p = is_w(doc, e, "p");
        let this_ordinal = ordinal;
        if is_p {
            ordinal += 1;
        }
        if e < skip_until {
            continue;
        }
        if doc.is(e, ns::MC, "Fallback") {
            skip_until = doc.descendants(e).last().map_or(e + 1, |l| l + 1);
            continue;
        }
        if doc.ns(e) != ns::W {
            continue;
        }
        let parent_of = |owners: &HashMap<ElemId, String>, kinds: &[&str]| -> Option<String> {
            let mut at = e;
            while let Some(p) = doc.parent(at) {
                if doc.ns(p) == ns::W && kinds.contains(&doc.local(p)) {
                    if let Some(id) = owners.get(&p) {
                        return Some(id.clone());
                    }
                }
                at = p;
            }
            None
        };
        match doc.local(e) {
            "tbl" => {
                let id = format!("{part}#tbl{tables}");
                tables += 1;
                let parent = parent_of(&owners, &["tc"]).unwrap_or_else(|| walk.story_id.clone());
                let n = table_node(doc, &walk, e, id);
                owners.insert(e, b.push(n, Some(&parent)));
            },
            "tr" => {
                let Some(table) = parent_of(&owners, &["tbl"]) else {
                    continue;
                };
                let index = b.node_mut(&table).map_or(0, |t| t.children.len());
                let mut n = node(
                    format!("{table}/r{index}"),
                    NodeKind::TableRow,
                    source(part, doc, e, None, ""),
                );
                n.context.story = Some(story.to_string());
                let header = doc
                    .path(e, ns::W, &["trPr", "tblHeader"])
                    .map(|h| truthy(doc.attr(h, ns::W, "val"), true));
                n.semantics.header_row = Some(header.unwrap_or(false));
                if header == Some(true) {
                    n.semantics.role = Some("tableHeaderRow".to_string());
                }
                prop(&mut n, "rowIndex", index as u64);
                n.capabilities = vec![can("set_table_header_row")];
                owners.insert(e, b.push(n, Some(&table)));
            },
            "tc" => {
                let Some(row) = parent_of(&owners, &["tr"]) else {
                    continue;
                };
                let index = b.node_mut(&row).map_or(0, |t| t.children.len());
                let mut n = node(
                    format!("{row}/c{index}"),
                    NodeKind::TableCell,
                    source(part, doc, e, None, ""),
                );
                n.context.story = Some(story.to_string());
                let tcpr = doc.child(e, ns::W, "tcPr");
                let span = tcpr
                    .and_then(|t| doc.child(t, ns::W, "gridSpan"))
                    .and_then(|g| doc.attr(g, ns::W, "val"))
                    .and_then(|v| v.parse::<u32>().ok());
                if let Some(span) = span.filter(|s| *s > 1) {
                    prop(&mut n, "gridSpan", span);
                }
                if let Some(vm) = tcpr.and_then(|t| doc.child(t, ns::W, "vMerge")) {
                    prop(
                        &mut n,
                        "vMerge",
                        doc.attr(vm, ns::W, "val")
                            .unwrap_or_else(|| "continue".to_string()),
                    );
                }
                if let Some(fill) = tcpr
                    .and_then(|t| doc.child(t, ns::W, "shd"))
                    .and_then(|s| doc.attr(s, ns::W, "fill"))
                    .and_then(|f| hex6(&f))
                {
                    prop(&mut n, "fill", fill);
                }
                owners.insert(e, b.push(n, Some(&row)));
            },
            "p" => {
                let parent = parent_of(&owners, &["tc"]);
                paragraph(b, doc, &walk, &rels, e, this_ordinal, parent, &owners);
            },
            _ => {},
        }
    }
    if ordinal == 0 && story == "body" {
        b.gap("docx-empty-body", "the main story has no paragraphs", Some(part));
    }
}

fn table_node(doc: &XmlDoc, walk: &Walk, e: ElemId, id: String) -> Node {
    let mut n = node(id, NodeKind::Table, source(walk.part, doc, e, None, ""));
    n.context.story = Some(walk.story.to_string());
    let rows: Vec<ElemId> = doc.children(e).filter(|c| is_w(doc, *c, "tr")).collect();
    let mut cols = 0u32;
    let mut merged = false;
    let mut nested = false;
    for row in &rows {
        let mut width = 0u32;
        for cell in doc.children(*row).filter(|c| is_w(doc, *c, "tc")) {
            let tcpr = doc.child(cell, ns::W, "tcPr");
            let span = tcpr
                .and_then(|t| doc.child(t, ns::W, "gridSpan"))
                .and_then(|g| doc.attr(g, ns::W, "val"))
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1);
            merged |= span > 1 || tcpr.is_some_and(|t| doc.child(t, ns::W, "vMerge").is_some());
            nested |= doc.children(cell).any(|c| is_w(doc, c, "tbl"));
            width += span;
        }
        cols = cols.max(width);
    }
    let tblpr = doc.child(e, ns::W, "tblPr");
    let val = |local: &str| {
        tblpr
            .and_then(|t| doc.child(t, ns::W, local))
            .and_then(|c| doc.attr(c, ns::W, "val"))
    };
    n.semantics.title = val("tblCaption");
    n.semantics.alt_text = val("tblDescription");
    n.semantics.style_id = val("tblStyle");
    let first_header = rows
        .first()
        .and_then(|r| doc.path(*r, ns::W, &["trPr", "tblHeader"]))
        .map(|h| truthy(doc.attr(h, ns::W, "val"), true));
    n.semantics.header_row = Some(first_header.unwrap_or(false));
    let look_first_row = tblpr
        .and_then(|t| doc.child(t, ns::W, "tblLook"))
        .and_then(|l| {
            doc.attr(l, ns::W, "firstRow")
                .map(|v| truthy(Some(v), false))
                .or_else(|| {
                    doc.attr(l, ns::W, "val")
                        .and_then(|v| u32::from_str_radix(&v, 16).ok())
                        .map(|bits| bits & 0x20 != 0)
                })
        });
    prop(&mut n, "rows", rows.len() as u64);
    prop(&mut n, "columns", cols);
    prop(&mut n, "hasMergedCells", merged);
    prop(&mut n, "hasNestedTable", nested);
    if let Some(look) = look_first_row {
        prop(&mut n, "styleFirstRow", look);
    }
    n.capabilities = vec![can("set_table_header_row"), can("set_alt_text")];
    n
}

#[allow(clippy::too_many_arguments)]
fn paragraph(
    b: &mut Builder,
    doc: &XmlDoc,
    walk: &Walk,
    rels: &[crate::a11y::package::Rel],
    e: ElemId,
    ordinal: u32,
    cell: Option<String>,
    _owners: &HashMap<ElemId, String>,
) {
    let styles = walk.styles;
    let part = walk.part;
    let content = inline(doc, styles, e);
    let para_id = doc
        .attr(e, ns::W14, "paraId")
        .filter(|id| walk.para_ids.get(id) == Some(&1));
    let id = match &para_id {
        Some(pid) => format!("{part}#para:{pid}"),
        None => format!("{part}#p{ordinal}"),
    };
    let native = para_id.as_deref().map(|pid| ("w14:paraId", pid, true));
    let mut n = node(id, NodeKind::Paragraph, source(part, doc, e, native, &content.text));
    let in_textbox = ancestor(doc, e, ns::W, "txbxContent").is_some();
    n.context.story = Some(if in_textbox {
        "textbox".to_string()
    } else {
        walk.story.to_string()
    });
    n.context.paragraph_ordinal = Some(ordinal);
    set_text(&mut n, &content.text);

    let ppr = doc.child(e, ns::W, "pPr");
    let val = |local: &str| {
        ppr.and_then(|p| doc.child(p, ns::W, local))
            .and_then(|c| doc.attr(c, ns::W, "val"))
    };
    let style_id = val("pStyle").or_else(|| styles.default_paragraph.clone());
    let direct_outline = val("outlineLvl")
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|o| *o < 9);
    let level = match direct_outline {
        Some(o) => Some((o + 1, "outlineLevel")),
        None => styles.heading_level(style_id.as_deref()),
    };
    if let Some((level, how)) = level {
        n.semantics.role = Some("heading".to_string());
        n.semantics.level = Some(level);
        n.semantics.level_source = Some(how.to_string());
    } else if styles.is_title(style_id.as_deref()) {
        n.semantics.role = Some("title".to_string());
    }
    if let Some(numpr) = ppr.and_then(|p| doc.child(p, ns::W, "numPr")) {
        let num = doc
            .child(numpr, ns::W, "numId")
            .and_then(|c| doc.attr(c, ns::W, "val"))
            .and_then(|v| v.parse::<u32>().ok());
        let lvl = doc
            .child(numpr, ns::W, "ilvl")
            .and_then(|c| doc.attr(c, ns::W, "val"))
            .and_then(|v| v.parse::<u32>().ok());
        if let Some(num) = num.filter(|n| *n != 0) {
            n.semantics.list = Some([num, lvl.unwrap_or(0)]);
            if n.semantics.role.is_none() {
                n.semantics.role = Some("listItem".to_string());
            }
        }
    }
    n.semantics.style_name = style_id
        .as_deref()
        .and_then(|s| styles.by_id.get(s))
        .map(|s| s.name.clone());
    n.semantics.style_id = val("pStyle");

    let style_run = styles
        .resolved_run(style_id.as_deref())
        .or(&styles.defaults);
    let para_shade = ppr
        .and_then(|p| doc.child(p, ns::W, "shd"))
        .and_then(|s| doc.attr(s, ns::W, "fill"))
        .and_then(|f| hex6(&f))
        .or_else(|| styles.shade(style_id.as_deref()));
    let cell_fill = cell.as_deref().and_then(|c| b.node_mut(c)).and_then(|c| {
        c.props
            .get("fill")
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    let in_styled_table = ancestor(doc, e, ns::W, "tbl")
        .and_then(|t| doc.path(t, ns::W, &["tblPr", "tblStyle"]))
        .is_some();
    let total: u32 = content.runs.iter().map(|r| r.1).sum();
    let mut groups: Vec<(Value, u32)> = Vec::new();
    let mut langs: Vec<String> = Vec::new();
    let mut bold_chars = 0u32;
    let mut size_weight: HashMap<u32, u32> = HashMap::new();
    for (format, chars) in &content.runs {
        let char_style = styles.resolved_run(format.style.as_deref());
        let eff = format.clone().or(&char_style).or(&style_run);
        if eff.bold == Some(true) {
            bold_chars += chars;
        }
        let size = eff.size.unwrap_or(20);
        *size_weight.entry(size).or_default() += chars;
        if let Some(lang) = &eff.lang {
            if !langs.contains(lang) {
                langs.push(lang.clone());
            }
        }
        let (background, background_source) =
            match (&eff.background, &para_shade, &cell_fill, &walk.page_background) {
                (Some(bg), ..) => (bg.clone(), "run"),
                (None, Some(bg), ..) => (bg.clone(), "paragraph"),
                (None, None, Some(bg), _) => (bg.clone(), "tableCell"),
                (None, None, None, _) if in_styled_table => {
                    ("FFFFFF".to_string(), "assumedUnderTableStyle")
                },
                (None, None, None, Some(bg)) => (bg.clone(), "pageBackground"),
                _ => ("FFFFFF".to_string(), "default"),
            };
        let (color, color_source) = match eff.color.as_deref() {
            Some("auto") | None => ("auto".to_string(), "automatic"),
            Some(hex) => (hex.to_string(), "stated"),
        };
        let key = json!({
            "color": color, "colorSource": color_source,
            "background": background, "backgroundSource": background_source,
            "sizePt": f64::from(size) / 2.0, "bold": eff.bold == Some(true),
        });
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1 += chars,
            None => groups.push((key, *chars)),
        }
    }
    if total > 0 {
        let dominant = size_weight
            .iter()
            .max_by_key(|(size, weight)| (**weight, **size))
            .map(|(s, _)| *s)
            .unwrap_or(20);
        prop(&mut n, "fontSizePt", f64::from(dominant) / 2.0);
        prop(&mut n, "bold", bold_chars == total);
        groups.sort_by(|a, b| b.1.cmp(&a.1));
        let styles_json: Vec<Value> = groups
            .into_iter()
            .take(8)
            .map(|(mut key, chars)| {
                key["chars"] = json!(chars);
                key
            })
            .collect();
        prop(&mut n, "textStyles", styles_json);
    }
    if let Some(body_size) = style_run_size(styles) {
        prop(&mut n, "bodyFontSizePt", f64::from(body_size) / 2.0);
    }
    if let Some(jc) = val("jc") {
        prop(&mut n, "alignment", jc);
    }
    n.semantics.lang = match langs.len() {
        0 => None,
        1 => langs.pop(),
        _ => {
            prop(&mut n, "languages", langs.clone());
            None
        },
    };
    if cell.is_some() {
        prop(&mut n, "inTable", true);
    }

    let edit_block = if content.fields {
        Some("the paragraph contains a field; editing its text could break the field")
    } else if content.tracked {
        Some("the paragraph contains tracked changes")
    } else if content.controls {
        Some("the paragraph contains a content control")
    } else if !content.links.is_empty() {
        Some("the paragraph contains a hyperlink")
    } else if !content.drawings.is_empty() || !content.legacy.is_empty() {
        Some("the paragraph contains a drawing anchored in its text")
    } else if content.special {
        Some("the paragraph contains tabs, breaks, symbols or note references between its text")
    } else if content.pieces.is_empty() {
        Some("the paragraph has no text run to edit")
    } else {
        None
    };
    n.capabilities = vec![
        can("set_heading_level"),
        can("set_language"),
        match edit_block {
            None => can("set_text"),
            Some(reason) => cannot("set_text", reason),
        },
    ];
    let parent = cell.unwrap_or_else(|| walk.story_id.clone());
    let para_node = b.push(n, Some(&parent));

    for (index, drawing) in content.drawings.iter().enumerate() {
        let Some((holder, docpr, floating)) = drawing_docpr(doc, *drawing) else {
            continue;
        };
        let props = drawing_props(doc, docpr);
        let unique = props
            .id
            .as_ref()
            .is_some_and(|i| walk.docpr_counts.get(i) == Some(&1));
        let id = match (&props.id, unique) {
            (Some(i), true) => format!("{part}#docPr:{i}"),
            _ => format!("{para_node}/d{index}"),
        };
        let uri = doc
            .path(holder, ns::A, &["graphic", "graphicData"])
            .and_then(|g| doc.attr(g, "", "uri"))
            .unwrap_or_default();
        let kind = if uri.ends_with("/picture") {
            NodeKind::Image
        } else if uri.ends_with("/chart") {
            NodeKind::Chart
        } else if uri.ends_with("wordprocessingGroup") {
            NodeKind::Group
        } else {
            NodeKind::Shape
        };
        let native = props.id.as_deref().map(|i| ("wp:docPr/@id", i, unique));
        let mut d =
            node(id, kind, source(part, doc, docpr, native, props.descr.as_deref().unwrap_or("")));
        d.context.story = Some(walk.story.to_string());
        d.context.paragraph_ordinal = Some(ordinal);
        d.context.index_in_paragraph = Some(index as u32);
        apply_drawing(&mut d, &props);
        prop(&mut d, "floating", floating);
        prop(&mut d, "graphicUri", uri);
        if let Some(ext) = doc.child(holder, ns::WP, "extent") {
            let emu = |a: &str| {
                doc.attr(ext, "", a)
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(0)
            };
            d.context.frame_emu = Some([0, 0, emu("cx"), emu("cy")]);
        }
        let blip = doc
            .descendants(holder)
            .find(|x| doc.is(*x, ns::A, "blip"))
            .and_then(|x| doc.attr(x, ns::R, "embed"));
        if let Some(rid) = blip {
            if let Some(rel) = rels.iter().find(|r| r.id == rid) {
                prop(
                    &mut d,
                    "media",
                    if rel.external {
                        rel.target.clone()
                    } else {
                        Package::resolve(part, &rel.target)
                    },
                );
            }
            prop(&mut d, "relationshipId", rid);
        }
        d.capabilities = vec![can("set_alt_text"), can("set_decorative")];
        b.push(d, Some(&para_node));
    }
    for (index, pict) in content.legacy.iter().enumerate() {
        let shape = doc.descendants(*pict).find(|x| {
            doc.ns(*x) == ns::V
                && matches!(doc.local(*x), "shape" | "rect" | "oval" | "roundrect" | "line")
        });
        let alt = shape.and_then(|s| doc.attr(s, "", "alt"));
        let mut d = node(
            format!("{para_node}/vml{index}"),
            NodeKind::Image,
            source(part, doc, *pict, None, alt.as_deref().unwrap_or("")),
        );
        d.context.story = Some(walk.story.to_string());
        d.context.paragraph_ordinal = Some(ordinal);
        d.semantics.alt_text = alt.filter(|a| !a.is_empty());
        prop(&mut d, "legacyVml", true);
        let why = "the object is legacy VML; its alternative text is read but not written";
        d.capabilities = vec![cannot("set_alt_text", why), cannot("set_decorative", why)];
        b.push(d, Some(&para_node));
    }
    for (index, (link, text)) in content.links.iter().enumerate() {
        let mut l = node(
            format!("{para_node}/link{index}"),
            NodeKind::Hyperlink,
            source(part, doc, *link, None, text),
        );
        l.context.story = Some(walk.story.to_string());
        l.context.paragraph_ordinal = Some(ordinal);
        set_text(&mut l, text);
        let target = doc
            .attr(*link, ns::R, "id")
            .and_then(|rid| rels.iter().find(|r| r.id == rid).map(|r| r.target.clone()))
            .or_else(|| doc.attr(*link, ns::W, "anchor").map(|a| format!("#{a}")));
        l.semantics.link_target = target;
        l.semantics.title = doc.attr(*link, ns::W, "tooltip");
        l.capabilities = vec![
            can("set_hyperlink_tooltip"),
            cannot("set_text", "hyperlink text is edited in the authoring application"),
        ];
        b.push(l, Some(&para_node));
    }
}

fn style_run_size(styles: &Styles) -> Option<u32> {
    styles
        .resolved_run(styles.default_paragraph.as_deref())
        .or(&styles.defaults)
        .size
        .or(Some(20))
}
