//! Sets up the Node-API link step and records which source the addon was
//! built from, so a shipped `.node` can always be traced to a commit.
//! `RS_OFFICE_SOURCE_COMMIT` overrides the lookup for builds made outside a
//! checkout.
use std::process::Command;

fn main() {
    napi_build::setup();

    println!("cargo:rerun-if-env-changed=RS_OFFICE_SOURCE_COMMIT");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    // HEAD names a branch and does not change when the branch moves; its log does.
    println!("cargo:rerun-if-changed=../../.git/logs/HEAD");
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let commit = std::env::var("RS_OFFICE_SOURCE_COMMIT")
        .ok()
        .filter(|c| !c.is_empty())
        .or_else(|| git(&["rev-parse", "HEAD"]))
        .unwrap_or_else(|| "unknown".to_string());
    let dirty =
        git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    println!("cargo:rustc-env=RS_OFFICE_SOURCE_COMMIT={commit}");
    println!("cargo:rustc-env=RS_OFFICE_SOURCE_DIRTY={dirty}");
}
