// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rules for a live spreadsheet (Excel, Google Sheets).
//!
//! A frozen row or a bold first row is not a header: only a real table with
//! a header row is, and that is the `table-header` rule's business. What is
//! here is authoring guidance for moving through a workbook by keyboard and
//! screen reader: sheet names that say what the sheet holds, no blank rows
//! or columns inside the data, no merged cells, and an honest statement of
//! how much of a sheet was read and of what was counted but not checked.
//! Where the host has no table object its adapter may guess that a row holds
//! column headers; that guess is passed on for review and decides nothing.

use serde_json::{Value, json};

use super::js::{self, Pattern};
use super::rules::{Found, excerpt, file_anchor, fix, guided, msg, num, sc_headings, sc_info};
use super::{Ctx, HeaderGuess, Node, State};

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
    links: Option<&'a State<f64>>,
    link_range: Option<&'a str>,
    comments: Option<&'a State<f64>>,
    notes: Option<&'a State<f64>>,
    conditional_formats: Option<&'a State<f64>>,
    header_guess: Option<&'a HeaderGuess>,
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
                links,
                link_range,
                comments,
                notes,
                conditional_formats,
                header_guess,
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
                links: links.as_ref(),
                link_range: link_range.as_deref(),
                comments: comments.as_ref(),
                notes: notes.as_ref(),
                conditional_formats: conditional_formats.as_ref(),
                header_guess: header_guess.as_ref(),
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

/// What was not read, or was counted and not checked, says so: a sheet
/// read in part, links that were not looked for, comments and notes,
/// conditional formats. Otherwise a result for the part would be taken for
/// a result for the sheet. Comments or notes that could not be counted are
/// said once for the workbook, not on every sheet: it is the client that
/// cannot count them, not the sheet.
pub fn sheet_coverage(ctx: &Ctx) -> Vec<Value> {
    let unreadable = |s: Option<&State<f64>>| s.is_some_and(State::unreadable);
    let count = |s: Option<&State<f64>>| s.and_then(|s| s.value().copied()).unwrap_or(0.0);
    let sheets = sheets_of(ctx);
    let mut out = Vec::new();
    for s in &sheets {
        let name = excerpt(js::trim(s.name), 60);
        let mut say = |variant: Option<&str>, params: Value| {
            out.push(
                Found {
                    node: Some(s.node),
                    variant,
                    params: Some(params),
                    ..Found::new("sheet-coverage", "sheets", sc_info(), "review", anchor(s))
                }
                .build(),
            );
        };
        if !s.complete {
            say(None, json!({"name": name, "range": s.read_range.unwrap_or("")}));
        }
        if unreadable(s.links) {
            say(Some("links"), json!({"name": name}));
        } else if let Some(range) = s.link_range.filter(|r| !r.is_empty()) {
            say(Some("linksPart"), json!({"name": name, "range": range}));
        }
        // Counted, and no more: nobody reads their words, and a colour a
        // rule sets may be all that carries a meaning.
        let remarks = count(s.comments) + count(s.notes);
        if remarks > 0.0 {
            say(Some("remarks"), json!({"name": name, "count": num(remarks)}));
        }
        let formats = count(s.conditional_formats);
        if formats > 0.0 {
            say(Some("conditional"), json!({"name": name, "count": num(formats)}));
        }
        if unreadable(s.conditional_formats) {
            say(Some("conditionalUnread"), json!({"name": name}));
        }
    }
    let comments = sheets.iter().any(|s| unreadable(s.comments));
    let notes = sheets.iter().any(|s| unreadable(s.notes));
    let variant = match (comments, notes) {
        (true, true) => Some("remarksUnread"),
        (true, false) => Some("commentsUnread"),
        (false, true) => Some("notesUnread"),
        (false, false) => None,
    };
    if variant.is_some() {
        out.push(
            Found {
                variant,
                ..Found::new("sheet-coverage", "sheets", sc_info(), "review", file_anchor())
            }
            .build(),
        );
    }
    out
}

/// A guess the adapter made where the editor has no table object: the first
/// row of the data looks like column names. Always for a person to confirm,
/// never a pass and never a failure, and a frozen row changes neither.
pub fn sheet_headers(ctx: &Ctx) -> Vec<Value> {
    sheets_of(ctx)
        .iter()
        .filter(|s| !s.hidden)
        .filter_map(|s| {
            let guess = s.header_guess?;
            let range = guess
                .anchor
                .get("range")
                .and_then(Value::as_str)
                .unwrap_or("");
            Some(
                Found {
                    node: Some(s.node),
                    variant: guess.frozen.then_some("frozen"),
                    fix: Some(guided("headerRow")),
                    params: Some(json!({"name": excerpt(js::trim(s.name), 60), "range": range})),
                    ..Found::new(
                        "sheet-headers",
                        "tables",
                        sc_info(),
                        "review",
                        guess.anchor.clone(),
                    )
                }
                .build(),
            )
        })
        .collect()
}
