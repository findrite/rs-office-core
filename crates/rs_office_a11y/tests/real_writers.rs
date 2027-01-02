// SPDX-License-Identifier: MIT OR Apache-2.0
//! Files another program wrote. Every other test builds its package by hand,
//! which proves the engine against what its authors thought a file holds;
//! these are workbooks as openpyxl 3.1.2 writes them (`tests/data/real/`,
//! with a README that says how each was made). Each is opened and checked,
//! one fix its report offers is applied, and the result is validated: the
//! package is sound, the rule passes on the saved bytes, and every part the
//! fix had no business with is byte for byte what the writer wrote.
//!
//! Set `A11Y_REAL_OUT=<directory>` to keep the fixed files, to open them in
//! the program that wrote the originals.

use rs_office_a11y::{CheckReport, Outcome, Package, Session};
use serde_json::{Value, json};

fn real(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/data/real/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// What a report objects to: `(rule, outcome, target)`, in report order.
fn raised(report: &CheckReport) -> Vec<(String, Outcome, String)> {
    report
        .findings
        .iter()
        .filter(|f| f.outcome != Outcome::Pass)
        .map(|f| (f.rule_id.clone(), f.outcome, f.target.clone().unwrap_or_default()))
        .collect()
}

fn expect(report: &CheckReport, want: &[(&str, Outcome, &str)]) {
    let want: Vec<(String, Outcome, String)> = want
        .iter()
        .map(|(rule, outcome, target)| (rule.to_string(), *outcome, target.to_string()))
        .collect();
    assert_eq!(raised(report), want);
}

/// Open a file a real writer made, see that the report is the one expected,
/// apply the first operation of the finding `(rule, target)` with `value`
/// merged in, and validate what comes out. Returns the report of the saved
/// file.
fn fix_and_validate(
    name: &str,
    before: &[(&str, Outcome, &str)],
    (rule, target): (&str, &str),
    value: Value,
    changed: &[&str],
) -> CheckReport {
    let original = real(name);
    let mut session = Session::open(&original, None).unwrap();
    assert_eq!(session.package().problems(), vec![], "{name} is sound as written");
    assert_eq!(session.write_block(), None, "{name} may be rewritten");
    assert!(
        session
            .snapshot()
            .coverage
            .iter()
            .all(|g| g.area != "unreadable-part"),
        "every part of {name} was read"
    );
    let report = session.check();
    expect(&report, before);

    let finding = report
        .findings
        .iter()
        .find(|f| f.rule_id == rule && f.target.as_deref().unwrap_or("") == target)
        .unwrap();
    let mut operation = finding.fix.operations[0].clone();
    for (key, v) in value.as_object().unwrap() {
        operation.value[key] = v.clone();
    }
    let set = session.change_set(vec![operation]);
    let result = session.apply(&set).unwrap();
    assert!(result.committed, "{name}: {:?}", result.operations);
    assert_eq!(result.operations[0].verified, Some(true), "{name}: read back and found");
    assert_eq!(result.changed_parts, changed, "{name}");

    // The saved file is a sound package, and the same document when opened.
    let saved = session.bytes().unwrap();
    if let Ok(dir) = std::env::var("A11Y_REAL_OUT") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/fixed-{name}"), &saved).unwrap();
    }
    let package = Package::read(&saved).unwrap();
    package.validate().unwrap();
    assert_eq!(package.problems(), vec![]);
    let reopened = Session::open(&saved, None).unwrap();
    assert_eq!(reopened.package_hash(), session.package_hash());
    assert_eq!(reopened.format(), session.format());

    // Every part the fix did not name is the bytes the writer wrote, and no
    // part has come or gone.
    let first = Package::read(&original).unwrap();
    assert_eq!(
        first.names().collect::<Vec<_>>(),
        package.names().collect::<Vec<_>>(),
        "{name}: the same parts in the same order"
    );
    for part in first.names() {
        if changed.contains(&part) {
            assert_ne!(first.get(part), package.get(part), "{name}: {part} was to change");
        } else {
            assert_eq!(first.get(part), package.get(part), "{name}: {part} was not to change");
        }
    }

    // The rule no longer objects to the target, and nothing new is raised.
    let after = reopened.check();
    assert!(
        raised(&after)
            .iter()
            .all(|(r, _, t)| !(r == rule && t == target)),
        "{name}: {rule} still objects to {target}"
    );
    assert_eq!(raised(&after).len(), raised(&report).len() - 1, "{name}: {:?}", raised(&after));
    let verified = session.verify_against(&report);
    assert_eq!(raised(&verified), raised(&after));

    // Undone, the package is the one the writer wrote.
    assert!(session.undo().unwrap().committed);
    assert_eq!(session.package_hash(), first.hash());
    after
}

#[test]
fn a_workbook_openpyxl_wrote_with_no_options_gets_a_title() {
    let after = fix_and_validate(
        "openpyxl-plain.xlsx",
        &[
            ("xlsx.table.header-row", Outcome::NeedsReview, "xl/worksheets/sheet1.xml"),
            ("xlsx.metadata.title", Outcome::Fail, ""),
        ],
        ("xlsx.metadata.title", ""),
        json!({"title": "Totals by region"}),
        &["docProps/core.xml"],
    );
    assert!(
        after
            .findings
            .iter()
            .any(|f| f.rule_id == "xlsx.metadata.title"
                && f.outcome == Outcome::Pass
                && f.title.contains("Totals by region"))
    );
    // What openpyxl put in the core properties beside the title is kept.
    let saved = Session::open(&real("openpyxl-plain.xlsx"), None).unwrap();
    assert_eq!(saved.snapshot().metadata.creator.as_deref(), Some("openpyxl"));
}

#[test]
fn a_sheet_openpyxl_left_with_a_default_name_is_renamed_and_the_table_is_untouched() {
    let original = real("openpyxl-table.xlsx");
    let session = Session::open(&original, None).unwrap();
    let snapshot = session.snapshot();
    assert_eq!(snapshot.metadata.title.as_deref(), Some("Totals by region"));
    let table = snapshot
        .nodes
        .iter()
        .find(|n| n.kind == rs_office_a11y::NodeKind::SheetTable)
        .expect("the defined table is a node");
    assert_eq!(table.semantics.name.as_deref(), Some("RegionTotals"));
    assert_eq!(table.semantics.header_row, Some(true));
    assert_eq!(table.context.range.as_deref(), Some("A1:C4"));

    let after = fix_and_validate(
        "openpyxl-table.xlsx",
        &[
            ("xlsx.sheet.name", Outcome::Fail, "xl/worksheets/sheet2.xml"),
            (
                "xlsx.cells.merged",
                Outcome::NeedsReview,
                "xl/worksheets/sheet1.xml#merge:E1:G1",
            ),
        ],
        ("xlsx.sheet.name", "xl/worksheets/sheet2.xml"),
        json!({"name": "Checks"}),
        &["xl/workbook.xml"],
    );
    for rule in ["xlsx.table.header-row", "xlsx.metadata.title"] {
        assert!(
            after
                .findings
                .iter()
                .any(|f| f.rule_id == rule && f.outcome == Outcome::Pass),
            "{rule}"
        );
    }
}

#[test]
fn the_colours_openpyxl_wrote_are_judged_as_written_and_a_title_changes_none_of_them() {
    let contrast = [
        ("xlsx.cell.contrast", Outcome::Fail, "xl/worksheets/sheet1.xml#A1"),
        ("xlsx.cell.contrast", Outcome::Fail, "xl/worksheets/sheet1.xml#C1"),
    ];
    let after = fix_and_validate(
        "openpyxl-styled.xlsx",
        &[
            ("xlsx.metadata.title", Outcome::Fail, ""),
            contrast[0],
            contrast[1],
        ],
        ("xlsx.metadata.title", ""),
        json!({"title": "Colour samples"}),
        &["docProps/core.xml"],
    );
    expect(&after, &contrast);
    let titles: Vec<&str> = after
        .findings
        .iter()
        .filter(|f| f.rule_id == "xlsx.cell.contrast")
        .map(|f| f.title.as_str())
        .collect();
    assert_eq!(
        titles,
        [
            // Pale grey on white; white on dark blue; black on near black.
            // The fourth cell has no format of its own and is not judged.
            "Cell text contrast is 1.92:1, below 4.5:1",
            "The cell's colours meet the minimum",
            "Cell text contrast is 1.27:1, below 4.5:1",
        ]
    );
    // The hidden row and column openpyxl wrote are read as hidden.
    let session = Session::open(&real("openpyxl-styled.xlsx"), None).unwrap();
    let sheet = &session.snapshot().nodes[0];
    assert_eq!(sheet.props["hiddenRows"], json!([2]));
    assert_eq!(sheet.props["hiddenColumns"], json!([[3, 3]]));
}

#[test]
fn a_bare_address_openpyxl_wrote_as_a_link_gets_a_screentip() {
    let after = fix_and_validate(
        "openpyxl-links.xlsx",
        &[
            ("xlsx.link.text", Outcome::NeedsReview, "xl/worksheets/sheet1.xml#link:A1"),
            ("xlsx.link.text", Outcome::Fail, "xl/worksheets/sheet1.xml#link:A3"),
            ("xlsx.metadata.title", Outcome::Fail, ""),
        ],
        ("xlsx.link.text", "xl/worksheets/sheet1.xml#link:A1"),
        json!({"tooltip": "The 2026 annual report"}),
        &["xl/worksheets/sheet1.xml"],
    );
    // Four links: the one fixed, the one openpyxl wrote a ScreenTip for, and
    // the one with descriptive text pass; "click here" still fails.
    let links: Vec<Outcome> = after
        .findings
        .iter()
        .filter(|f| f.rule_id == "xlsx.link.text")
        .map(|f| f.outcome)
        .collect();
    assert_eq!(links, [Outcome::Pass, Outcome::Pass, Outcome::Fail, Outcome::Pass]);
    // The cell comment is legacy VML: kept as it was, and said to be unread.
    let session = Session::open(&real("openpyxl-links.xlsx"), None).unwrap();
    assert!(
        session
            .snapshot()
            .coverage
            .iter()
            .any(|g| g.area == "xlsx-legacy-drawing")
    );
}

#[test]
fn a_chart_openpyxl_drew_gets_a_description() {
    let chart = "xl/drawings/drawing1.xml#a0";
    let picture = "xl/drawings/drawing1.xml#a1";
    let after = fix_and_validate(
        "openpyxl-objects.xlsx",
        &[
            ("xlsx.table.header-row", Outcome::NeedsReview, "xl/worksheets/sheet1.xml"),
            ("xlsx.object.alt-text", Outcome::Fail, chart),
            // openpyxl describes every picture it places as "Picture".
            ("xlsx.object.alt-text", Outcome::NeedsReview, picture),
            ("xlsx.metadata.title", Outcome::Fail, ""),
        ],
        ("xlsx.object.alt-text", chart),
        json!({"description": "Bar chart of sales by region: North leads in both quarters"}),
        &["xl/drawings/drawing1.xml"],
    );
    assert!(
        after
            .findings
            .iter()
            .any(|f| f.target.as_deref() == Some(chart) && f.outcome == Outcome::Pass)
    );
}
