// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rules for a live spreadsheet (Excel, Google Sheets).
//!
//! A frozen row or a bold first row is not a header: only a real table with
//! a header row is, and that is the `table-header` rule's business. What is
//! here is authoring guidance for moving through a workbook by keyboard and
//! screen reader: sheet names that say what the sheet holds, no blank rows
//! or columns inside the data, no merged cells, and an honest statement of
//! how much of a sheet was read.

use serde_json::{Value, json};

use super::js::{self, Pattern};
use super::rules::{Found, excerpt, fix, guided, msg, num, sc_headings, sc_info};
use super::{Ctx, Node, State};

fn default_sheet_name() -> &'static Pattern {
    static P: std::sync::OnceLock<Pattern> = std::sync::OnceLock::new();
    // Names the editors give a new sheet, in the panel's languages.
    P.get_or_init(|| {
        Pattern::new(r"^(sheet|hoja|foglio|sayfa|chart|gr[aá]fico|grafico|grafik) ?\d+$", true)
    })
}

struct Sheet<'a> {
    node: &'a Node,
    name: &'a str,
    hidden: bool,
    used_cells: &'a State<f64>,
    read_range: Option<&'a str>,
    complete: bool,
    merged_areas: &'a State<Vec<String>>,
    blank_rows: &'a State<f64>,
    blank_columns: &'a State<f64>,
}

fn sheets_of<'a>(ctx: &'a Ctx) -> Vec<Sheet<'a>> {
    ctx.doc
        .nodes
        .iter()
        .filter_map(|node| match node {
            Node::Sheet {
                name,
                hidden,
                used_cells,
                read_range,
                complete,
                merged_areas,
                blank_rows,
                blank_columns,
                ..
            } => Some(Sheet {
                node,
                name,
                hidden: *hidden,
                used_cells,
                read_range: read_range.as_deref(),
                complete: *complete,
                merged_areas,
                blank_rows,
                blank_columns,
            }),
            _ => None,
        })
        .collect()
}

fn anchor(s: &Sheet) -> Value {
    s.node.base().anchor.clone()
}

/// A sheet tab says what the sheet holds.
pub fn sheet_name(ctx: &Ctx) -> Vec<Value> {
    sheets_of(ctx)
        .iter()
        .filter(|s| !s.hidden)
        .map(|s| {
            let name = js::trim(s.name);
            let base = |status| Found {
                node: Some(s.node),
                params: Some(json!({"name": excerpt(name, 60)})),
                ..Found::new("sheet-name", "sheets", sc_headings(), status, anchor(s))
            };
            if default_sheet_name().test(name) {
                Found {
                    fix: Some(fix(
                        ctx,
                        "sheetName",
                        json!(s.name),
                        json!({"kind": "text", "suggestion": "", "label": msg("fields.sheetName", None)}),
                        Some(s.node),
                    )),
                    ..base("warning")
                }
                .build()
            } else {
                base("pass").build()
            }
        })
        .collect()
}

/// Nothing in the way of moving through the data: no merged cells, no blank
/// rows or columns inside it, no empty sheet left in the workbook.
pub fn sheet_structure(ctx: &Ctx) -> Vec<Value> {
    let mut out = Vec::new();
    for s in sheets_of(ctx).iter().filter(|s| !s.hidden) {
        let name = excerpt(js::trim(s.name), 60);
        let base = |status, variant, params: Value| Found {
            node: Some(s.node),
            variant: Some(variant),
            params: Some(params),
            ..Found::new("sheet-structure", "sheets", sc_info(), status, anchor(s))
        };
        if s.used_cells.value() == Some(&0.0) {
            out.push(
                Found {
                    fix: Some(guided("sheetStructure")),
                    ..base("warning", "empty", json!({"name": name}))
                }
                .build(),
            );
            continue;
        }
        let unreadable = s.used_cells.unreadable()
            || s.merged_areas.unreadable()
            || s.blank_rows.unreadable()
            || s.blank_columns.unreadable();
        let merged = s.merged_areas.value().map_or(&[][..], Vec::as_slice);
        let rows = s.blank_rows.value().copied().unwrap_or(0.0);
        let columns = s.blank_columns.value().copied().unwrap_or(0.0);
        let mut found = false;
        if !merged.is_empty() {
            found = true;
            let first: Vec<&str> = merged.iter().take(3).map(String::as_str).collect();
            out.push(
                Found {
                    fix: Some(guided("sheetStructure")),
                    ..base(
                        "warning",
                        "merged",
                        json!({"name": name, "count": merged.len(), "first": first.join(", ")}),
                    )
                }
                .build(),
            );
        }
        if rows > 0.0 || columns > 0.0 {
            found = true;
            out.push(
                Found {
                    fix: Some(guided("sheetStructure")),
                    ..base(
                        "warning",
                        "blank",
                        json!({"name": name, "rows": num(rows), "columns": num(columns)}),
                    )
                }
                .build(),
            );
        }
        if found {
            continue;
        }
        if unreadable {
            // Not having looked is not having found nothing.
            out.push(
                Found {
                    fix: Some(guided("sheetStructure")),
                    ..base("review", "review", json!({"name": name}))
                }
                .build(),
            );
        } else {
            out.push(base("pass", "pass", json!({"name": name})).build());
        }
    }
    out
}

/// A sheet that was read in part says so, so a result for the part is never
/// taken for a result for the sheet.
pub fn sheet_coverage(ctx: &Ctx) -> Vec<Value> {
    sheets_of(ctx)
        .iter()
        .filter(|s| !s.complete)
        .map(|s| {
            Found {
                node: Some(s.node),
                params: Some(json!({"name": excerpt(js::trim(s.name), 60), "range": s.read_range.unwrap_or("")})),
                ..Found::new("sheet-coverage", "sheets", sc_info(), "review", anchor(s))
            }
            .build()
        })
        .collect()
}
