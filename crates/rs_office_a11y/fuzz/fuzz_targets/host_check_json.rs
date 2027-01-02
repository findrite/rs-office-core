// SPDX-License-Identifier: MIT OR Apache-2.0
#![no_main]

// The host rules read a document and the client's capabilities as JSON text
// that a task pane sends. The fuzzer's bytes are that text: the first byte
// chooses the level and where the input divides into the two arguments.
// Whatever they are, the answer is JSON or an error with a code.
#[path = "../../tests/support/mod.rs"]
mod support;

use libfuzzer_sys::fuzz_target;
use support::drive_host;

const CAPABILITIES: &str = r#"{"host":"word","client":"fuzz","snapshot":false,"write":{"fileTitle":true,"language":true,"altText":true,"decorative":true,"heading":true,"list":true,"slideTitle":true,"readingOrder":true,"headerRow":true,"textColor":true,"linkText":true,"sheetName":true,"sheetStructure":true}}"#;

fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else {
        return;
    };
    let level = ["AA", "AAA", "A", ""][usize::from(first & 3)];
    let text = String::from_utf8_lossy(rest);
    let result = if first & 4 == 0 {
        // The document is the fuzzer's; the capabilities are sound.
        drive_host(&text, CAPABILITIES, level)
    } else {
        // Both are the fuzzer's, divided at the first line break.
        let (doc, capabilities) = text.split_once('\n').unwrap_or((&text, ""));
        drive_host(doc, capabilities, level)
    };
    if let Err(why) = result {
        panic!("{why}");
    }
});
