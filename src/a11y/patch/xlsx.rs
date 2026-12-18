// SPDX-License-Identifier: MIT OR Apache-2.0
//! SpreadsheetML writers: sheet rename with every reference to the sheet
//! rewritten, hyperlink tooltip, and literal cell values.

use serde_json::{Value, json};

use super::*;
use crate::a11y::extract::xlsx::{cell_data, shared_strings, sheets};

/// Child order of `workbook` (CT_Workbook), ECMA-376 Part 1 §18.2.27.
const WORKBOOK_ORDER: &[&str] = &[
    "fileVersion",
    "fileSharing",
    "workbookPr",
    "workbookProtection",
    "bookViews",
    "sheets",
    "functionGroups",
    "externalReferences",
    "definedNames",
    "calcPr",
    "oleSize",
    "customWorkbookViews",
    "pivotCaches",
    "smartTagPr",
    "smartTagTypes",
    "webPublishing",
    "fileRecoveryPr",
    "webPublishObjects",
    "extLst",
];

pub(super) fn apply(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    match op.kind.as_str() {
        "rename_sheet" => rename_sheet(staged, op),
        "set_hyperlink_tooltip" => set_hyperlink_tooltip(staged, op),
        "set_text" => set_cell_text(staged, op),
        "set_language" => Err(unsupported(
            op,
            "a workbook has no language on cells; set the document language instead",
        )),
        _ => Err(unsupported(op, "no SpreadsheetML writer")),
    }
}

fn needs_quotes(name: &str) -> bool {
    let simple = name
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
    let starts_ok = name
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_');
    // A name that reads as a cell reference or a boolean must be quoted too.
    !simple
        || !starts_ok
        || crate::a11y::extract::xlsx::parse_a1(name).is_some()
        || matches!(name.to_ascii_uppercase().as_str(), "TRUE" | "FALSE")
}

fn quoted(name: &str) -> String {
    if needs_quotes(name) {
        format!("'{}'", name.replace('\'', "''"))
    } else {
        name.to_string()
    }
}

/// Rewrite references to a sheet in formula text. String literals are left
/// alone, and so are references into other workbooks (`[1]Sheet1!A1`).
/// Returns the new text and how many references changed.
pub fn rewrite_sheet_refs(formula: &str, old: &str, new: &str) -> (String, usize) {
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len());
    let mut count = 0;
    let mut i = 0;
    let same = |a: &str| a.eq_ignore_ascii_case(old) || a.to_lowercase() == old.to_lowercase();
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            // A string literal; a doubled quote is an escaped quote.
            out.push(c);
            i += 1;
            while i < chars.len() {
                out.push(chars[i]);
                if chars[i] == '"' {
                    if chars.get(i + 1) == Some(&'"') {
                        out.push('"');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else if c == '\'' {
            let mut j = i + 1;
            let mut name = String::new();
            let mut closed = false;
            while j < chars.len() {
                if chars[j] == '\'' {
                    if chars.get(j + 1) == Some(&'\'') {
                        name.push('\'');
                        j += 2;
                        continue;
                    }
                    closed = true;
                    break;
                }
                name.push(chars[j]);
                j += 1;
            }
            if closed && chars.get(j + 1) == Some(&'!') && !name.starts_with('[') {
                // 'A:B'!x is a span of sheets; each end may be the one renamed.
                let parts: Vec<&str> = name.splitn(2, ':').collect();
                let renamed: Vec<String> = parts
                    .iter()
                    .map(|p| {
                        if same(p) {
                            count += 1;
                            new.to_string()
                        } else {
                            (*p).to_string()
                        }
                    })
                    .collect();
                let joined = renamed.join(":");
                out.push('\'');
                out.push_str(&joined.replace('\'', "''"));
                out.push('\'');
                i = j + 1;
            } else {
                let end = if closed { j + 1 } else { chars.len() };
                out.extend(&chars[i..end]);
                i = end;
            }
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.')
            {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let external = start > 0 && chars[start - 1] == ']';
            let is_sheet = chars.get(i) == Some(&'!')
                || (chars.get(i) == Some(&':') && sheet_span_follows(&chars, i + 1));
            if is_sheet && !external && same(&word) {
                count += 1;
                if chars.get(i) == Some(&'!') {
                    out.push_str(&quoted(new));
                } else {
                    // First end of an unquoted span: quote the whole span when needed.
                    let mut k = i + 1;
                    while k < chars.len() && chars[k] != '!' {
                        k += 1;
                    }
                    let second: String = chars[i + 1..k].iter().collect();
                    let second = if same(&second) {
                        new.to_string()
                    } else {
                        second
                    };
                    out.push_str(&span(new, &second));
                    i = k;
                }
            } else if !external
                && chars.get(i) == Some(&'!')
                && start > 0
                && chars[start - 1] == ':'
                && same(&word)
                && !out.ends_with('\'')
            {
                // Second end of an unquoted span whose first end was not renamed.
                count += 1;
                let first_start = out[..out.len() - 1]
                    .rfind(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '.'))
                    .map_or(0, |p| p + 1);
                let first = out[first_start..out.len() - 1].to_string();
                out.truncate(first_start);
                out.push_str(&span(&first, new));
            } else {
                out.push_str(&word);
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    (out, count)
}

fn sheet_span_follows(chars: &[char], mut i: usize) -> bool {
    let start = i;
    while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.') {
        i += 1;
    }
    i > start && chars.get(i) == Some(&'!')
}

fn span(first: &str, second: &str) -> String {
    if needs_quotes(first) || needs_quotes(second) {
        format!("'{}:{}'", first.replace('\'', "''"), second.replace('\'', "''"))
    } else {
        format!("{first}:{second}")
    }
}

fn validate_sheet_name(name: &str) -> Result<()> {
    let bad = |why: &str| {
        Err(err(Code::InvalidArgument, format!("'{name}' cannot be a sheet name: {why}")))
    };
    if name.is_empty() || name.chars().count() > 31 {
        return bad("a name has 1 to 31 characters");
    }
    if name
        .chars()
        .any(|c| matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']'))
    {
        return bad("it contains one of : \\ / ? * [ ]");
    }
    if name.starts_with('\'') || name.ends_with('\'') {
        return bad("it starts or ends with an apostrophe");
    }
    Ok(())
}

fn rename_sheet(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind != NodeKind::Sheet {
        return Err(unsupported(op, "only a sheet is renamed"));
    }
    let new = value_str(op, "name")?.trim().to_string();
    validate_sheet_name(&new)?;
    let old = node.semantics.name.clone().unwrap_or_default();
    let before = json!({"name": old});
    check_expected(op, &before)?;
    if new == old {
        return Err(err(Code::PreconditionFailed, "the sheet already has this name"));
    }
    let main = staged
        .package
        .main_part()
        .ok_or_else(|| err(Code::InvalidPackage, "the package has no main part"))?;
    let workbook = staged.package.xml(&main)?;
    let all = sheets(&staged.package, &main, &workbook);
    if all.iter().any(|s| {
        s.name.to_lowercase() == new.to_lowercase() && Some(&node.source.part) != s.part.as_ref()
    }) {
        return Err(err(
            Code::InvalidArgument,
            format!("the workbook already has a sheet named '{new}'"),
        ));
    }
    let sheet_index = node.context.sheet.unwrap_or(0) as usize;
    let mut restores = Vec::new();
    let mut rewritten = 0usize;

    let xml_parts: Vec<String> = staged
        .package
        .names()
        .filter(|n| n.ends_with(".xml") && (n.starts_with("xl/") || *n == "docProps/app.xml"))
        .map(str::to_string)
        .collect();
    for part in xml_parts {
        if part.contains("sharedStrings") || part.contains("/styles") || part.contains("/theme/") {
            continue;
        }
        let is_main = part == main;
        let mut local_count = 0usize;
        let restore = staged.edit_part(&part, |doc, edit| {
            let root = doc.root();
            for e in std::iter::once(root).chain(doc.descendants(root)) {
                let local = doc.local(e);
                let nsu = doc.ns(e);
                if is_main
                    && nsu == ns::S
                    && local == "sheet"
                    && doc.parent(e).is_some_and(|p| doc.local(p) == "sheets")
                {
                    let position = doc.ordinal(e);
                    if position == sheet_index {
                        if doc.attr(e, "", "name").as_deref() != Some(old.as_str()) {
                            return Err(err(
                                Code::TargetStale,
                                "the sheet is no longer named as the snapshot recorded",
                            ));
                        }
                        edit.set_attr(e, "", "", "name", &new);
                    }
                    continue;
                }
                let formula_element = (nsu == ns::S
                    && matches!(local, "f" | "formula" | "formula1" | "formula2" | "definedName"))
                    || (nsu == ns::C && local == "f")
                    || (nsu == ns::XDR && local == "f");
                if formula_element && doc.children(e).next().is_none() {
                    let text = doc.text(e);
                    let (out, n) = rewrite_sheet_refs(&text, &old, &new);
                    if n > 0 {
                        edit.set_text(e, &out);
                        local_count += n;
                    }
                    continue;
                }
                if nsu == ns::S && local == "hyperlink" {
                    if let Some(location) = doc.attr(e, "", "location") {
                        let (out, n) = rewrite_sheet_refs(&location, &old, &new);
                        if n > 0 {
                            edit.set_attr(e, "", "", "location", &out);
                            local_count += n;
                        }
                    }
                }
                if nsu == ns::S
                    && local == "worksheetSource"
                    && doc.attr(e, "", "sheet").as_deref() == Some(old.as_str())
                {
                    edit.set_attr(e, "", "", "sheet", &new);
                    local_count += 1;
                }
                if part == "docProps/app.xml"
                    && local == "lpstr"
                    && doc.children(e).next().is_none()
                    && doc.text(e) == old
                {
                    edit.set_text(e, &new);
                }
            }
            Ok(())
        })?;
        rewritten += local_count;
        restores.extend(restore);
    }
    Ok(Applied {
        restores,
        changes_rendering: false,
        before,
        note: Some(format!(
            "{rewritten} reference(s) to the sheet in formulas, names, charts, links and pivot sources were rewritten"
        )),
    })
}

fn set_hyperlink_tooltip(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind != NodeKind::Hyperlink {
        return Err(unsupported(op, "a tooltip belongs to a hyperlink"));
    }
    let tooltip = value_str(op, "tooltip")?.to_string();
    let before = json!({"tooltip": node.semantics.title});
    check_expected(op, &before)?;
    let restore = staged.edit_element(&node.source, |_, link, edit| {
        if tooltip.is_empty() {
            edit.remove_attr(link, "", "tooltip");
        } else {
            edit.set_attr(link, "", "", "tooltip", &tooltip);
        }
        Ok(())
    })?;
    Ok(Applied {
        restores: vec![restore],
        changes_rendering: false,
        before,
        note: None,
    })
}

fn is_number(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty()
        && t.len() <= 32
        && t.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'e' | b'E'))
        && t.bytes().any(|b| b.is_ascii_digit())
        && t.parse::<f64>().is_ok_and(f64::is_finite)
}

/// Replace the value of a cell that holds a literal. A string cell becomes an
/// inline string, so the shared string other cells may point at is not
/// altered. A formula cell is refused: writing a value over it would replace
/// the formula with what is only its cached result.
fn set_cell_text(staged: &mut Staged, op: &Operation) -> Result<Applied> {
    let node = staged.target(op)?;
    if node.kind != NodeKind::Cell {
        return Err(unsupported(op, "only a cell value is edited"));
    }
    let new = value_str(op, "text")?.to_string();
    if new.starts_with('=') {
        return Err(err(
            Code::OperationBlocked,
            "a value starting with '=' would be a formula; formula editing is unavailable",
        ));
    }
    let main = staged
        .package
        .main_part()
        .ok_or_else(|| err(Code::InvalidPackage, "the package has no main part"))?;
    let strings = shared_strings(&staged.package, &main);
    let mut old_text = String::new();
    let restore = staged.edit_element(&node.source, |doc, c, edit| {
        let data = cell_data(doc, c, &strings);
        if data.formula.is_some() {
            return Err(err(Code::OperationBlocked, "the cell holds a formula; formula editing is unavailable because recalculation is not supported"));
        }
        if !matches!(data.cell_type.as_str(), "s" | "inlineStr" | "str" | "n") {
            return Err(err(Code::OperationBlocked, format!("cells of type '{}' are not edited", data.cell_type)));
        }
        old_text = data.text.clone().unwrap_or_default();
        check_expected(op, &json!({"text": old_text}))?;
        let px = {
            let q = edit.qualified(c, ns::S, "x", "v");
            q.strip_suffix('v').unwrap_or("").to_string()
        };
        let numeric = is_number(&new) && data.cell_type == "n";
        let inner = if numeric {
            format!("<{px}v>{}</{px}v>", escape_text(new.trim()))
        } else {
            let space = if new.starts_with(' ') || new.ends_with(' ') || new.contains('\n') { " xml:space=\"preserve\"" } else { "" };
            format!("<{px}is><{px}t{space}>{}</{px}t></{px}is>", escape_text(&new))
        };
        edit.set_inner(c, &inner);
        if numeric {
            edit.remove_attr(c, "", "t");
        } else {
            edit.set_attr(c, "", "", "t", "inlineStr");
        }
        Ok(())
    })?;
    let mut restores = vec![restore];
    let mut note = None;
    let has_formulas = staged.snapshot.nodes.iter().any(|n| {
        n.kind == NodeKind::Sheet
            && n.props.get("formulas").and_then(Value::as_u64).unwrap_or(0) > 0
    });
    if has_formulas {
        // Cached results of formulas that read this cell are now out of date;
        // ask the application to recalculate when it opens the file.
        let extra = staged.edit_part(&main, |doc, edit| {
            let root = doc.root();
            match doc.child(root, ns::S, "calcPr") {
                Some(calc) => edit.set_attr(calc, "", "", "fullCalcOnLoad", "1"),
                None => {
                    let name = edit.qualified(root, ns::S, "x", "calcPr");
                    edit.insert_ordered(
                        root,
                        "calcPr",
                        WORKBOOK_ORDER,
                        &format!("<{name} fullCalcOnLoad=\"1\"/>"),
                    );
                },
            }
            Ok(())
        })?;
        restores.extend(extra);
        note = Some("formulas were left as they are; their cached results are stale until the workbook is recalculated, which it is asked to do on opening".to_string());
    }
    Ok(Applied {
        restores,
        changes_rendering: true,
        before: json!({"text": old_text}),
        note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rename_rewrites_references_and_nothing_else() {
        let (out, n) = rewrite_sheet_refs(
            "SUM(Sheet1!A1:A3)+'Sheet1'!B2&\"Sheet1!A1\"+[1]Sheet1!C1+Sheet10!A1",
            "Sheet1",
            "Q1 Sales",
        );
        assert_eq!(
            out,
            "SUM('Q1 Sales'!A1:A3)+'Q1 Sales'!B2&\"Sheet1!A1\"+[1]Sheet1!C1+Sheet10!A1"
        );
        assert_eq!(n, 2);
    }

    #[test]
    fn a_quoted_name_with_an_apostrophe_round_trips() {
        let (out, n) = rewrite_sheet_refs("'Bob''s'!A1", "Bob's", "Data");
        assert_eq!((out.as_str(), n), ("'Data'!A1", 1));
        let (out, _) = rewrite_sheet_refs("Data!A1", "Data", "Bob's");
        assert_eq!(out, "'Bob''s'!A1");
    }

    #[test]
    fn a_span_of_sheets_keeps_its_other_end() {
        let (out, n) = rewrite_sheet_refs("SUM(Jan:Mar!B2)", "Jan", "First Month");
        assert_eq!((out.as_str(), n), ("SUM('First Month:Mar'!B2)", 1));
        let (out, n) = rewrite_sheet_refs("SUM(Jan:Mar!B2)", "Mar", "Q1_End");
        assert_eq!((out.as_str(), n), ("SUM(Jan:Q1_End!B2)", 1));
    }

    #[test]
    fn sheet_names_are_validated() {
        assert!(validate_sheet_name("Budget 2026").is_ok());
        assert!(validate_sheet_name("a/b").is_err());
        assert!(validate_sheet_name("").is_err());
        assert!(validate_sheet_name(&"x".repeat(32)).is_err());
    }
}
