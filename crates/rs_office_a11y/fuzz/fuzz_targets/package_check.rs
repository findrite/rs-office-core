// SPDX-License-Identifier: MIT OR Apache-2.0
#![no_main]

// The fuzzer's bytes as the file itself: opened as a package under limits
// small enough to reach, then checked, traced, fixed, saved and undone. The
// routine returns an error when it sees a limit passed or a contract broken,
// which is a finding as much as a panic is.
#[path = "../../tests/support/mod.rs"]
mod support;

use libfuzzer_sys::fuzz_target;
use support::{Depth, drive, tight_limits};

fuzz_target!(|data: &[u8]| {
    if let Err(why) = drive(data, &tight_limits(), Depth::Fix) {
        panic!("{why}");
    }
});
