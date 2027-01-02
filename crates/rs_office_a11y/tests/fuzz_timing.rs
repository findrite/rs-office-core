// SPDX-License-Identifier: MIT OR Apache-2.0
//! Where the time of one `package_mutation` fuzz run goes, measured over the
//! corpus a fuzz run left in `fuzz/corpus/package_mutation`. Not a test of
//! behaviour: it prints, and fails only when an input takes longer than a
//! person would wait.
//!
//!   cargo test -p rs_office_a11y --release --test fuzz_timing -- --ignored --nocapture
#[allow(dead_code)]
mod support;

use std::time::{Duration, Instant};

use support::{Choose, Depth, FromBytes, RawEntry, drive, mutate_parts, raw_entries, raw_zip, seeds, tight_limits, zip};

#[test]
#[ignore = "reads a fuzz corpus; run by hand after a fuzz run"]
fn where_a_package_mutation_run_spends_its_time() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/corpus/package_mutation");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        println!("no corpus in {}", dir.display());
        return;
    };
    let mut stages = [Duration::ZERO; 4];
    let mut slowest: (Duration, String, usize, usize, [Duration; 4]) = (Duration::ZERO, String::new(), 0, 0, stages);
    let mut count = 0usize;
    for entry in entries.flatten() {
        let data = std::fs::read(entry.path()).unwrap();
        let mut own = [Duration::ZERO; 4];
        let t = Instant::now();
        let seeds = seeds();
        own[0] = t.elapsed();
        let t = Instant::now();
        let mut choose = FromBytes(&data);
        let mut parts = seeds[choose.below(seeds.len())].clone();
        let container = choose.below(4);
        while !choose.is_empty() {
            mutate_parts(&mut parts, &mut choose);
        }
        own[1] = t.elapsed();
        let t = Instant::now();
        let bytes = match container {
            0 => {
                let mut entries = raw_entries(&parts);
                if let Some(first) = parts.first() {
                    entries.push(RawEntry { name: first.0.clone(), data: first.1.clone(), declared: None });
                }
                raw_zip(&entries)
            },
            1 => raw_zip(&raw_entries(&parts)),
            _ => zip(&parts),
        };
        own[2] = t.elapsed();
        let t = Instant::now();
        drive(&bytes, &tight_limits(), Depth::Fix).unwrap();
        own[3] = t.elapsed();
        for (sum, one) in stages.iter_mut().zip(own) {
            *sum += one;
        }
        let total: Duration = own.iter().sum();
        if total > slowest.0 {
            slowest = (total, entry.file_name().to_string_lossy().into_owned(), data.len(), bytes.len(), own);
        }
        count += 1;
    }
    let all: Duration = stages.iter().sum();
    println!("{count} inputs, {all:?} in all, {:?} each on average", all / count.max(1) as u32);
    for (name, spent) in ["building the three seed packages", "mutating the parts", "writing the container", "open, check, fix, save, reopen"].iter().zip(stages) {
        println!("  {name}: {spent:?} ({:.0}%)", 100.0 * spent.as_secs_f64() / all.as_secs_f64().max(1e-9));
    }
    println!(
        "slowest input: {} ({} script bytes, package of {} bytes): {:?} [seeds {:?}, mutate {:?}, container {:?}, engine {:?}]",
        slowest.1, slowest.2, slowest.3, slowest.0, slowest.4[0], slowest.4[1], slowest.4[2], slowest.4[3]
    );
    assert!(slowest.0 < Duration::from_secs(2), "one input took {:?}", slowest.0);
}
