// SPDX-License-Identifier: MPL-2.0
// Shared build identity for the desktop app and libretro core.
fn git(args: &[&str]) -> Option<String> {
    std::process::Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn main() {
    let commit = git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let short_commit = commit.get(..8).unwrap_or(&commit);
    let version = std::env::var("CARGO_PKG_VERSION").expect("Cargo package version");
    println!("cargo:rustc-env=TOP_APP_VERSION=Tower of Power {version} ({short_commit})");
    println!("cargo:rustc-env=TOP_GIT_COMMIT={commit}");
    println!(
        "cargo:rustc-env=TOP_BUILD_PROFILE={}",
        std::env::var("PROFILE").unwrap_or_default()
    );
    println!("cargo:rerun-if-changed=../../build.rs");
    // Resolve real paths, including linked worktrees and packed references.
    let mut refs = vec!["HEAD".to_owned(), "packed-refs".to_owned()];
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        refs.push(branch);
    }
    for reference in refs {
        if let Some(path) = git(&["rev-parse", "--git-path", &reference]) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}
