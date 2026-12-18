// SPDX-License-Identifier: MIT OR Apache-2.0
//! The accessibility workflow from the command line, natively.
//!
//! ```text
//! cargo run --features a11y --example a11y -- snapshot  in.docx           > snapshot.json
//! cargo run --features a11y --example a11y -- check     in.pptx           > report.json
//! cargo run --features a11y --example a11y -- propose   in.xlsx           > proposals.json
//! cargo run --features a11y --example a11y -- summary   in.docx
//! cargo run --features a11y --example a11y -- apply     in.docx changes.json out.docx > result.json
//! ```
//!
//! `apply` reads a change set, or a bare list of operations which it wraps
//! for the current revision, writes the patched package and prints the patch
//! result followed by what a fresh read of the written file shows.

use std::process::ExitCode;

use office_oxide::a11y::{ChangeSet, Operation, Outcome, Session};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        },
    }
}

fn open(path: &str) -> Result<Session, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    Session::open(&bytes, None).map_err(|e| e.to_json())
}

fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

fn run(args: &[String]) -> Result<(), String> {
    let usage = "usage: a11y <snapshot|check|propose|summary> <file>  |  a11y apply <file> <changes.json> <out>";
    let (command, path) = (args.first().ok_or(usage)?, args.get(1).ok_or(usage)?);
    let mut session = open(path)?;
    match command.as_str() {
        "snapshot" => println!("{}", json(session.snapshot())),
        "check" => println!("{}", json(&session.check())),
        "propose" => println!("{}", json(&session.proposals())),
        "summary" => {
            let snap = session.snapshot();
            let report = session.check();
            println!(
                "{} {:?} revision {} hash {}",
                snap.document_id,
                snap.format,
                snap.revision,
                &snap.package_hash[..12]
            );
            println!(
                "  parts {} ({} read), nodes {}, coverage gaps {}",
                snap.parts.len(),
                snap.parts.iter().filter(|p| p.interpreted).count(),
                snap.nodes.len(),
                snap.coverage.len()
            );
            for gap in &snap.coverage {
                println!("  gap  {}: {}", gap.area, gap.detail);
            }
            for rule in &report.rules {
                println!(
                    "  {:<28} {:<20} pass {:>4} fail {:>3} review {:>3} other {:>3}",
                    rule.rule_id,
                    rule.status,
                    rule.pass,
                    rule.fail,
                    rule.needs_review,
                    rule.unsupported
                );
            }
            for f in report
                .findings
                .iter()
                .filter(|f| f.outcome != Outcome::Pass)
                .take(40)
            {
                println!("  {:?} {} — {} [{}]", f.outcome, f.rule_id, f.title, f.location.label);
            }
            println!("  proposals {}", session.proposals().proposals.len());
        },
        "apply" => {
            let (changes, out) = (args.get(2).ok_or(usage)?, args.get(3).ok_or(usage)?);
            let text = std::fs::read_to_string(changes).map_err(|e| format!("{changes}: {e}"))?;
            let set: ChangeSet = match serde_json::from_str::<Vec<Operation>>(&text) {
                Ok(operations) => session.change_set(operations),
                Err(_) => serde_json::from_str(&text).map_err(|e| format!("{changes}: {e}"))?,
            };
            let result = session.apply(&set).map_err(|e| e.to_json())?;
            println!("{}", json(&result));
            if result.committed {
                std::fs::write(out, session.bytes().map_err(|e| e.to_json())?)
                    .map_err(|e| format!("{out}: {e}"))?;
                let reopened = open(out)?;
                eprintln!(
                    "reopened {out}: hash {} (session {})",
                    &reopened.package_hash()[..12],
                    &session.package_hash()[..12]
                );
            }
        },
        _ => return Err(usage.to_string()),
    }
    Ok(())
}
