// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the read did not reach, said out loud: a header, footer or note the
//! client could not open, tabs it could not list, comments nobody checks,
//! and changes that are tracked. Without these a file with an unread part
//! would look the same as a file without one.

use serde_json::{Value, json};

use super::Ctx;
use super::rules::{Found, file_anchor, sc_info};

/// One review finding for each story that was not read, one when the tabs
/// could not be listed, one when there are comments.
pub fn story_coverage(ctx: &Ctx) -> Vec<Value> {
    let Some(coverage) = &ctx.doc.coverage else {
        return Vec::new();
    };
    let base = |variant, anchor| Found {
        variant: Some(variant),
        ..Found::new("story-coverage", "structure", sc_info(), "review", anchor)
    };
    let mut out: Vec<Value> = coverage
        .not_read
        .iter()
        .map(|story| {
            let mut anchor = file_anchor();
            anchor["story"] = json!(story);
            base(story.as_str(), anchor).build()
        })
        .collect();
    if coverage.tabs.as_ref().is_some_and(|t| t.unreadable()) {
        out.push(base("tabs", file_anchor()).build());
    }
    let comments = coverage
        .comments
        .as_ref()
        .and_then(|c| c.value().copied())
        .unwrap_or(0.0);
    if comments > 0.0 {
        out.push(
            Found {
                params: Some(json!({"count": super::rules::num(comments)})),
                ..base("comments", file_anchor())
            }
            .build(),
        );
    }
    out
}

/// Tracked changes do not stop a fix. The author is told that the fix will
/// be one more change to review, or that changes still await review.
pub fn tracked_changes(ctx: &Ctx) -> Vec<Value> {
    let Some(tracking) = ctx.doc.coverage.as_ref().and_then(|c| c.tracking.as_ref()) else {
        return Vec::new();
    };
    let base = |variant| Found {
        variant: Some(variant),
        ..Found::new("tracked-changes", "structure", sc_info(), "review", file_anchor())
    };
    if tracking.unreadable() {
        return vec![base("unreadable").build()];
    }
    if tracking.value() == Some(&true) {
        return vec![base("tracking").build()];
    }
    let count = ctx
        .doc
        .coverage
        .as_ref()
        .and_then(|c| c.pending_changes.as_ref())
        .and_then(|p| p.value().copied())
        .unwrap_or(0.0);
    if count > 0.0 {
        vec![
            Found {
                params: Some(json!({"count": super::rules::num(count)})),
                ..base("pending")
            }
            .build(),
        ]
    } else {
        Vec::new()
    }
}
