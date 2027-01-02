// SPDX-License-Identifier: MIT OR Apache-2.0
//! Print the theme palette and fonts of a .docx / .pptx / .xlsx as our
//! engine reads them and as BetterOffice reads them, side by side.
//!
//! ```text
//! cargo run --offline --manifest-path tools/betteroffice_oracle/Cargo.toml \
//!     --bin theme_demo -- path/to/file.pptx
//! ```
//!
//! With no file of your own, write the oracle's synthetic packages first:
//!
//! ```text
//! ... --bin theme_demo -- --write-fixtures target/oracle/fixtures
//! ... --bin theme_demo -- target/oracle/fixtures/style.pptx
//! ```
//!
//! The theme part is the same DrawingML in all three formats, so one
//! BetterOffice reader (`docx_parse::parse_theme`) is used for all of them;
//! BetterOffice's spreadsheet crates are not linked.
//!
//! Exit code 0 when every value agrees, 1 when any differs, 2 on bad input.

use std::process::ExitCode;

use betteroffice_oracle::{print_table, themes};

fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: theme_demo <file.docx|file.pptx|file.xlsx>\n       theme_demo --write-fixtures <directory>");
        return ExitCode::from(2);
    };
    if path == "--write-fixtures" {
        let Some(dir) = std::env::args().nth(2) else {
            eprintln!("usage: theme_demo --write-fixtures <directory>");
            return ExitCode::from(2);
        };
        let files = [
            ("style.docx", betteroffice_oracle::fixtures::style_docx()),
            ("style.pptx", betteroffice_oracle::fixtures::style_pptx()),
            ("style.xlsx", betteroffice_oracle::fixtures::style_xlsx()),
        ];
        if let Err(error) = std::fs::create_dir_all(&dir) {
            eprintln!("cannot create {dir}: {error}");
            return ExitCode::from(2);
        }
        for (name, bytes) in files {
            let target = std::path::Path::new(&dir).join(name);
            if let Err(error) = std::fs::write(&target, bytes) {
                eprintln!("cannot write {}: {error}", target.display());
                return ExitCode::from(2);
            }
            println!("wrote {}", target.display());
        }
        return ExitCode::SUCCESS;
    }
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("cannot read {path}: {error}");
            return ExitCode::from(2);
        },
    };
    let package = match rs_office_a11y::Package::read(&bytes) {
        Ok(package) => package,
        Err(error) => {
            eprintln!("not a readable package: {error:?}");
            return ExitCode::from(2);
        },
    };
    let parts = themes::parts(&package);
    if parts.is_empty() {
        println!("{path}: no theme part in the package");
        return ExitCode::SUCCESS;
    }
    let mut differs = false;
    for part in parts {
        match themes::compare(&package, &part) {
            Ok(rows) => {
                differs |= rows.iter().any(|r| r[3] == "DIFFER");
                print_table(
                    &format!("{path} :: {part}"),
                    &["slot", "rs_office_a11y", "BetterOffice", "verdict"],
                    &rows,
                );
            },
            Err(error) => {
                eprintln!("{part}: BetterOffice could not read it: {error}");
                differs = true;
            },
        }
    }
    if differs {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
