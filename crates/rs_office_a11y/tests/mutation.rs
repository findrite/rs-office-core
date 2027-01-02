// SPDX-License-Identifier: MIT OR Apache-2.0
//! The engine against input nobody wrote on purpose. Three valid packages
//! are damaged several thousand times by a seeded generator (parts cut
//! short, bytes flipped, numbers pushed to the edge of their width, entries
//! said twice, sizes that are not the size) and each result is opened,
//! checked, fixed and saved. Nothing may panic and no limit may be passed.
//! The host rules get the same treatment through their JSON entry point.
//!
//! The runs are deterministic: the same seed gives the same inputs on every
//! machine, so a failure names a round that can be run again. The cargo-fuzz
//! targets in `fuzz/` drive the same routines from a fuzzer's bytes.
//!
//! For a longer soak, `A11Y_MUTATION_SCALE=20` multiplies the number of
//! rounds and `A11Y_MUTATION_SEED=<number>` starts the generators elsewhere.
//! The counts asserted at the end of a run are for the built-in seed only.

mod support;

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use rs_office_a11y::{Code, Limits, Package};
use serde_json::Value;
use support::{
    Choose, Depth, Fate, Parts, RawEntry, XorShift, drive, drive_host, mutate_bytes, mutate_json,
    mutate_parts, raw_entries, raw_zip, seeds, tight_limits, within, zip,
};

fn setting(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

/// A generator for one test: the built-in state, moved by the soak seed.
fn generator(state: u64) -> XorShift {
    XorShift(
        state
            ^ setting("A11Y_MUTATION_SEED")
                .unwrap_or(0)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15),
    )
}

/// Whether this is the built-in run, whose counts are known.
fn built_in() -> bool {
    setting("A11Y_MUTATION_SEED").is_none()
}

/// Runs `body` for each round and gathers what went wrong: a panic, or a
/// limit or contract the routine itself saw broken.
fn rounds<T>(count: usize, mut body: impl FnMut(usize) -> Result<T, String>) -> Vec<T> {
    let count = count * setting("A11Y_MUTATION_SCALE").unwrap_or(1).max(1) as usize;
    let mut results = Vec::with_capacity(count);
    let mut wrong = Vec::new();
    for round in 0..count {
        match catch_unwind(AssertUnwindSafe(|| body(round))) {
            Ok(Ok(result)) => results.push(result),
            Ok(Err(why)) => wrong.push(format!("round {round}: {why}")),
            Err(panic) => {
                let message = panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_string()))
                    .unwrap_or_default();
                wrong.push(format!("round {round} panicked: {message}"));
            },
        }
        if wrong.len() >= 8 {
            break;
        }
    }
    assert!(wrong.is_empty(), "{} input(s) went wrong:\n{}", wrong.len(), wrong.join("\n"));
    results
}

fn tally(fates: &[Fate]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for fate in fates {
        *counts.entry(format!("{fate:?}")).or_default() += 1;
    }
    counts
}

#[test]
fn the_seeds_are_sound_documents_within_the_limits_the_mutations_run_under() {
    for parts in seeds() {
        let bytes = zip(&parts);
        assert_eq!(drive(&bytes, &tight_limits(), Depth::Fix), Ok(Fate::Opened));
        // The hand-written container is read as the ordinary one is.
        let raw = raw_zip(&raw_entries(&parts));
        assert_eq!(drive(&raw, &tight_limits(), Depth::Fix), Ok(Fate::Opened));
        assert_eq!(
            Package::read(&raw).unwrap().hash(),
            Package::read(&bytes).unwrap().hash(),
            "the same parts, whichever writer wrote the container"
        );
    }
}

/// Seven hundred damaged copies of one seed. Every one is opened and checked;
/// every fourth that opens is also traced, fixed, saved and undone.
fn damaged_parts(seed: &Parts, state: u64) {
    let limits = tight_limits();
    let mut rng = generator(state);
    let fates = rounds(700, |round| {
        let mut parts: Parts = seed.clone();
        for _ in 0..=rng.below(3) {
            mutate_parts(&mut parts, &mut rng);
        }
        let depth = if round % 4 == 0 {
            Depth::Fix
        } else {
            Depth::Check
        };
        drive(&zip(&parts), &limits, depth)
    });
    let counts = tally(&fates);
    let of = |fate: Fate| counts.get(&format!("{fate:?}")).copied().unwrap_or(0);
    // The run is only worth something if it reaches both sides of the door.
    if built_in() {
        assert!(of(Fate::Opened) > 150, "{counts:?}");
        assert!(of(Fate::Refused(Code::LimitExceeded)) > 5, "{counts:?}");
        assert!(
            of(Fate::Refused(Code::InvalidPackage)) + of(Fate::Refused(Code::UnsupportedFormat))
                > 5,
            "{counts:?}"
        );
    }
    println!("{counts:?}");
}

#[test]
fn damaged_word_parts_never_panic_and_never_pass_a_limit() {
    damaged_parts(&support::docx(), 0x5EED_0FF1_CE00_0001);
}

#[test]
fn damaged_powerpoint_parts_never_panic_and_never_pass_a_limit() {
    damaged_parts(&support::pptx(), 0x5EED_0FF1_CE00_0005);
}

#[test]
fn damaged_excel_parts_never_panic_and_never_pass_a_limit() {
    damaged_parts(&support::xlsx(), 0x5EED_0FF1_CE00_0006);
}

#[test]
fn a_damaged_container_never_panics() {
    let files: Vec<Vec<u8>> = seeds().iter().map(|parts| zip(parts)).collect();
    let stored: Vec<Vec<u8>> = seeds()
        .iter()
        .map(|parts| raw_zip(&raw_entries(parts)))
        .collect();
    let limits = tight_limits();
    let mut rng = generator(0x5EED_0FF1_CE00_0002);
    let fates = rounds(2_000, |round| {
        let pool = if round % 2 == 0 { &files } else { &stored };
        let mut bytes = pool[rng.below(pool.len())].clone();
        match rng.below(5) {
            // Cut short: at any byte, and often inside the directory at the end.
            0 => bytes.truncate(rng.below(bytes.len() + 1)),
            1 => {
                let keep = bytes.len() - rng.below(64.min(bytes.len()));
                bytes.truncate(keep);
            },
            // The last hundred bytes are the directory's own record.
            2 => {
                let tail = bytes.len().saturating_sub(100);
                let at = tail + rng.below(bytes.len() - tail);
                bytes[at] = rng.byte();
            },
            // Bytes that were never a ZIP file.
            3 => {
                bytes = (0..rng.below(600)).map(|_| rng.byte()).collect();
                if rng.below(2) == 0 {
                    bytes.splice(0..0, *b"PK\x03\x04");
                }
            },
            _ => {
                for _ in 0..=rng.below(2) {
                    mutate_bytes(&mut bytes, &mut rng);
                }
            },
        }
        drive(&bytes, &limits, Depth::Check)
    });
    let counts = tally(&fates);
    let refused = counts
        .get(&format!("{:?}", Fate::Refused(Code::InvalidPackage)))
        .copied()
        .unwrap_or(0);
    assert!(!built_in() || refused > 500, "{counts:?}");
    println!("{counts:?}");
}

#[test]
fn two_entries_of_one_name_are_refused_whichever_comes_first() {
    for parts in seeds() {
        for at in 0..parts.len() {
            for (changed, first) in [(false, false), (true, false), (true, true)] {
                let mut entries = raw_entries(&parts);
                let mut twin = RawEntry {
                    name: parts[at].0.clone(),
                    data: parts[at].1.clone(),
                    declared: None,
                };
                if changed {
                    // A reader that takes the first and one that takes the
                    // last would see two different documents.
                    twin.data = b"<other/>".to_vec();
                }
                if first {
                    entries.insert(0, twin);
                } else {
                    entries.push(twin);
                }
                let bytes = raw_zip(&entries);
                let error = Package::read(&bytes)
                    .err()
                    .unwrap_or_else(|| panic!("two entries named {} were accepted", parts[at].0));
                assert_eq!(error.code, Code::InvalidPackage, "{}", error.message);
                assert_eq!(
                    drive(&bytes, &Limits::default(), Depth::Check),
                    Ok(Fate::Refused(Code::InvalidPackage))
                );
            }
        }
    }
}

#[test]
fn the_size_an_entry_declares_is_not_believed() {
    let parts = support::docx();
    let with = |data: Vec<u8>, declared: u32| {
        let mut entries = raw_entries(&parts);
        entries.push(RawEntry {
            name: "word/media/padding.bin".to_string(),
            data,
            declared: Some(declared),
        });
        raw_zip(&entries)
    };
    let limits = tight_limits();
    let over = limits.max_entry_bytes as usize + 1;

    // More than the limit, said to be ten bytes: refused, by the limit or as
    // a file that contradicts itself, and never read in.
    let understated = with(vec![b'x'; over], 10);
    let error = Package::read_with(&understated, &limits).unwrap_err();
    assert!(matches!(error.code, Code::LimitExceeded | Code::InvalidPackage), "{error:?}");
    // The same entry at its true size is past the limit, and one byte fewer
    // is a package within every limit.
    let honest = with(vec![b'x'; over], over as u32);
    assert_eq!(drive(&honest, &limits, Depth::Check), Ok(Fate::Refused(Code::LimitExceeded)));
    let allowed = with(vec![b'x'; over - 1], over as u32 - 1);
    assert_eq!(drive(&allowed, &limits, Depth::Fix), Ok(Fate::Opened));

    // Ten bytes said to be four gigabytes, or said to be nothing: refused,
    // or read as the ten bytes they are; memory is never set aside on the
    // header's word.
    for (declared, limits) in [
        (u32::MAX, Limits::default()),
        (u32::MAX, tight_limits()),
        (400 << 20, Limits::default()),
        (0, tight_limits()),
    ] {
        let bytes = with(b"0123456789".to_vec(), declared);
        match Package::read_with(&bytes, &limits) {
            Ok(package) => {
                within(&package, bytes.len(), &limits).unwrap();
                assert_eq!(package.get("word/media/padding.bin").map(<[u8]>::len), Some(10));
            },
            Err(error) => assert!(
                matches!(error.code, Code::LimitExceeded | Code::InvalidPackage),
                "{error:?}"
            ),
        }
        assert!(drive(&bytes, &limits, Depth::Check).is_ok());
    }

    // Every entry of every seed lying about its size, one at a time.
    let mut rng = generator(0x5EED_0FF1_CE00_0003);
    rounds(600, |_| {
        let seeds = seeds();
        let mut entries = raw_entries(&seeds[rng.below(seeds.len())]);
        let at = rng.below(entries.len());
        entries[at].declared = Some([0, 1, 7, 1 << 16, 1 << 24, 1 << 31, u32::MAX][rng.below(7)]);
        drive(&raw_zip(&entries), &limits, Depth::Check)
    });
}

#[test]
fn damaged_host_requests_never_panic_and_are_answered_or_refused_with_a_code() {
    let corpus: Value = serde_json::from_str(include_str!("data/host_parity.json")).unwrap();
    let cases = corpus["cases"].as_array().unwrap();
    let mut rng = generator(0x5EED_0FF1_CE00_0004);
    let answers = rounds(3_000, |_| {
        let case = &cases[rng.below(cases.len())];
        let mut doc = case["doc"].clone();
        let mut capabilities = case["capabilities"].clone();
        let level = ["AA", "AA", "AA", "AAA", "A", "", "aa"][rng.below(7)];
        match rng.below(6) {
            // The text itself damaged, as a broken client would send it.
            0 => {
                let mut bytes = doc.to_string().into_bytes();
                for _ in 0..=rng.below(2) {
                    mutate_bytes(&mut bytes, &mut rng);
                }
                let text = String::from_utf8_lossy(&bytes);
                return drive_host(&text, &capabilities.to_string(), level);
            },
            1 => {
                let bytes: Vec<u8> = (0..rng.below(200)).map(|_| rng.byte()).collect();
                let text = String::from_utf8_lossy(&bytes);
                return drive_host(&text, &text, level);
            },
            2 => mutate_json(&mut capabilities, &mut rng),
            // Well-formed JSON whose values are not what the schema says.
            _ => {
                for _ in 0..=rng.below(3) {
                    mutate_json(&mut doc, &mut rng);
                }
            },
        }
        drive_host(&doc.to_string(), &capabilities.to_string(), level)
    });
    let answered = answers.iter().filter(|a| **a).count();
    println!("{answered} of {} requests were answered", answers.len());
    if built_in() {
        assert!(answered > 300, "{answered} of {} requests were answered", answers.len());
        assert!(answers.len() - answered > 300, "{answered} of {} were answered", answers.len());
    }
}
