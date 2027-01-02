// SPDX-License-Identifier: MIT OR Apache-2.0
//! The rules for a live editor's document. Each takes the structure and
//! returns findings in the shape the panel renders; none emits prose, only
//! translation keys with their values.

use std::sync::OnceLock;

use serde_json::{Map, Value, json};

use super::js::{self, Pattern};
use super::{BoxPt, Ctx, Node, SlideElement, SlideInfo, State, TextRun, coverage, sheets};

/// A rule: its id and the function that runs it.
pub type Rule = (&'static str, fn(&Ctx) -> Vec<Value>);

/// Every rule, in the order the panel lists categories.
pub const RULES: &[Rule] = &[
    ("file-title", file_title),
    ("language", language),
    ("fake-heading", fake_heading),
    ("heading-levels", heading_levels),
    ("no-headings", no_headings),
    ("typed-list", typed_list),
    ("slide-title", slide_title),
    ("reading-order", reading_order),
    ("alt-text", alt_text),
    ("table-header", table_header),
    ("sheet-headers", sheets::sheet_headers),
    ("table-structure", table_structure),
    ("text-contrast", text_contrast),
    ("link-text", link_text),
    ("sheet-name", sheets::sheet_name),
    ("sheet-structure", sheets::sheet_structure),
    ("sheet-coverage", sheets::sheet_coverage),
    ("story-coverage", coverage::story_coverage),
    ("tracked-changes", coverage::tracked_changes),
];

macro_rules! pattern {
    ($name:ident, $source:expr, $ignore_case:expr) => {
        pub(crate) fn $name() -> &'static Pattern {
            static P: OnceLock<Pattern> = OnceLock::new();
            P.get_or_init(|| Pattern::new($source, $ignore_case))
        }
    };
}

pattern!(extension, r"\.(docx?|docm|pptx?|pptm|xlsx?|xlsm)$", true);
// Names the editors give a new file, in the panel's languages.
pattern!(
    default_name,
    r"^(untitled( (document|presentation|spreadsheet))?|document ?\d*|presentation ?\d*|book ?\d*|documento( sin t[ií]tulo| senza titolo)? ?\d*|presentaci[oó]n( sin t[ií]tulo)? ?\d*|presentazione( senza titolo)? ?\d*|hoja de c[aá]lculo( sin t[ií]tulo)? ?\d*|libro ?\d*|foglio di lavoro( senza titolo)? ?\d*|cartel ?\d*|ads[ıi]z (dok[uü]man|belge|sunu|e-tablo)|belge ?\d*|sunu ?\d*|kitap ?\d*)$",
    true
);
pattern!(
    looks_like_file_name,
    r"_|\.\w{2,4}$|\b(final|draft|copy|v\d+)\b|^copy of ",
    true
);
pattern!(ends_like_a_sentence, r"[.,;:]$", false);
pattern!(image_file_name, r"\.(png|jpe?g|gif|bmp|tiff?|webp|svg|emf|wmf|heic)$", true);
pattern!(
    placeholder_alt,
    r"^(image|img|imagen|immagine|resim|g[oö]rsel|picture|pic|photo|foto|foto[gğ]raf|screen ?shot|screenshot|graphic|gr[aá]fico|grafico|figure|figura|[sş]ekil|chart|logo|untitled|dsc|alt text)[\s_-]*\d*$",
    true
);
pattern!(
    generated_alt,
    r"(description automatically generated|AI-generated content may be incorrect)",
    true
);
pattern!(bare_url, r"^(https?:\/\/|www\.)\S+$", true);
pattern!(bullet, r"^\s*[-–—*•·▪◦‣]\s+", false);
pattern!(numbered, r"^\s*\(?(\d{1,3}|[a-zA-Z])[.)]\s+", false);

const VAGUE: &[&str] = &[
    "click here",
    "here",
    "click",
    "more",
    "read more",
    "learn more",
    "more info",
    "more information",
    "link",
    "this link",
    "this page",
    "this",
    "details",
    "see more",
    "download",
    "aquí",
    "aqui",
    "haga clic aquí",
    "haz clic aquí",
    "clic aquí",
    "más",
    "leer más",
    "más información",
    "ver más",
    "enlace",
    "este enlace",
    "descargar",
    "qui",
    "clicca qui",
    "fai clic qui",
    "altro",
    "leggi di più",
    "leggi tutto",
    "scopri di più",
    "maggiori informazioni",
    "collegamento",
    "questo link",
    "scarica",
    "buraya",
    "burada",
    "tıklayın",
    "buraya tıklayın",
    "tıkla",
    "daha fazla",
    "devamı",
    "devamını oku",
    "daha fazla bilgi",
    "bağlantı",
    "bu bağlantı",
    "indir",
];

/// Languages the panel offers.
pub const LANGUAGES: &[&str] = &["en", "es", "it", "tr"];

// ── WCAG 2.2 success criteria the rules cite ───────────────────────────────

fn criterion(number: &str, name: &str, level: &str) -> Value {
    json!({"number": number, "name": name, "level": level})
}
fn sc_non_text() -> Value {
    criterion("1.1.1", "Non-text Content", "A")
}
pub(crate) fn sc_info() -> Value {
    criterion("1.3.1", "Info and Relationships", "A")
}
fn sc_sequence() -> Value {
    criterion("1.3.2", "Meaningful Sequence", "A")
}
fn sc_contrast() -> Value {
    criterion("1.4.3", "Contrast (Minimum)", "AA")
}
fn sc_contrast_enhanced() -> Value {
    criterion("1.4.6", "Contrast (Enhanced)", "AAA")
}
pub(crate) fn sc_titled() -> Value {
    criterion("2.4.2", "Page Titled", "A")
}
fn sc_link_in_context() -> Value {
    criterion("2.4.4", "Link Purpose (In Context)", "A")
}
pub(crate) fn sc_headings() -> Value {
    criterion("2.4.6", "Headings and Labels", "AA")
}
fn sc_link_only() -> Value {
    criterion("2.4.9", "Link Purpose (Link Only)", "AAA")
}
fn sc_language() -> Value {
    criterion("3.1.1", "Language of Page", "A")
}

// ── Building findings ──────────────────────────────────────────────────────

/// A translation key with its values.
pub(crate) fn msg(key: &str, params: Option<&Value>) -> Value {
    match params {
        Some(p) => json!({"key": key, "params": p}),
        None => json!({"key": key}),
    }
}

/// A whole number as an integer, anything else as it is: JSON the
/// TypeScript engine would print the same way.
pub(crate) fn num(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

/// Short quote for messages.
pub(crate) fn excerpt(text: &str, max: usize) -> String {
    let collapsed = js::collapse_spaces(text);
    let t = js::trim(&collapsed);
    if js::len(t) > max {
        format!("{}…", js::trim_end(js::clip(t, max - 1)))
    } else {
        t.to_string()
    }
}

/// The anchor of the file itself.
pub(crate) fn file_anchor() -> Value {
    json!({"kind": "file", "hash": ""})
}

fn key_part(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.as_f64().map_or_else(|| n.to_string(), js::number)),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Identity of the anchored element, for finding ids.
pub(crate) fn anchor_key(anchor: &Value) -> String {
    let get = |k: &str| anchor.get(k).filter(|v| !v.is_null());
    [
        key_part(get("kind")),
        key_part(get("tab")),
        key_part(get("story")),
        key_part(get("slideId")),
        key_part(get("sheetId")),
        key_part(get("id").or_else(|| get("index"))),
        key_part(get("start")),
        key_part(get("hash")),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(":")
}

/// What a finding is made from.
pub(crate) struct Found<'a> {
    pub rule: &'a str,
    pub category: &'a str,
    pub criterion: Value,
    pub status: &'a str,
    pub anchor: Value,
    pub params: Option<Value>,
    /// Message variant. Defaults to the status.
    pub variant: Option<&'a str>,
    pub node: Option<&'a Node>,
    pub slide: Option<f64>,
    pub fix: Option<Value>,
    pub can_mark_decorative: bool,
}

impl<'a> Found<'a> {
    pub(crate) fn new(
        rule: &'a str,
        category: &'a str,
        criterion: Value,
        status: &'a str,
        anchor: Value,
    ) -> Self {
        Found {
            rule,
            category,
            criterion,
            status,
            anchor,
            params: None,
            variant: None,
            node: None,
            slide: None,
            fix: None,
            can_mark_decorative: false,
        }
    }

    pub(crate) fn build(self) -> Value {
        let key = format!("rules.{}.{}", self.rule, self.variant.unwrap_or(self.status));
        let mut out = Map::new();
        out.insert("id".into(), json!(format!("{}/{}", self.rule, anchor_key(&self.anchor))));
        out.insert("rule".into(), json!(self.rule));
        out.insert("category".into(), json!(self.category));
        out.insert("criterion".into(), self.criterion);
        out.insert("status".into(), json!(self.status));
        out.insert("title".into(), msg(&format!("{key}.title"), self.params.as_ref()));
        out.insert("detail".into(), msg(&format!("{key}.detail"), self.params.as_ref()));
        out.insert("anchor".into(), self.anchor);
        if let Some(slide) = self
            .slide
            .or_else(|| self.node.and_then(|n| n.base().slide))
        {
            out.insert("slide".into(), num(slide));
        }
        if let Some(bounds) = self.node.and_then(|n| n.base().bounds.clone()) {
            out.insert("box".into(), bounds);
        }
        if let Some(fix) = self.fix {
            out.insert("fix".into(), fix);
        }
        if self.can_mark_decorative {
            out.insert("canMarkDecorative".into(), json!(true));
        }
        Value::Object(out)
    }
}

/// Steps for the author, because this client has no write.
pub(crate) fn guided(property: &str) -> Value {
    json!({"mode": "guided", "property": property, "expected": null})
}

/// A write when this client can do it on this element, otherwise guided
/// steps.
pub(crate) fn fix(
    ctx: &Ctx,
    property: &str,
    expected: Value,
    input: Value,
    node: Option<&Node>,
) -> Value {
    let locked = node.is_some_and(|n| n.base().locked.iter().any(|p| p == property));
    if !ctx.capabilities.can(property) || locked {
        return guided(property);
    }
    let mode = match input["kind"].as_str() {
        Some("text" | "select") => "assisted",
        _ => "direct",
    };
    json!({"mode": mode, "property": property, "input": input, "expected": expected})
}

// ── File ───────────────────────────────────────────────────────────────────

fn strip_extension(name: &str) -> String {
    let units: Vec<u16> = name.encode_utf16().collect();
    // The extension is ASCII, so the last dot that starts a match is enough.
    for (at, unit) in units.iter().enumerate().rev() {
        if *unit == u16::from(b'.') {
            let tail = String::from_utf16_lossy(&units[at..]);
            if extension()
                .prefix(&tail)
                .is_some_and(|end| end == units.len() - at)
            {
                return js::trim(&String::from_utf16_lossy(&units[..at])).to_string();
            }
            break;
        }
    }
    js::trim(name).to_string()
}

fn node_text(node: &Node) -> Option<&str> {
    match node {
        Node::Paragraph { text, .. } | Node::Shape { text, .. } => Some(text),
        _ => None,
    }
}

/// The title, else a short opening line, else the first heading.
fn suggest_title(nodes: &[Node]) -> String {
    let written: Vec<&Node> = nodes
        .iter()
        .filter(|n| node_text(n).is_some_and(|t| !js::blank(t)))
        .collect();
    let opening = written
        .iter()
        .copied()
        .find(|n| matches!(n, Node::Paragraph { .. }));
    let title_like = opening.filter(|n| {
        let t = js::trim(node_text(n).unwrap_or(""));
        js::len(t) <= 80 && !ends_like_a_sentence().test(t)
    });
    let first = written
        .iter()
        .copied()
        .find(|n| matches!(n, Node::Paragraph { role, .. } | Node::Shape { role, .. } if role == "title"))
        .or(title_like)
        .or_else(|| {
            written
                .iter()
                .copied()
                .find(|n| matches!(n, Node::Paragraph { level, .. } if *level > 0.0))
        });
    first
        .and_then(node_text)
        .map(|t| js::trim(t).to_string())
        .unwrap_or_default()
}

fn file_title(ctx: &Ctx) -> Vec<Value> {
    let doc = ctx.doc;
    let title = doc
        .properties
        .title
        .value()
        .map(|t| js::trim(t).to_string())
        .filter(|t| !t.is_empty());
    let name = strip_extension(&doc.file_name);
    // Google has no title apart from the file name, so there the name itself is judged.
    let title_is_name = doc.host.starts_with("google-");
    let proposal = fix(
        ctx,
        "fileTitle",
        json!(title.clone().unwrap_or_default()),
        json!({"kind": "text", "suggestion": suggest_title(&doc.nodes), "label": msg("fields.fileTitle", None)}),
        None,
    );
    let base = |status| Found::new("file-title", "fileTitle", sc_titled(), status, file_anchor());
    if doc.properties.title.unreadable() {
        return vec![
            Found {
                fix: Some(proposal),
                ..base("review")
            }
            .build(),
        ];
    }
    let Some(title) = title else {
        return vec![
            Found {
                fix: Some(proposal),
                ..base("fail")
            }
            .build(),
        ];
    };
    let params = Some(json!({"title": title}));
    if default_name().test(&title) {
        return vec![
            Found {
                variant: Some("default"),
                params,
                fix: Some(proposal),
                ..base("fail")
            }
            .build(),
        ];
    }
    let is_file_name = if title_is_name {
        looks_like_file_name().test(&title)
    } else {
        title == name || title == doc.file_name
    };
    if is_file_name {
        let status = if title_is_name { "warning" } else { "fail" };
        return vec![
            Found {
                variant: Some("fileName"),
                params,
                fix: Some(proposal),
                ..base(status)
            }
            .build(),
        ];
    }
    vec![
        Found {
            params,
            ..base("pass")
        }
        .build(),
    ]
}

fn language(ctx: &Ctx) -> Vec<Value> {
    let state = &ctx.doc.properties.language;
    let base = |status| Found::new("language", "language", sc_language(), status, file_anchor());
    if let Some(current) = state.value().filter(|l| !l.is_empty()) {
        return vec![
            Found {
                params: Some(json!({"language": current})),
                ..base("pass")
            }
            .build(),
        ];
    }
    let options: Vec<Value> = LANGUAGES
        .iter()
        .map(|l| json!({"value": l, "label": msg(&format!("languages.{l}"), None)}))
        .collect();
    vec![Found {
        variant: Some(if state.unreadable() { "unreadable" } else { "warning" }),
        fix: Some(fix(
            ctx,
            "language",
            Value::Null,
            json!({"kind": "select", "suggestion": "en", "label": msg("fields.language", None), "options": options}),
            None,
        )),
        ..base("warning")
    }
    .build()]
}

// ── Headings ───────────────────────────────────────────────────────────────

const MAX_HEADING_CHARS: usize = 80;
const LONG_DOCUMENT_WORDS: usize = 300;

/// A paragraph node, taken apart.
struct Para<'a> {
    node: &'a Node,
    text: &'a str,
    role: &'a str,
    level: f64,
    style: &'a str,
    in_list: bool,
    in_table: bool,
    runs: &'a [TextRun],
}

fn paragraphs<'a>(ctx: &'a Ctx) -> Vec<Para<'a>> {
    ctx.doc
        .nodes
        .iter()
        .filter_map(|node| match node {
            Node::Paragraph {
                text,
                role,
                level,
                style,
                in_list,
                in_table,
                runs,
                ..
            } => Some(Para {
                node,
                text,
                role,
                level: *level,
                style,
                in_list: *in_list,
                in_table: *in_table,
                runs,
            }),
            _ => None,
        })
        .collect()
}

/// The paragraphs that make up a document's outline: those of the main
/// text, one flow for each document tab. A header, footer or note repeats
/// or annotates the text; its paragraphs are neither headings of the
/// document nor its lists.
fn main_text<'a>(ctx: &'a Ctx) -> Vec<Vec<Para<'a>>> {
    let mut flows: Vec<Vec<Para<'a>>> = Vec::new();
    let mut tab: Option<&str> = None;
    for p in paragraphs(ctx) {
        let base = p.node.base();
        if !base.in_main_text() {
            continue;
        }
        if flows.is_empty() || base.tab.as_deref() != tab {
            flows.push(Vec::new());
        }
        tab = base.tab.as_deref();
        if let Some(flow) = flows.last_mut() {
            flow.push(p);
        }
    }
    flows
}

fn anchor_of(node: &Node) -> Value {
    node.base().anchor.clone()
}

fn heading_fix(ctx: &Ctx, p: &Para, suggested: f64) -> Value {
    let options: Vec<Value> = (1..=6)
        .map(|i| json!({"value": i.to_string(), "label": msg("fields.headingLevelOption", Some(&json!({"level": i})))}))
        .collect();
    fix(
        ctx,
        "heading",
        json!(p.style),
        json!({"kind": "select", "suggestion": js::number(suggested), "label": msg("fields.headingLevel", None), "options": options}),
        Some(p.node),
    )
}

/// The one value every run with text shares, `Some(None)` when they share
/// having none, `None` when they differ or there is no text.
fn dominant<T: PartialEq + Copy>(
    p: &Para,
    pick: impl Fn(&TextRun) -> Option<T>,
) -> Option<Option<T>> {
    let mut values = p.runs.iter().filter(|r| !js::blank(&r.text)).map(pick);
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

fn size_of(p: &Para) -> Option<f64> {
    dominant(p, |r| r.size.value().copied()).flatten()
}

fn is_bold(p: &Para) -> bool {
    dominant(p, |r| r.bold.value().copied()).flatten() == Some(true)
}

/// Character-weighted median size of body text.
fn body_size(all: &[&Para]) -> f64 {
    let mut sizes: Vec<(f64, f64)> = all
        .iter()
        .filter(|p| p.role == "body")
        .flat_map(|p| p.runs.iter())
        .filter_map(|r| Some((*r.size.value()?, js::len(&r.text) as f64)))
        .collect();
    sizes.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut left = sizes.iter().map(|s| s.1).sum::<f64>() / 2.0;
    for (size, n) in sizes {
        left -= n;
        if left <= 0.0 {
            return size;
        }
    }
    11.0
}

fn fake_heading(ctx: &Ctx) -> Vec<Value> {
    let every = main_text(ctx);
    let flows: Vec<Vec<&Para>> = every
        .iter()
        .map(|flow| flow.iter().filter(|p| !js::blank(p.text)).collect())
        .collect();
    let body = body_size(&flows.concat());
    let mut out = Vec::new();
    for all in &flows {
        let mut previous = 0.0;
        for (i, p) in all.iter().enumerate() {
            if p.level != 0.0 {
                previous = p.level;
            }
            if p.role != "body" || p.in_list || p.in_table {
                continue;
            }
            let text = js::trim(p.text);
            let Some(next) = all.get(i + 1) else {
                continue;
            };
            if js::len(text) > MAX_HEADING_CHARS
                || ends_like_a_sentence().test(text)
                || next.in_table
            {
                continue;
            }
            let size = size_of(p);
            let larger = size.is_some_and(|s| s >= body * 1.2);
            if !larger && !is_bold(p) {
                continue;
            }
            // A heading introduces something plainer than itself.
            if next.role == "body"
                && is_bold(next) == is_bold(p)
                && size_of(next).unwrap_or(body) >= size.unwrap_or(body)
            {
                continue;
            }
            let suggested = if previous == 0.0 {
                1.0
            } else if previous == 1.0 {
                2.0
            } else {
                previous
            };
            out.push(
                Found {
                    node: Some(p.node),
                    params: Some(
                        json!({"text": excerpt(text, 60), "size": size.map_or(json!(""), num)}),
                    ),
                    fix: Some(heading_fix(ctx, p, suggested)),
                    ..Found::new("fake-heading", "structure", sc_info(), "fail", anchor_of(p.node))
                }
                .build(),
            );
            previous = suggested;
        }
    }
    out
}

fn heading_levels(ctx: &Ctx) -> Vec<Value> {
    let mut out = Vec::new();
    // Each tab has an outline of its own.
    for flow in main_text(ctx) {
        let mut previous = 0.0;
        for p in flow.iter().filter(|p| p.level != 0.0 && !js::blank(p.text)) {
            let skipped = p.level > previous + 1.0;
            let params = Some(json!({
                "text": excerpt(p.text, 60), "level": num(p.level), "previous": num(previous), "expected": num(previous + 1.0),
            }));
            let base = |status| Found {
                node: Some(p.node),
                params: params.clone(),
                ..Found::new("heading-levels", "structure", sc_info(), status, anchor_of(p.node))
            };
            out.push(if skipped {
                Found {
                    variant: Some(if previous != 0.0 { "warning" } else { "first" }),
                    fix: Some(heading_fix(ctx, p, previous + 1.0)),
                    ..base("warning")
                }
                .build()
            } else {
                base("pass").build()
            });
            previous = p.level;
        }
    }
    out
}

fn no_headings(ctx: &Ctx) -> Vec<Value> {
    if ctx.doc.kind != "document" {
        return Vec::new();
    }
    let all: Vec<Para> = main_text(ctx).into_iter().flatten().collect();
    let words: usize = all.iter().map(|p| js::words(p.text)).sum();
    if words <= LONG_DOCUMENT_WORDS {
        return Vec::new();
    }
    let headings = all.iter().filter(|p| p.level != 0.0).count();
    vec![
        Found {
            params: Some(json!({"words": words, "headings": headings})),
            fix: (headings == 0).then(|| guided("heading")),
            ..Found::new(
                "no-headings",
                "structure",
                sc_headings(),
                if headings > 0 { "pass" } else { "warning" },
                file_anchor(),
            )
        }
        .build(),
    ]
}

// ── Lists ──────────────────────────────────────────────────────────────────

/// The marker an author typed by hand at the start of a paragraph.
pub fn list_marker(text: &str) -> Option<&'static str> {
    if bullet().test(text) {
        Some("bullet")
    } else if numbered().test(text) {
        Some("number")
    } else {
        None
    }
}

fn typed_list(ctx: &Ctx) -> Vec<Value> {
    let kind_of = |p: Option<&Para>| {
        p.filter(|p| !p.in_list && p.level == 0.0)
            .and_then(|p| list_marker(p.text))
    };
    let mut out = Vec::new();
    for all in main_text(ctx) {
        let mut i = 0;
        while i < all.len() {
            let kind = kind_of(all.get(i));
            let mut end = i + 1;
            while kind.is_some()
                && kind_of(all.get(end)) == kind
                && all[end].in_table == all[i].in_table
            {
                end += 1;
            }
            let items = &all[i..end];
            if let (Some(kind), true) = (kind, items.len() > 1) {
                let first = &items[0];
                let mut anchor = anchor_of(first.node);
                if let Some(map) = anchor.as_object_mut() {
                    map.insert("span".into(), json!(items.len()));
                    map.insert(
                        "hash".into(),
                        json!(js::content_hash(
                            std::iter::once("list").chain(items.iter().map(|p| p.text))
                        )),
                    );
                }
                out.push(
                    Found {
                        node: Some(first.node),
                        params: Some(
                            json!({"count": items.len(), "text": excerpt(first.text, 60)}),
                        ),
                        fix: Some(fix(
                            ctx,
                            "list",
                            Value::Null,
                            json!({"kind": "confirm", "value": kind, "label": msg(&format!("actions.list.{kind}"), None)}),
                            Some(first.node),
                        )),
                        ..Found::new("typed-list", "structure", sc_info(), "warning", anchor)
                    }
                    .build(),
                );
            }
            i = end;
        }
    }
    out
}

// ── Slides ─────────────────────────────────────────────────────────────────

fn title_of<'a>(ctx: &'a Ctx, slide: &SlideInfo) -> Option<(&'a Node, &'a str)> {
    let wanted = slide.title_node.as_deref()?;
    ctx.doc.nodes.iter().find_map(|n| match n {
        Node::Shape { base, text, .. } if base.id == wanted => Some((n, text.as_str())),
        _ => None,
    })
}

fn slide_title(ctx: &Ctx) -> Vec<Value> {
    let mut seen: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    ctx.doc
        .slides
        .iter()
        .map(|s| {
            let title = title_of(ctx, s);
            let text = title.map_or("", |(_, t)| js::trim(t));
            let lowered = js::lower(text);
            let first = seen.get(&lowered).copied();
            if !text.is_empty() && first.is_none() {
                seen.insert(lowered, s.number);
            }
            let params = Some(json!({"slide": num(s.number), "text": excerpt(text, 60), "first": num(first.unwrap_or(0.0))}));
            let base = |status| Found {
                slide: Some(s.number),
                node: title.map(|(n, _)| n),
                params: params.clone(),
                ..Found::new(
                    "slide-title",
                    "slides",
                    sc_headings(),
                    status,
                    title.map_or_else(|| s.anchor.clone(), |(n, _)| anchor_of(n)),
                )
            };
            let Some((node, raw)) = title else {
                return Found { variant: Some("absent"), fix: Some(guided("slideTitle")), ..base("fail") }.build();
            };
            let proposal = fix(
                ctx,
                "slideTitle",
                json!(raw),
                json!({"kind": "text", "suggestion": "", "label": msg("fields.slideTitle", None)}),
                Some(node),
            );
            if text.is_empty() {
                Found { fix: Some(proposal), ..base("fail") }.build()
            } else if first.is_some() {
                Found { fix: Some(proposal), ..base("warning") }.build()
            } else {
                base("pass").build()
            }
        })
        .collect()
}

/// Elements within this many points of each other start on the same row.
const ROW: f64 = 12.0;

/// Title first, then rows from top to bottom and left to right.
pub fn visual_order<'a>(
    elements: &[&'a SlideElement],
    title_id: Option<&str>,
) -> Vec<&'a SlideElement> {
    let rest: Vec<&SlideElement> = elements
        .iter()
        .copied()
        .filter(|e| Some(e.id.as_str()) != title_id)
        .collect();
    let sorted = if rest.iter().all(|e| e.bounds.is_some()) {
        let top = |e: &SlideElement| e.bounds.map_or(0.0, |b| b.top);
        let left = |e: &SlideElement| e.bounds.map_or(0.0, |b| b.left);
        let mut by_top = rest.clone();
        by_top.sort_by(|a, b| {
            top(a)
                .partial_cmp(&top(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut rows: Vec<Vec<&SlideElement>> = Vec::new();
        for e in by_top {
            match rows.last_mut() {
                Some(row) if top(e) - top(row[0]) <= ROW => row.push(e),
                _ => rows.push(vec![e]),
            }
        }
        rows.into_iter()
            .flat_map(|mut row| {
                row.sort_by(|a, b| {
                    left(a)
                        .partial_cmp(&left(b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                row
            })
            .collect()
    } else {
        rest
    };
    match elements
        .iter()
        .copied()
        .find(|e| Some(e.id.as_str()) == title_id)
    {
        Some(title) => std::iter::once(title).chain(sorted).collect(),
        None => sorted,
    }
}

/// Reading order is stacking order, so reordering shapes that overlap would
/// change the picture.
pub fn reorder_is_visible(from: &[&SlideElement], to: &[&SlideElement]) -> bool {
    let rank: std::collections::HashMap<&str, usize> = to
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), i))
        .collect();
    from.iter().enumerate().any(|(i, a)| {
        from[i + 1..].iter().any(|b| {
            let swapped = matches!((rank.get(a.id.as_str()), rank.get(b.id.as_str())), (Some(x), Some(y)) if x > y);
            swapped
                && match (a.bounds, b.bounds) {
                    (Some(x), Some(y)) => BoxPt::overlaps(&x, &y),
                    _ => true,
                }
        })
    })
}

fn reading_order(ctx: &Ctx) -> Vec<Value> {
    let mut out = Vec::new();
    for s in &ctx.doc.slides {
        let spoken: Vec<&SlideElement> = s.order.iter().filter(|e| !e.silent).collect();
        if spoken.len() < 2 {
            continue;
        }
        let title_id: Option<String> = title_of(ctx, s)
            .filter(|(_, text)| !js::blank(text))
            .and_then(|(node, _)| match node.base().anchor.get("id") {
                Some(Value::String(id)) => Some(id.clone()),
                Some(Value::Number(n)) => Some(n.to_string()),
                _ => None,
            });
        // Position of the title among what is read: 0 when there is none,
        // -1 when it has one that is not among the elements.
        let at: i64 = match &title_id {
            Some(id) => spoken
                .iter()
                .position(|e| &e.id == id)
                .map_or(-1, |p| p as i64),
            None => 0,
        };
        let target = visual_order(&spoken, title_id.as_deref());
        let differs = target.iter().zip(&spoken).any(|(a, b)| a.id != b.id);
        let params =
            Some(json!({"slide": num(s.number), "position": at + 1, "count": spoken.len()}));
        let base = |status| Found {
            slide: Some(s.number),
            params: params.clone(),
            ..Found::new("reading-order", "readingOrder", sc_sequence(), status, s.anchor.clone())
        };
        if !differs {
            out.push(base("pass").build());
            continue;
        }
        // Silent shapes keep their depth below everything that is read.
        let full: Vec<&SlideElement> = s
            .order
            .iter()
            .filter(|e| e.silent)
            .chain(target.iter().copied())
            .collect();
        let order: Vec<&SlideElement> = s.order.iter().collect();
        let proposal = if reorder_is_visible(&order, &full) {
            guided("readingOrder")
        } else {
            fix(
                ctx,
                "readingOrder",
                json!(s.order.iter().map(|e| e.id.as_str()).collect::<Vec<_>>()),
                json!({
                    "kind": "order",
                    "value": full.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
                    "label": msg("actions.readingOrder", None),
                    "preview": target.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(),
                }),
                None,
            )
        };
        out.push(
            Found {
                variant: Some(if at > 0 { "title" } else { "layout" }),
                fix: Some(proposal),
                ..base("warning")
            }
            .build(),
        );
    }
    out
}

// ── Images ─────────────────────────────────────────────────────────────────

fn alt_text(ctx: &Ctx) -> Vec<Value> {
    ctx.doc
        .nodes
        .iter()
        .filter_map(|n| match n {
            Node::Image { alt, name, .. } => Some((n, alt, name.as_deref(), None)),
            Node::Chart { alt, name, title, .. } => Some((n, alt, name.as_deref(), Some(title.as_deref().unwrap_or("")))),
            _ => None,
        })
        .map(|(n, alt, name, chart_title)| {
            let text = alt.value().map_or("", |t| js::trim(t));
            let mut params = json!({"alt": excerpt(text, 120), "name": name.unwrap_or("")});
            if let Some(title) = chart_title {
                params["chart"] = json!(excerpt(title, 60));
            }
            let base = |status| Found {
                node: Some(n),
                params: Some(params.clone()),
                ..Found::new("alt-text", "images", sc_non_text(), status, anchor_of(n))
            };
            if matches!(alt, State::Decorative) {
                return Found { variant: Some("decorative"), ..base("pass") }.build();
            }
            let proposal = |status| Found {
                fix: Some(fix(
                    ctx,
                    "altText",
                    json!(text),
                    json!({"kind": "text", "suggestion": "", "label": msg("fields.altText", None), "multiline": true}),
                    Some(n),
                )),
                can_mark_decorative: ctx.capabilities.can("decorative")
                    && !n.base().locked.iter().any(|p| p == "decorative"),
                ..base(status)
            };
            match alt {
                State::Unreadable => proposal("review").build(),
                State::Missing => proposal("fail").build(),
                _ if image_file_name().test(text) || placeholder_alt().test(text) => proposal("warning").build(),
                _ if generated_alt().test(text) => Found { variant: Some("generated"), ..proposal("warning") }.build(),
                _ => base("pass").build(),
            }
        })
        .collect()
}

// ── Tables ─────────────────────────────────────────────────────────────────

fn table_header(ctx: &Ctx) -> Vec<Value> {
    ctx.doc
        .nodes
        .iter()
        .filter_map(|n| match n {
            Node::Table { rows, columns, header_rows, cells, .. } if *rows != 1.0 && *columns != 1.0 => {
                Some((n, *rows, *columns, header_rows, cells))
            },
            _ => None,
        })
        .map(|(n, rows, columns, header_rows, cells)| {
            let first = cells.first().map(|row| row.join(", ")).unwrap_or_default();
            let params = Some(json!({"rows": num(rows), "columns": num(columns), "first": js::clip(&first, 80)}));
            let base = |status| Found {
                node: Some(n),
                params: params.clone(),
                ..Found::new("table-header", "tables", sc_info(), status, anchor_of(n))
            };
            if header_rows.unreadable() {
                Found { fix: Some(guided("headerRow")), ..base("review") }.build()
            } else if header_rows.value().is_some_and(|v| *v != 0.0) {
                base("pass").build()
            } else {
                Found {
                    fix: Some(fix(
                        ctx,
                        "headerRow",
                        json!(0),
                        json!({"kind": "confirm", "value": 1, "label": msg("actions.headerRow", None)}),
                        Some(n),
                    )),
                    ..base("fail")
                }
                .build()
            }
        })
        .collect()
}

fn table_structure(ctx: &Ctx) -> Vec<Value> {
    ctx.doc
        .nodes
        .iter()
        .filter_map(|n| {
            let Node::Table {
                rows,
                columns,
                merged,
                cells,
                ..
            } = n
            else {
                return None;
            };
            let total: usize = cells.iter().map(Vec::len).sum();
            let empty = cells.iter().flatten().filter(|c| js::blank(c)).count();
            let problem = if *rows == 1.0 || *columns == 1.0 {
                "layout"
            } else if merged.value() == Some(&true) {
                "merged"
            } else if empty > 0
                && (empty as f64 >= total as f64 / 4.0
                    || cells
                        .first()
                        .is_some_and(|row| row.iter().any(|c| js::blank(c))))
            {
                "empty"
            } else {
                return None;
            };
            Some(
                Found {
                    variant: Some(problem),
                    node: Some(n),
                    params: Some(
                        json!({"rows": num(*rows), "columns": num(*columns), "empty": empty}),
                    ),
                    ..Found::new("table-structure", "tables", sc_info(), "warning", anchor_of(n))
                }
                .build(),
            )
        })
        .collect()
}

// ── Contrast ───────────────────────────────────────────────────────────────

fn rgb(hex: &str) -> [f64; 3] {
    let units: Vec<u16> = hex.encode_utf16().collect();
    let channel = |i: usize| {
        let pair = units
            .get(i..i + 2)
            .map(String::from_utf16_lossy)
            .unwrap_or_default();
        // JavaScript's parseInt gives NaN for text that is not hex; a colour
        // the adapters produce always is.
        u8::from_str_radix(&pair, 16).map_or(f64::NAN, f64::from)
    };
    [channel(1), channel(3), channel(5)]
}

fn hex(rgb: [f64; 3]) -> String {
    // Math.round: halves go up.
    let c = |v: f64| (v + 0.5).floor().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", c(rgb[0]), c(rgb[1]), c(rgb[2]))
}

fn luminance(color: &str) -> f64 {
    let [r, g, b] = rgb(color).map(|v| {
        let s = v / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG contrast ratio of two `#rrggbb` colours.
pub fn contrast_ratio(a: &str, b: &str) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// WCAG large text: 18 pt, or 14 pt bold.
pub fn is_large_text(size: f64, bold: bool) -> bool {
    size >= 18.0 || (size >= 14.0 && bold)
}

/// The ratio a level requires.
pub fn required_ratio(level: &str, large: bool) -> f64 {
    match (level == "AAA", large) {
        (true, true) => 4.5,
        (true, false) => 7.0,
        (false, true) => 3.0,
        (false, false) => 4.5,
    }
}

/// The smallest shift of `text` towards black or white that reaches
/// `target`. Works on light and dark backgrounds. `None` when neither end
/// passes.
pub fn nearest_passing(text: &str, background: &str, target: f64) -> Option<String> {
    let from = rgb(text);
    let mut best: Option<(String, f64)> = None;
    for end in [0.0, 255.0] {
        let at = |t: f64| hex(from.map(|v| v + (end - v) * t));
        if contrast_ratio(&at(1.0), background) < target {
            continue;
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..12 {
            let mid = (lo + hi) / 2.0;
            if contrast_ratio(&at(mid), background) >= target {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        let color = at(hi);
        let shift: f64 = rgb(&color)
            .iter()
            .zip(from)
            .map(|(v, f)| (v - f).abs())
            .sum();
        // The first of two equal shifts wins, as a stable sort would have it.
        if best.as_ref().is_none_or(|(_, s)| shift < *s) {
            best = Some((color, shift));
        }
    }
    best.map(|(color, _)| color)
}

/// Rounded down to two places, so 4.496 is never shown as 4.50.
fn floor2(n: f64) -> String {
    format!("{:.2}", (n * 100.0).floor() / 100.0)
}

fn text_contrast(ctx: &Ctx) -> Vec<Value> {
    let criterion = || {
        if ctx.level == "AAA" {
            sc_contrast_enhanced()
        } else {
            sc_contrast()
        }
    };
    let mut out = Vec::new();
    let mut passed = 0u64;
    for node in &ctx.doc.nodes {
        let (Node::Paragraph { runs, .. } | Node::Shape { runs, .. }) = node else {
            continue;
        };
        for run in runs {
            if js::blank(&run.text) {
                continue;
            }
            let anchor = run
                .anchor
                .clone()
                .filter(|a| !a.is_null())
                .unwrap_or_else(|| anchor_of(node));
            let color = run.color.value().filter(|c| !c.is_empty());
            let background = run.background.value().filter(|c| !c.is_empty());
            let large = is_large_text(
                run.size.value().copied().unwrap_or(0.0),
                run.bold.value().copied().unwrap_or(false),
            );
            let required = required_ratio(ctx.level, large);
            let base = |status, anchor: Value| Found {
                node: Some(node),
                ..Found::new("text-contrast", "contrast", criterion(), status, anchor)
            };
            let (Some(color), Some(background)) = (color, background) else {
                out.push(
                    Found {
                        variant: Some(if color.is_some() {
                            "background"
                        } else {
                            "review"
                        }),
                        params: Some(
                            json!({"text": excerpt(&run.text, 60), "required": num(required)}),
                        ),
                        ..base("review", anchor)
                    }
                    .build(),
                );
                continue;
            };
            let ratio = contrast_ratio(color, background);
            if ratio >= required {
                passed += 1;
                continue;
            }
            let params = Some(json!({
                "text": excerpt(&run.text, 60), "color": color, "background": background,
                "required": num(required), "ratio": floor2(ratio),
            }));
            // An unknown size may be large text, which has a lower limit.
            let size_known = run.size.known() && run.bold.known();
            if !size_known && ratio >= required_ratio(ctx.level, true) {
                out.push(
                    Found {
                        variant: Some("size"),
                        params,
                        ..base("review", anchor)
                    }
                    .build(),
                );
                continue;
            }
            let proposal = nearest_passing(color, background, required).map(|to| {
                fix(
                    ctx,
                    "textColor",
                    json!(color),
                    json!({
                        "kind": "confirm", "value": to, "swatch": to,
                        "label": msg("actions.textColor", Some(&json!({"color": to, "ratio": floor2(contrast_ratio(&to, background))}))),
                    }),
                    Some(node),
                )
            });
            out.push(
                Found {
                    params,
                    fix: proposal,
                    ..base("fail", anchor)
                }
                .build(),
            );
        }
    }
    // One line for all passing text; a long file has thousands of runs.
    if passed > 0 {
        out.push(
            Found {
                params: Some(json!({"count": passed})),
                ..Found::new("text-contrast", "contrast", criterion(), "pass", file_anchor())
            }
            .build(),
        );
    }
    out
}

// ── Links ──────────────────────────────────────────────────────────────────

fn normalize_link(text: &str) -> String {
    let collapsed = js::collapse_spaces(text);
    let trimmed = collapsed.trim_end_matches(['.', '…', ':', '!', '?', '>', '»', '→']);
    js::lower(js::trim(trimmed))
}

fn link_text(ctx: &Ctx) -> Vec<Value> {
    let strict = ctx.level == "AAA";
    ctx.doc
        .nodes
        .iter()
        .filter_map(|n| match n {
            Node::Link { text, url, screen_tip, .. } => Some((n, text, url, screen_tip)),
            _ => None,
        })
        .map(|(n, raw, url, screen_tip)| {
            let text = js::trim(raw);
            let variant = if text.is_empty() {
                Some("empty")
            } else if bare_url().test(text) {
                Some("url")
            } else if VAGUE.contains(&normalize_link(text).as_str()) {
                Some("vague")
            } else {
                None
            };
            let base = |status| Found {
                node: Some(n),
                params: Some(json!({"text": excerpt(text, 60), "url": excerpt(url, 80)})),
                ..Found::new(
                    "link-text",
                    "links",
                    if strict { sc_link_only() } else { sc_link_in_context() },
                    status,
                    anchor_of(n),
                )
            };
            match variant {
                None => base("pass").build(),
                Some(variant) => {
                    // A ScreenTip never makes up for weak link text. It is named, so the author sees it was read and did not count.
                    let tip = js::trim(screen_tip.as_deref().unwrap_or(""));
                    let status = if strict || variant == "empty" { "fail" } else { "warning" };
                    let mut found = base(status);
                    if tip.is_empty() {
                        found.variant = Some(variant);
                    } else {
                        found.variant = Some(match variant {
                            "empty" => "emptyTip",
                            "url" => "urlTip",
                            _ => "vagueTip",
                        });
                        found.params = Some(json!({"text": excerpt(text, 60), "url": excerpt(url, 80), "screenTip": excerpt(tip, 60)}));
                    }
                    found.fix = Some(fix(
                        ctx,
                        "linkText",
                        json!(raw),
                        json!({"kind": "text", "suggestion": "", "label": msg("fields.linkText", None)}),
                        Some(n),
                    ));
                    found.build()
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_compiles() {
        for p in [
            extension(),
            default_name(),
            looks_like_file_name(),
            ends_like_a_sentence(),
            image_file_name(),
            placeholder_alt(),
            generated_alt(),
            bare_url(),
            bullet(),
            numbered(),
        ] {
            let _ = p.test("x");
        }
        assert!(default_name().test("Untitled document"));
        assert!(default_name().test("Presentación sin título 2"));
        assert!(!default_name().test("Budget 2027"));
        assert!(placeholder_alt().test("Picture 12") && placeholder_alt().test("ŞEKIL_3"));
        assert!(!placeholder_alt().test("Picture of a cat"));
    }

    #[test]
    fn contrast_matches_the_published_values() {
        assert_eq!(floor2(contrast_ratio("#000000", "#ffffff")), "21.00");
        assert_eq!(floor2(contrast_ratio("#767676", "#ffffff")), "4.54");
        assert_eq!(floor2(contrast_ratio("#777777", "#ffffff")), "4.47");
        let to = nearest_passing("#999999", "#ffffff", 4.5).unwrap();
        assert!(contrast_ratio(&to, "#ffffff") >= 4.5);
        assert_eq!(nearest_passing("#808080", "#808080", 21.5), None);
    }

    #[test]
    fn an_excerpt_never_ends_inside_a_character() {
        let text = format!("{}😀 tail that is long enough to be cut", "a".repeat(58));
        let cut = excerpt(&text, 60);
        assert_eq!(cut, format!("{}…", "a".repeat(58)));
        assert_eq!(strip_extension(" Plan.DOCX"), "Plan");
        assert_eq!(strip_extension("a.b.pptx"), "a.b");
        assert_eq!(strip_extension("notes.txt"), "notes.txt");
    }
}
