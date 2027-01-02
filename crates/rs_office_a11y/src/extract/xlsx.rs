// SPDX-License-Identifier: MIT OR Apache-2.0
//! Native structure and accessibility properties of a SpreadsheetML package:
//! sheets, cells with formulas and cached values kept apart, tables, merged
//! ranges, panes, hidden rows and columns, hyperlinks, drawings and names.

use std::collections::HashMap;

use serde_json::json;

use super::*;
use crate::xml::{ElemId, XmlDoc};

/// Cell nodes beyond this count are counted but not listed; a cell outside
/// the list is still reachable through [`cell_node`].
pub const MAX_CELL_NODES: usize = 20_000;

/// Parse an A1 cell reference into zero-based `(column, row)`.
pub fn parse_a1(reference: &str) -> Option<(u32, u32)> {
    let reference = reference.trim_start_matches('$');
    let letters = reference
        .bytes()
        .take_while(|b| b.is_ascii_alphabetic())
        .count();
    if letters == 0 || letters > 3 {
        return None;
    }
    let mut col = 0u32;
    for b in reference[..letters].bytes() {
        col = col * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1;
    }
    let row: u32 = reference[letters..].trim_start_matches('$').parse().ok()?;
    ((1..=1_048_576).contains(&row) && col <= 16_384).then(|| (col - 1, row - 1))
}

/// Parse an A1 range into zero-based `(col1, row1, col2, row2)`. A single
/// cell is a range of one.
pub fn parse_range(range: &str) -> Option<(u32, u32, u32, u32)> {
    let (a, b) = range.split_once(':').unwrap_or((range, range));
    let (c1, r1) = parse_a1(a)?;
    let (c2, r2) = parse_a1(b)?;
    Some((c1.min(c2), r1.min(r2), c1.max(c2), r1.max(r2)))
}

/// Write a zero-based `(column, row)` as an A1 reference.
pub fn to_a1(col: u32, row: u32) -> String {
    let mut letters = Vec::new();
    // One wider than the argument: the last column and row have a name too.
    let mut n = u64::from(col) + 1;
    while n > 0 {
        letters.push(b'A' + ((n - 1) % 26) as u8);
        n = (n - 1) / 26;
    }
    letters.reverse();
    format!("{}{}", String::from_utf8_lossy(&letters), u64::from(row) + 1)
}

/// One sheet of the workbook, in workbook order.
#[derive(Debug, Clone)]
pub struct SheetRef {
    /// Zero-based position.
    pub index: u32,
    /// Sheet name.
    pub name: String,
    /// `sheetId` attribute.
    pub sheet_id: String,
    /// Part name, absent for a sheet whose relationship is broken.
    pub part: Option<String>,
    /// `visible`, `hidden` or `veryHidden`.
    pub state: String,
    /// Relationship kind: `worksheet`, `chartsheet`, `dialogsheet`.
    pub kind: String,
}

/// The sheets of a workbook.
pub fn sheets(package: &Package, main: &str, workbook: &XmlDoc) -> Vec<SheetRef> {
    let rels = package.rels(main);
    let Some(list) = workbook.child(workbook.root(), ns::S, "sheets") else {
        return Vec::new();
    };
    workbook
        .children(list)
        .filter(|c| workbook.is(*c, ns::S, "sheet"))
        .enumerate()
        .map(|(index, s)| {
            let rel = workbook
                .attr(s, ns::R, "id")
                .and_then(|rid| rels.iter().find(|r| r.id == rid && !r.external));
            SheetRef {
                index: index as u32,
                name: workbook.attr(s, "", "name").unwrap_or_default(),
                sheet_id: workbook.attr(s, "", "sheetId").unwrap_or_default(),
                part: rel.map(|r| Package::resolve(main, &r.target)),
                state: workbook
                    .attr(s, "", "state")
                    .unwrap_or_else(|| "visible".to_string()),
                kind: rel.map(|r| r.kind().to_string()).unwrap_or_default(),
            }
        })
        .collect()
}

/// Shared strings in index order.
pub fn shared_strings(package: &Package, main: &str) -> Vec<String> {
    let Some(part) = package
        .rels(main)
        .into_iter()
        .find(|r| r.kind() == "sharedStrings")
        .map(|r| Package::resolve(main, &r.target))
    else {
        return Vec::new();
    };
    let Ok(doc) = package.xml(&part) else {
        return Vec::new();
    };
    doc.children(doc.root())
        .filter(|c| doc.is(*c, ns::S, "si"))
        .map(|si| string_item(&doc, si))
        .collect()
}

/// Text of a string item: its own `t` and the `t` of each rich-text run,
/// phonetic runs left out.
pub fn string_item(doc: &XmlDoc, si: ElemId) -> String {
    let mut out = String::new();
    for c in doc.children(si) {
        match doc.local(c) {
            "t" => out.push_str(&doc.text(c)),
            "r" => {
                if let Some(t) = doc.child(c, ns::S, "t") {
                    out.push_str(&doc.text(t));
                }
            },
            _ => {},
        }
    }
    out
}

#[derive(Debug, Default)]
struct CellStyles {
    fonts: Vec<(Option<String>, bool, bool)>,
    fills: Vec<Option<String>>,
    xfs: Vec<(usize, usize)>,
}

const THEME_ORDER: &[&str] = &[
    "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

/// The colour an `rgb` attribute states, as six upper-case hex digits: the
/// attribute holds six, or eight with the alpha first. Anything else is not
/// a colour.
pub fn rgb_hex(rgb: &str) -> Option<String> {
    if !rgb.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match rgb.len() {
        8 => Some(rgb[2..].to_uppercase()),
        6 => Some(rgb.to_uppercase()),
        _ => None,
    }
}

fn color_of(doc: &XmlDoc, e: ElemId, theme: &HashMap<String, String>) -> (Option<String>, bool) {
    if let Some(rgb) = doc.attr(e, "", "rgb") {
        return (rgb_hex(&rgb), false);
    }
    if let Some(index) = doc
        .attr(e, "", "theme")
        .and_then(|t| t.parse::<usize>().ok())
    {
        let tinted = doc
            .attr(e, "", "tint")
            .is_some_and(|t| t.parse::<f64>().is_ok_and(|v| v != 0.0));
        return (
            THEME_ORDER
                .get(index)
                .and_then(|slot| theme.get(*slot))
                .cloned(),
            tinted,
        );
    }
    (None, false)
}

fn cell_styles(package: &Package, main: &str) -> CellStyles {
    let mut out = CellStyles::default();
    let rels = package.rels(main);
    let theme = rels
        .iter()
        .find(|r| r.kind() == "theme")
        .map(|r| theme_colors(package, &Package::resolve(main, &r.target)))
        .unwrap_or_default();
    let Some(part) = rels
        .iter()
        .find(|r| r.kind() == "styles")
        .map(|r| Package::resolve(main, &r.target))
    else {
        return out;
    };
    let Ok(doc) = package.xml(&part) else {
        return out;
    };
    let root = doc.root();
    if let Some(fonts) = doc.child(root, ns::S, "fonts") {
        for f in doc.children(fonts).filter(|c| doc.is(*c, ns::S, "font")) {
            let (color, tinted) = doc
                .child(f, ns::S, "color")
                .map(|c| color_of(&doc, c, &theme))
                .unwrap_or((None, false));
            let bold = doc
                .child(f, ns::S, "b")
                .is_some_and(|b| truthy(doc.attr(b, "", "val"), true));
            out.fonts.push((color, bold, tinted));
        }
    }
    if let Some(fills) = doc.child(root, ns::S, "fills") {
        for f in doc.children(fills).filter(|c| doc.is(*c, ns::S, "fill")) {
            let pattern = doc.child(f, ns::S, "patternFill");
            let solid =
                pattern.is_some_and(|p| doc.attr(p, "", "patternType").as_deref() == Some("solid"));
            let color = pattern
                .filter(|_| solid)
                .and_then(|p| doc.child(p, ns::S, "fgColor"))
                .and_then(|c| color_of(&doc, c, &theme).0);
            out.fills.push(color);
        }
    }
    if let Some(xfs) = doc.child(root, ns::S, "cellXfs") {
        for xf in doc.children(xfs).filter(|c| doc.is(*c, ns::S, "xf")) {
            let n = |a: &str| {
                doc.attr(xf, "", a)
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0)
            };
            out.xfs.push((n("fontId"), n("fillId")));
        }
    }
    out
}

/// What one `c` element holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CellData {
    /// A1 reference.
    pub reference: String,
    /// `t` attribute; `n` when absent.
    pub cell_type: String,
    /// Formula text, when the cell has a formula.
    pub formula: Option<String>,
    /// Whether the formula element is shared or an array formula.
    pub formula_kind: Option<String>,
    /// The value as the file stores it: a cached result for a formula.
    pub raw: Option<String>,
    /// The text a reader sees for a string cell; `raw` otherwise.
    pub text: Option<String>,
    /// `s` attribute.
    pub style: Option<usize>,
}

/// Read one `c` element.
pub fn cell_data(doc: &XmlDoc, c: ElemId, strings: &[String]) -> CellData {
    let cell_type = doc.attr(c, "", "t").unwrap_or_else(|| "n".to_string());
    let f = doc.child(c, ns::S, "f");
    let raw = doc.child(c, ns::S, "v").map(|v| doc.text(v));
    let text = match cell_type.as_str() {
        "s" => raw
            .as_deref()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .and_then(|i| strings.get(i).cloned()),
        "inlineStr" => doc.child(c, ns::S, "is").map(|is| string_item(doc, is)),
        _ => raw.clone(),
    };
    CellData {
        reference: doc.attr(c, "", "r").unwrap_or_default(),
        cell_type,
        formula: f.map(|f| doc.text(f)),
        formula_kind: f.and_then(|f| doc.attr(f, "", "t")),
        raw,
        text,
        style: doc.attr(c, "", "s").and_then(|s| s.parse().ok()),
    }
}

fn cell_to_node(
    part: &str,
    doc: &XmlDoc,
    c: ElemId,
    data: &CellData,
    sheet: &SheetRef,
    styles: &CellStyles,
) -> Node {
    let text = data.text.clone().unwrap_or_default();
    let native = ("c/@r", data.reference.as_str(), true);
    let mut n = node(
        format!("{part}#{}", data.reference),
        NodeKind::Cell,
        source(
            part,
            doc,
            c,
            Some(native),
            &format!("{}|{}", data.formula.as_deref().unwrap_or(""), text),
        ),
    );
    n.context.sheet = Some(sheet.index);
    n.context.sheet_name = Some(sheet.name.clone());
    n.context.range = Some(data.reference.clone());
    set_text(&mut n, &text);
    prop(&mut n, "cellType", data.cell_type.clone());
    if let Some(f) = &data.formula {
        prop(&mut n, "formula", f.clone());
        prop(&mut n, "cachedValue", data.raw.clone());
        if let Some(kind) = &data.formula_kind {
            prop(&mut n, "formulaKind", kind.clone());
        }
    }
    if let Some((font, fill)) = data.style.and_then(|s| styles.xfs.get(s)) {
        if let Some((color, bold, tinted)) = styles.fonts.get(*font) {
            if let Some(color) = color {
                prop(&mut n, "fontColor", color.clone());
            }
            if *bold {
                prop(&mut n, "bold", true);
            }
            if *tinted {
                prop(&mut n, "fontColorTinted", true);
            }
        }
        if let Some(Some(fill)) = styles.fills.get(*fill) {
            prop(&mut n, "fill", fill.clone());
        }
    }
    n.capabilities = vec![match (&data.formula, data.cell_type.as_str()) {
        (Some(_), _) => cannot(
            "set_text",
            "the cell holds a formula; formula editing is unavailable because recalculation is not supported",
        ),
        (None, "s" | "inlineStr" | "str" | "n") => can("set_text"),
        (None, other) => cannot("set_text", &format!("cells of type '{other}' are not edited")),
    }];
    n
}

/// Read a single cell of a sheet as a node, whether or not the snapshot lists
/// it. Returns `None` when the sheet has no element for the cell.
pub fn cell_node(package: &Package, sheet_index: u32, reference: &str) -> Option<Node> {
    let main = package.main_part()?;
    let workbook = package.xml(&main).ok()?;
    let sheet = sheets(package, &main, &workbook)
        .into_iter()
        .find(|s| s.index == sheet_index)?;
    let part = sheet.part.clone()?;
    let doc = package.xml(&part).ok()?;
    let data = doc.child(doc.root(), ns::S, "sheetData")?;
    let wanted = reference.to_ascii_uppercase();
    let cell = doc
        .descendants(data)
        .find(|c| doc.is(*c, ns::S, "c") && doc.attr(*c, "", "r").is_some_and(|r| r == wanted))?;
    let strings = shared_strings(package, &main);
    let styles = cell_styles(package, &main);
    Some(cell_to_node(
        &part,
        &doc,
        cell,
        &cell_data(&doc, cell, &strings),
        &sheet,
        &styles,
    ))
}

/// Extract a SpreadsheetML package.
pub fn extract(package: &Package, b: &mut Builder) -> Result<()> {
    let Some(main) = package.main_part() else {
        return Ok(());
    };
    let Some(workbook) = b.xml(&main) else {
        return Ok(());
    };
    b.interpreted(&main);
    let strings = shared_strings(package, &main);
    let styles = cell_styles(package, &main);
    for rel in package.rels(&main) {
        if matches!(rel.kind(), "sharedStrings" | "styles") && !rel.external {
            b.interpreted(&Package::resolve(&main, &rel.target));
        }
        if matches!(rel.kind(), "externalLink" | "pivotCacheDefinition" | "vbaProject") {
            b.gap(
                "xlsx-unread-feature",
                format!("{} is preserved but not read", rel.kind()),
                Some(&Package::resolve(&main, &rel.target)),
            );
        }
    }
    let all = sheets(package, &main, &workbook);
    let mut budget = MAX_CELL_NODES;
    for sheet in &all {
        let Some(part) = &sheet.part else {
            b.gap("xlsx-missing-sheet", format!("the sheet '{}' has no part", sheet.name), None);
            continue;
        };
        if sheet.kind != "worksheet" {
            b.gap(
                "xlsx-non-worksheet",
                format!(
                    "the sheet '{}' is a {}; it is preserved but not read",
                    sheet.name, sheet.kind
                ),
                Some(part),
            );
            continue;
        }
        let Some(doc) = b.xml(part) else { continue };
        b.interpreted(part);
        worksheet(package, b, &doc, part, sheet, &strings, &styles, &mut budget);
    }
    if let Some(names) = workbook.child(workbook.root(), ns::S, "definedNames") {
        for (index, name) in workbook
            .children(names)
            .filter(|c| workbook.is(*c, ns::S, "definedName"))
            .enumerate()
            .take(500)
        {
            let label = workbook.attr(name, "", "name").unwrap_or_default();
            let text = workbook.text(name);
            let mut n = node(
                format!("{main}#name:{label}:{index}"),
                NodeKind::DefinedName,
                source(&main, &workbook, name, Some(("definedName/@name", &label, true)), &text),
            );
            n.semantics.name = Some(label);
            if let Some(local) = workbook
                .attr(name, "", "localSheetId")
                .and_then(|v| v.parse::<u32>().ok())
            {
                n.context.sheet = Some(local);
            }
            set_text(&mut n, &text);
            b.push(n, None);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn worksheet(
    package: &Package,
    b: &mut Builder,
    doc: &XmlDoc,
    part: &str,
    sheet: &SheetRef,
    strings: &[String],
    styles: &CellStyles,
    budget: &mut usize,
) {
    let root = doc.root();
    let rels = package.rels(part);
    let mut s = node(
        part.to_string(),
        NodeKind::Sheet,
        source(part, doc, root, Some(("sheet/@sheetId", &sheet.sheet_id, true)), &sheet.name),
    );
    s.context.sheet = Some(sheet.index);
    s.context.sheet_name = Some(sheet.name.clone());
    s.semantics.name = Some(sheet.name.clone());
    if sheet.state != "visible" {
        s.semantics.hidden = Some(true);
        prop(&mut s, "state", sheet.state.clone());
    }
    if let Some(dim) = doc
        .child(root, ns::S, "dimension")
        .and_then(|d| doc.attr(d, "", "ref"))
    {
        s.context.range = Some(dim);
    }
    let pane = doc.path(root, ns::S, &["sheetViews", "sheetView", "pane"]);
    let frozen = pane.is_some_and(|p| {
        doc.attr(p, "", "state")
            .is_some_and(|st| st.starts_with("frozen"))
    });
    let split = |a: &str| {
        pane.filter(|_| frozen)
            .and_then(|p| doc.attr(p, "", a))
            .and_then(|v| v.parse::<f64>().ok())
            .map_or(0, |v| v as u64)
    };
    prop(&mut s, "frozenColumns", split("xSplit"));
    prop(&mut s, "frozenRows", split("ySplit"));
    let mut hidden_cols: Vec<[u32; 2]> = Vec::new();
    if let Some(cols) = doc.child(root, ns::S, "cols") {
        for col in doc
            .children(cols)
            .filter(|c| doc.is(*c, ns::S, "col") && truthy(doc.attr(*c, "", "hidden"), false))
        {
            let n = |a: &str| {
                doc.attr(col, "", a)
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1)
            };
            hidden_cols.push([
                n("min").saturating_sub(1),
                n("max").min(16_384).saturating_sub(1),
            ]);
        }
    }
    let sheet_id = b.push(s, None);

    let mut hidden_rows: Vec<u32> = Vec::new();
    let mut cells = 0u64;
    let mut formulas = 0u64;
    let mut listed = 0u64;
    let mut first_row: Vec<String> = Vec::new();
    if let Some(data) = doc.child(root, ns::S, "sheetData") {
        for row in doc.children(data).filter(|r| doc.is(*r, ns::S, "row")) {
            let row_number = doc.attr(row, "", "r").and_then(|r| r.parse::<u32>().ok());
            if truthy(doc.attr(row, "", "hidden"), false) {
                if let Some(r) = row_number {
                    hidden_rows.push(r.saturating_sub(1));
                }
            }
            for c in doc.children(row).filter(|c| doc.is(*c, ns::S, "c")) {
                let data = cell_data(doc, c, strings);
                if data.formula.is_none() && data.raw.is_none() && data.text.is_none() {
                    continue;
                }
                cells += 1;
                if data.formula.is_some() {
                    formulas += 1;
                }
                if row_number == Some(1) && first_row.len() < 32 {
                    first_row.push(data.text.clone().unwrap_or_default());
                }
                if *budget > 0 {
                    *budget -= 1;
                    listed += 1;
                    b.push(cell_to_node(part, doc, c, &data, sheet, styles), Some(&sheet_id));
                }
            }
        }
    }
    if listed < cells {
        b.gap(
            "xlsx-cell-list-capped",
            format!(
                "the sheet '{}' has {cells} cells with content; {listed} are listed",
                sheet.name
            ),
            Some(part),
        );
    }

    let mut merges = 0u64;
    if let Some(list) = doc.child(root, ns::S, "mergeCells") {
        for m in doc
            .children(list)
            .filter(|c| doc.is(*c, ns::S, "mergeCell"))
        {
            let Some(reference) = doc.attr(m, "", "ref") else {
                continue;
            };
            merges += 1;
            let mut n = node(
                format!("{part}#merge:{reference}"),
                NodeKind::MergedRange,
                source(part, doc, m, Some(("mergeCell/@ref", &reference, true)), ""),
            );
            n.context.sheet = Some(sheet.index);
            n.context.sheet_name = Some(sheet.name.clone());
            n.context.range = Some(reference);
            n.capabilities = vec![cannot(
                "unmerge",
                "unmerging moves no data but changes layout; it is left to the author",
            )];
            b.push(n, Some(&sheet_id));
        }
    }
    if let Some(list) = doc.child(root, ns::S, "hyperlinks") {
        for h in doc
            .children(list)
            .filter(|c| doc.is(*c, ns::S, "hyperlink"))
        {
            let Some(reference) = doc.attr(h, "", "ref") else {
                continue;
            };
            let target = doc
                .attr(h, ns::R, "id")
                .and_then(|rid| rels.iter().find(|r| r.id == rid).map(|r| r.target.clone()))
                .or_else(|| doc.attr(h, "", "location").map(|l| format!("#{l}")));
            let cell_text = b
                .node_mut(&format!("{part}#{}", reference.split(':').next().unwrap_or("")))
                .and_then(|c| c.text.clone());
            let text = cell_text
                .or_else(|| doc.attr(h, "", "display"))
                .unwrap_or_default();
            let mut n = node(
                format!("{part}#link:{reference}"),
                NodeKind::Hyperlink,
                source(part, doc, h, Some(("hyperlink/@ref", &reference, true)), &text),
            );
            n.context.sheet = Some(sheet.index);
            n.context.sheet_name = Some(sheet.name.clone());
            n.context.range = Some(reference);
            set_text(&mut n, &text);
            n.semantics.link_target = target;
            n.semantics.title = doc.attr(h, "", "tooltip");
            n.capabilities = vec![can("set_hyperlink_tooltip")];
            b.push(n, Some(&sheet_id));
        }
    }
    let mut tables = 0u64;
    if let Some(list) = doc.child(root, ns::S, "tableParts") {
        for tp in doc
            .children(list)
            .filter(|c| doc.is(*c, ns::S, "tablePart"))
        {
            let Some(table_part) = doc
                .attr(tp, ns::R, "id")
                .and_then(|rid| rels.iter().find(|r| r.id == rid))
                .map(|r| Package::resolve(part, &r.target))
            else {
                continue;
            };
            let Some(tdoc) = b.xml(&table_part) else {
                continue;
            };
            b.interpreted(&table_part);
            tables += 1;
            let troot = tdoc.root();
            let name = tdoc
                .attr(troot, "", "displayName")
                .or_else(|| tdoc.attr(troot, "", "name"))
                .unwrap_or_default();
            let mut n = node(
                table_part.clone(),
                NodeKind::SheetTable,
                source(
                    &table_part,
                    &tdoc,
                    troot,
                    tdoc.attr(troot, "", "id")
                        .as_deref()
                        .map(|i| ("table/@id", i, true)),
                    &name,
                ),
            );
            n.context.sheet = Some(sheet.index);
            n.context.sheet_name = Some(sheet.name.clone());
            n.context.range = tdoc.attr(troot, "", "ref");
            n.semantics.name = Some(name);
            let header_rows = tdoc
                .attr(troot, "", "headerRowCount")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1);
            n.semantics.header_row = Some(header_rows > 0);
            let columns: Vec<String> = tdoc
                .child(troot, ns::S, "tableColumns")
                .map(|cols| {
                    tdoc.children(cols)
                        .filter_map(|c| tdoc.attr(c, "", "name"))
                        .collect()
                })
                .unwrap_or_default();
            prop(&mut n, "columns", columns);
            prop(
                &mut n,
                "totalsRowCount",
                tdoc.attr(troot, "", "totalsRowCount")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0),
            );
            n.capabilities = vec![cannot(
                "set_table_header_row",
                "turning a header row on changes the table's range, column names and every structured reference to it",
            )];
            b.push(n, Some(&sheet_id));
        }
    }
    let mut drawings = 0u64;
    if let Some(drawing_part) = doc
        .child(root, ns::S, "drawing")
        .and_then(|d| doc.attr(d, ns::R, "id"))
        .and_then(|rid| rels.iter().find(|r| r.id == rid))
        .map(|r| Package::resolve(part, &r.target))
    {
        if let Some(ddoc) = b.xml(&drawing_part) {
            b.interpreted(&drawing_part);
            drawings = drawing(package, b, &ddoc, &drawing_part, sheet, &sheet_id);
        }
    }
    if doc.child(root, ns::S, "legacyDrawing").is_some() {
        b.gap(
            "xlsx-legacy-drawing",
            format!("comments or legacy shapes on '{}' are preserved but not read", sheet.name),
            Some(part),
        );
    }
    if let Some(s) = b.node_mut(&sheet_id) {
        prop(s, "cells", cells);
        prop(s, "formulas", formulas);
        prop(s, "mergedRanges", merges);
        prop(s, "tables", tables);
        prop(s, "drawings", drawings);
        prop(s, "hiddenRows", hidden_rows.iter().take(200).copied().collect::<Vec<u32>>());
        prop(s, "hiddenRowCount", hidden_rows.len() as u64);
        prop(s, "hiddenColumns", json!(hidden_cols));
        prop(s, "firstRow", first_row);
        s.capabilities = vec![can("rename_sheet")];
    }
}

fn drawing(
    package: &Package,
    b: &mut Builder,
    doc: &XmlDoc,
    part: &str,
    sheet: &SheetRef,
    sheet_id: &str,
) -> u64 {
    let rels = package.rels(part);
    let mut counts: HashMap<String, u32> = HashMap::new();
    for e in doc
        .descendants(doc.root())
        .filter(|e| doc.is(*e, ns::XDR, "cNvPr"))
    {
        if let Some(id) = doc.attr(e, "", "id") {
            *counts.entry(id).or_default() += 1;
        }
    }
    let mut total = 0u64;
    for (index, anchor) in doc
        .children(doc.root())
        .filter(|c| doc.ns(*c) == ns::XDR && doc.local(*c).ends_with("Anchor"))
        .enumerate()
    {
        let Some(object) = doc
            .children(anchor)
            .find(|c| {
                doc.ns(*c) == ns::XDR
                    && matches!(doc.local(*c), "pic" | "sp" | "graphicFrame" | "grpSp" | "cxnSp")
            })
            .or_else(|| {
                doc.child(anchor, ns::MC, "AlternateContent")
                    .and_then(|ac| doc.child(ac, ns::MC, "Choice"))
                    .and_then(|ch| doc.children(ch).find(|c| doc.ns(*c) == ns::XDR))
            })
        else {
            continue;
        };
        let Some(cnv) = doc
            .children(object)
            .find(|c| doc.local(*c).starts_with("nv"))
            .and_then(|nv| doc.child(nv, ns::XDR, "cNvPr"))
        else {
            continue;
        };
        total += 1;
        let props = drawing_props(doc, cnv);
        let uri = doc
            .path(object, ns::A, &["graphic", "graphicData"])
            .and_then(|g| doc.attr(g, "", "uri"))
            .unwrap_or_default();
        let kind = match doc.local(object) {
            "pic" => NodeKind::Image,
            "grpSp" => NodeKind::Group,
            "cxnSp" => NodeKind::Connector,
            "graphicFrame" if uri.ends_with("/chart") => NodeKind::Chart,
            "graphicFrame" => NodeKind::GraphicFrame,
            _ => NodeKind::Shape,
        };
        let unique = props.id.as_ref().is_some_and(|i| counts.get(i) == Some(&1));
        let native = props.id.as_deref().map(|i| ("xdr:cNvPr/@id", i, unique));
        let mut n = node(
            format!("{part}#a{index}"),
            kind,
            source(part, doc, cnv, native, props.descr.as_deref().unwrap_or("")),
        );
        n.context.sheet = Some(sheet.index);
        n.context.sheet_name = Some(sheet.name.clone());
        n.context.anchor_index = Some(index as u32);
        let marker = |local: &str| {
            let m = doc.child(anchor, ns::XDR, local)?;
            let n = |a: &str| {
                doc.child(m, ns::XDR, a)
                    .map(|e| doc.text(e))
                    .and_then(|v| v.trim().parse::<u32>().ok())
            };
            Some((n("col")?, n("row")?))
        };
        if let Some((fc, fr)) = marker("from") {
            let (tc, tr) = marker("to").unwrap_or((fc, fr));
            n.context.anchor_cells = Some([fc, fr, tc, tr]);
            n.context.range = Some(format!("{}:{}", to_a1(fc, fr), to_a1(tc, tr)));
        }
        prop(&mut n, "anchorType", doc.local(anchor).to_string());
        apply_drawing(&mut n, &props);
        if kind == NodeKind::Chart {
            let chart_part = doc
                .descendants(object)
                .find(|e| doc.is(*e, ns::C, "chart"))
                .and_then(|c| doc.attr(c, ns::R, "id"))
                .and_then(|rid| rels.iter().find(|r| r.id == rid))
                .map(|r| Package::resolve(part, &r.target));
            if let Some(chart_part) = chart_part {
                if let Ok(cdoc) = package.xml(&chart_part) {
                    let title = cdoc.path(cdoc.root(), ns::C, &["chart", "title"]).map(|t| {
                        cdoc.descendants(t)
                            .filter(|e| cdoc.is(*e, ns::A, "t"))
                            .map(|e| cdoc.text(e))
                            .collect::<String>()
                    });
                    prop(&mut n, "chartTitle", title.filter(|t| !t.is_empty()));
                }
                prop(&mut n, "chartPart", chart_part);
            }
        }
        if let Some(body) = doc.child(object, ns::XDR, "txBody") {
            set_text(&mut n, &drawingml_text(doc, body));
        }
        if kind == NodeKind::Group {
            prop(
                &mut n,
                "groupedObjects",
                doc.descendants(object)
                    .filter(|e| doc.is(*e, ns::XDR, "cNvPr"))
                    .count()
                    .saturating_sub(1) as u64,
            );
        }
        n.capabilities = vec![can("set_alt_text"), can("set_decorative")];
        b.push(n, Some(sheet_id));
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_references_convert_both_ways() {
        assert_eq!(parse_a1("A1"), Some((0, 0)));
        assert_eq!(parse_a1("$AB$12"), Some((27, 11)));
        assert_eq!(parse_a1("XFD1048576"), Some((16_383, 1_048_575)));
        assert_eq!(parse_a1("XFE1"), None);
        assert_eq!(parse_a1("A0"), None);
        assert_eq!(parse_a1("12"), None);
        assert_eq!(to_a1(27, 11), "AB12");
        assert_eq!(to_a1(u32::MAX, u32::MAX), "MWLQKWV4294967296");
        assert_eq!(parse_range("B2:A1"), Some((0, 0, 1, 1)));
    }
}
