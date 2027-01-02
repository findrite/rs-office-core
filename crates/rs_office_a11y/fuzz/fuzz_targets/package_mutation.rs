// SPDX-License-Identifier: MIT OR Apache-2.0
#![no_main]

// Whole-file fuzzing seldom gets past the ZIP directory and the checksums of
// its entries. Here the fuzzer's bytes are the script of a mutation instead:
// which of three valid packages to start from, which parts to damage and
// how. The container is then written properly around the damaged parts, so
// every input reaches the XML reader, the extractors, the rules and the
// patcher. The first byte also chooses the container: the ordinary writer,
// or the hand-written one, which can say an entry twice.
#[path = "../../tests/support/mod.rs"]
mod support;

use libfuzzer_sys::fuzz_target;
use support::{
    Choose, Depth, FromBytes, RawEntry, drive, mutate_parts, raw_entries, raw_zip, seeds,
    tight_limits, zip,
};

fuzz_target!(|data: &[u8]| {
    let mut choose = FromBytes(data);
    let seeds = seeds();
    let mut parts = seeds[choose.below(seeds.len())].clone();
    let container = choose.below(4);
    while !choose.is_empty() {
        mutate_parts(&mut parts, &mut choose);
    }
    let bytes = match container {
        0 => {
            let mut entries = raw_entries(&parts);
            if let Some(first) = parts.first() {
                entries.push(RawEntry {
                    name: first.0.clone(),
                    data: first.1.clone(),
                    declared: None,
                });
            }
            raw_zip(&entries)
        },
        1 => raw_zip(&raw_entries(&parts)),
        _ => zip(&parts),
    };
    if let Err(why) = drive(&bytes, &tight_limits(), Depth::Fix) {
        panic!("{why}");
    }
});
