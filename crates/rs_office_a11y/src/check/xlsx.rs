// SPDX-License-Identifier: MIT OR Apache-2.0
//! The SpreadsheetML rule profile. A workbook is navigated by sheets, tables,
//! ranges and cells; nothing here asks it for headings or a reading order.

use serde_json::{Value, json};

use super::*;

const SHEET_NAME: Rule = Rule {
    id: "xlsx.sheet.name",
    version: 1,
    title: "Sheets have descriptive names",
    description: "No sheet keeps a default name such as Sheet1.",
    wcag: &[("2.4.6", "Headings and Labels", "requirement")],
    fixes: &["rename_sheet"],
    limitation: Some("Whether a name describes the sheet's content is not judged."),
};
const SHEET_EMPTY: Rule = Rule {
    id: "xlsx.sheet.empty",
    version: 1,
    title: "No empty sheets",
    description: "Sheets with no cells, tables or drawings are listed for review.",
    wcag: &[("2.4.6", "Headings and Labels", "impact")],
    fixes: &[],
    limitation: None,
};
const TABLE_HEADER: Rule = Rule {
    id: "xlsx.table.header-row",
    version: 1,
    title: "Data is in tables with header rows",
    description: "Defined tables have a header row; sheets that hold a block of data with no defined table are listed for review.",
    wcag: &[("1.3.1", "Info and Relationships", "requirement")],
    fixes: &[],
    limitation: Some(
        "Ranges are never converted into tables here, and a header row is never switched on: both change ranges, names and structured references.",
    ),
};
const MERGED: Rule = Rule {
    id: "xlsx.cells.merged",
    version: 1,
    title: "Merged cells are reviewed",
    description: "Merged ranges are listed: they change how a screen reader announces position and can hide data.",
    wcag: &[("1.3.1", "Info and Relationships", "impact")],
    fixes: &[],
    limitation: Some("Cells are never unmerged here."),
};
const ALT: Rule = Rule {
    id: "xlsx.object.alt-text",
    version: 1,
    title: "Charts, pictures and shapes have alternative text",
    description: "Every drawing object on a sheet has a description, or is marked decorative.",
    wcag: &[("1.1.1", "Non-text Content", "requirement")],
    fixes: &["set_alt_text", "set_decorative"],
    limitation: Some(
        "Whether a description conveys what a chart shows is not judged. Objects inside a group are covered by the group.",
    ),
};
const LINKS: Rule = Rule {
    id: "xlsx.link.text",
    version: 1,
    title: "Hyperlinks are understandable",
    description: "A hyperlink cell has text, and a link shown as a bare address has a ScreenTip.",
    wcag: &[("2.4.4", "Link Purpose (In Context)", "requirement")],
    fixes: &["set_hyperlink_tooltip"],
    limitation: None,
};
const TITLE: Rule = Rule {
    id: "xlsx.metadata.title",
    version: 1,
    title: "The workbook has a title",
    description: "The title property in the package's core properties is set.",
    wcag: &[("2.4.2", "Page Titled", "requirement")],
    fixes: &["set_title"],
    limitation: None,
};
const CONTRAST: Rule = Rule {
    id: "xlsx.cell.contrast",
    version: 1,
    title: "Cell text has enough contrast",
    description: "A cell's font colour against its fill meets 4.5:1.",
    wcag: &[("1.4.3", "Contrast (Minimum)", "requirement")],
    fixes: &[],
    limitation: Some(
        "Only the font colour and solid fill of the cell's own style are resolved. Conditional formatting, table styles, tinted theme colours and font size are not, so large text is held to the stricter ratio.",
    ),
};

fn default_sheet_name(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    [
        "sheet", "tabelle", "feuil", "hoja", "planilha", "blad", "foglio", "лист", "arkusz",
        "sayfa",
    ]
    .iter()
    .any(|stem| {
        lower
            .strip_prefix(stem)
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
    })
}

pub(super) fn run(ctx: &mut Ctx) {
    let snap = ctx.snap;
    let sheets: Vec<&Node> = snap
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Sheet)
        .collect();
    let count = |sheet: &Node, key: &str| sheet.props.get(key).and_then(Value::as_u64).unwrap_or(0);

    ctx.rule(&SHEET_NAME);
    for sheet in &sheets {
        let name = sheet.semantics.name.as_deref().unwrap_or("");
        if default_sheet_name(name) {
            let hint = sheet
                .props
                .get("firstRow")
                .and_then(Value::as_array)
                .and_then(|r| r.first())
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty() && t.chars().count() <= 31);
            ctx.report(
                &SHEET_NAME,
                Some(sheet),
                Outcome::Fail,
                Severity::Warning,
                format!("The sheet is still named \"{name}\""),
                "A default name says nothing about what the sheet holds. Sheet names are how a screen reader user moves through a workbook.",
                hint.iter().map(|h| Evidence::new("sheet.firstCell", *h, 0.4)).collect(),
                FixInfo {
                    fixability: Fixability::NeedsInput,
                    operations: vec![op("rename_sheet", Some(sheet), json!({"name": name}), json!({"name": ""}))],
                    inputs: vec![fix_input("value.name", "Sheet name (up to 31 characters)", "text")],
                    note: Some("Formulas, names, charts and links that refer to the sheet are rewritten with it.".to_string()),
                    changes_rendering: false,
                },
            );
        } else {
            ctx.pass(&SHEET_NAME, Some(sheet), format!("The sheet is named \"{name}\""));
        }
    }

    ctx.rule(&SHEET_EMPTY);
    for sheet in &sheets {
        if count(sheet, "cells") == 0
            && count(sheet, "drawings") == 0
            && count(sheet, "tables") == 0
        {
            ctx.report(
                &SHEET_EMPTY,
                Some(sheet),
                Outcome::NeedsReview,
                Severity::Advisory,
                "The sheet is empty",
                "An empty sheet is one more stop for someone moving through the workbook by sheet. Remove it if it is not needed.",
                Vec::new(),
                FixInfo::manual("Delete the sheet in the authoring application if it is not needed."),
            );
        } else {
            ctx.pass(&SHEET_EMPTY, Some(sheet), "The sheet has content");
        }
    }

    ctx.rule(&TABLE_HEADER);
    for table in snap.nodes.iter().filter(|n| n.kind == NodeKind::SheetTable) {
        if table.semantics.header_row == Some(true) {
            ctx.pass(&TABLE_HEADER, Some(table), "The table has a header row");
        } else {
            ctx.report(
                &TABLE_HEADER,
                Some(table),
                Outcome::Fail,
                Severity::Error,
                "The table has no header row",
                "The table is defined without a header row, so its columns have no names to announce.",
                Vec::new(),
                FixInfo::manual("Turn on the header row in the authoring application: it changes the table's range and every structured reference to it."),
            );
        }
    }
    for sheet in &sheets {
        if count(sheet, "tables") == 0 && count(sheet, "cells") >= 6 {
            let filled = sheet
                .props
                .get("firstRow")
                .and_then(Value::as_array)
                .map_or(0, |r| {
                    r.iter()
                        .filter(|c| c.as_str().is_some_and(|t| !t.trim().is_empty()))
                        .count()
                });
            if filled >= 2 {
                ctx.report(
                    &TABLE_HEADER,
                    Some(sheet),
                    Outcome::NeedsReview,
                    Severity::Advisory,
                    "The sheet holds data that is not a defined table",
                    "Without a defined table a screen reader has no header row to read column names from. If the cells form a data table, define one.",
                    vec![Evidence::new("sheet.cells", count(sheet, "cells").to_string(), 0.5), Evidence::new("sheet.firstRowCells", filled.to_string(), 0.5)],
                    FixInfo::manual("Format the range as a table in the authoring application; ranges are not converted here."),
                );
            }
        }
    }

    ctx.rule(&MERGED);
    for merge in snap
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::MergedRange)
    {
        ctx.report(
            &MERGED,
            Some(merge),
            Outcome::NeedsReview,
            Severity::Warning,
            format!("Cells {} are merged", merge.context.range.as_deref().unwrap_or("")),
            "A merged range is announced as one cell and breaks column-by-column navigation. Inside a data table it should be avoided.",
            Vec::new(),
            FixInfo::manual("Unmerge in the authoring application if the layout allows; cells are not unmerged here."),
        );
    }
    for sheet in sheets.iter().filter(|s| count(s, "mergedRanges") == 0) {
        ctx.pass(&MERGED, Some(sheet), "The sheet has no merged cells");
    }

    ctx.rule(&ALT);
    for node in snap
        .nodes
        .iter()
        .filter(|n| n.context.anchor_index.is_some())
    {
        let what = match node.kind {
            NodeKind::Image => "The picture",
            NodeKind::Chart => "The chart",
            NodeKind::Group => "The group",
            NodeKind::Shape if node.text.as_deref().is_some_and(|t| !t.trim().is_empty()) => {
                continue;
            },
            NodeKind::Connector => continue,
            _ => "The shape",
        };
        check_alt(ctx, &ALT, node, what);
    }

    ctx.rule(&LINKS);
    for link in snap.nodes.iter().filter(|n| n.kind == NodeKind::Hyperlink) {
        let text = link.text.as_deref().unwrap_or("");
        let has_tip = link
            .semantics
            .title
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty());
        match weak_link_text(text) {
            Some(_) if has_tip => ctx.pass(&LINKS, Some(link), "The link has a ScreenTip"),
            Some((why, definite)) => ctx.report(
                &LINKS,
                Some(link),
                if definite {
                    Outcome::Fail
                } else {
                    Outcome::NeedsReview
                },
                Severity::Warning,
                "The hyperlink does not describe its destination",
                format!(
                    "The cell shows \"{text}\": {why}. Destination: {}.",
                    link.semantics.link_target.as_deref().unwrap_or("unknown")
                ),
                vec![Evidence::new("link.text", text, 1.0)],
                FixInfo {
                    fixability: Fixability::NeedsInput,
                    operations: vec![op(
                        "set_hyperlink_tooltip",
                        Some(link),
                        json!({"tooltip": link.semantics.title}),
                        json!({"tooltip": ""}),
                    )],
                    inputs: vec![fix_input("value.tooltip", "ScreenTip", "text")],
                    note: None,
                    changes_rendering: false,
                },
            ),
            None => ctx.pass(&LINKS, Some(link), "The link has descriptive text"),
        }
    }

    check_title(ctx, &TITLE, None);

    ctx.rule(&CONTRAST);
    for cell in snap.nodes.iter().filter(|n| n.kind == NodeKind::Cell) {
        let font = cell.props.get("fontColor").and_then(Value::as_str);
        let fill = cell.props.get("fill").and_then(Value::as_str);
        if font.is_none() && fill.is_none()
            || cell.text.as_deref().is_none_or(|t| t.trim().is_empty())
        {
            continue;
        }
        let background = fill.unwrap_or("FFFFFF");
        let foreground = match font {
            Some(f) => f.to_string(),
            None => {
                let bg = contrast::parse_hex(background).unwrap_or([255, 255, 255]);
                let auto = contrast::automatic_text_on(bg);
                format!("{:02X}{:02X}{:02X}", auto[0], auto[1], auto[2])
            },
        };
        let Some((ratio, need, ok)) = judge_contrast(&foreground, background, None, false) else {
            continue;
        };
        let tinted = cell.props.contains_key("fontColorTinted");
        if ok {
            ctx.pass(&CONTRAST, Some(cell), "The cell's colours meet the minimum");
        } else {
            ctx.report(
                &CONTRAST,
                Some(cell),
                if tinted { Outcome::NeedsReview } else { Outcome::Fail },
                Severity::Error,
                format!("Cell text contrast is {ratio:.2}:1, below {need}:1"),
                if tinted { "The font colour is a tinted theme colour, which is resolved without its tint; the result needs a look." } else { "The font colour is too close to the cell's fill for many readers." },
                vec![Evidence::new("contrast.foreground", foreground.clone(), 1.0), Evidence::new("contrast.background", background, 1.0), Evidence::new("contrast.ratio", format!("{ratio:.2}"), 1.0)],
                FixInfo::manual("Change the font or fill colour in the authoring application; colours are not written here."),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::default_sheet_name;

    #[test]
    fn default_names_are_recognised_and_real_names_are_not() {
        assert!(default_sheet_name("Sheet1"));
        assert!(default_sheet_name("sheet12"));
        assert!(default_sheet_name("Tabelle3"));
        assert!(!default_sheet_name("Sheet"));
        assert!(!default_sheet_name("Sheet1 totals"));
        assert!(!default_sheet_name("Budget"));
    }
}
