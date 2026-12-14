//! Hands the shell the release version it reports.
//!
//! The shell is its own Cargo workspace, so its package version is not the release. A release
//! moves the root workspace's version (`tools/bump-version.sh`), and the release workflow builds
//! the Linux Flatpak from that same tree into the same GitHub release as the Mac and Windows
//! downloads, so the shell reads that version here and the updater compares it with the tags.

use std::path::Path;

fn main() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let text = std::fs::read_to_string(&manifest)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", manifest.display()));
    let version = workspace_version(&text)
        .unwrap_or_else(|| panic!("no [workspace.package] version in {}", manifest.display()));
    println!("cargo:rustc-env=GOOSIC_RELEASE_VERSION={version}");
}

/// The `version` of the root manifest's `[workspace.package]` table.
fn workspace_version(manifest: &str) -> Option<&str> {
    let mut in_table = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_table = line == "[workspace.package]";
        } else if in_table {
            if let Some(value) = line.strip_prefix("version") {
                let value = value.trim_start().strip_prefix('=')?.trim();
                return value.strip_prefix('"')?.strip_suffix('"');
            }
        }
    }
    None
}
