#!/bin/sh
# Checks that copies of Goosic already installed will be offered a version before it ships.
#
#   sh tools/check-updaters.sh <x.y.z | x.y.z-beta.N>
#
# An updater that cannot see a release cannot be fixed by one. 0.4.7 beta 1 could not read
# x.y.z-beta.N names, so it called itself up to date through every beta that followed. This takes
# the update rules out of the last few published versions, exactly as they shipped, and asks each
# one whether it would offer the new version: from GitHub's release list, or in versions that read
# the update feed, from that feed as this checkout writes it and as they write it for themselves.
#
# GOOSIC_UPDATERS is how many earlier versions to ask; 3 unless set. Versions up to 0.4.7 beta 1
# are known to fail for a beta, which is the bug this exists to catch.
set -eu

version=${1:-}
printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[1-9][0-9]?)?$' \
    || { echo "Usage: sh tools/check-updaters.sh <x.y.z | x.y.z-beta.N>" >&2; exit 2; }
cd "$(dirname "$0")/.."

# "<build number> <commit> <tag>" for each published version below the new one, newest first. The
# remote's tags are read rather than the clone's, because v0.4.7 was moved after it was first
# pushed and a clone keeps the old one.
build_of() {
    printf '%s\n' "$1" | sed 's/^v//; s/-beta\./ /' | awk '{
        split($1, v, "."); print ((v[1] * 10000 + v[2] * 100 + v[3]) * 100) + ($2 == "" ? 99 : $2) }'
}
new_build=$(build_of "$version")
remote_tags=$(git ls-remote --tags --refs origin 'refs/tags/v*')
shipped=$(printf '%s\n' "$remote_tags" | while read -r commit ref; do
    tag=${ref#refs/tags/}
    printf '%s\n' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$' || continue
    build=$(build_of "$tag")
    [ "$build" -lt "$new_build" ] || continue
    echo "$build $commit $tag"
done | sort -rn | head -n "${GOOSIC_UPDATERS:-3}")
[ -n "$shipped" ] || { echo "No earlier version was found to check." >&2; exit 1; }

# A crate of its own, inside target/ so it is ignored and its relative path to this checkout's
# rules holds on every system.
crate=target/check-updaters
mkdir -p "$crate/src"
cat > "$crate/Cargo.toml" <<'TOML'
[package]
name = "check-updaters"
version = "0.0.0"
edition = "2021"

[workspace]

[features]
feed = []

[dependencies]
goosic-shell-support = { path = "../../crates/goosic-shell-support" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "1"
TOML
cp Cargo.lock "$crate/Cargo.lock"
cat > "$crate/src/main.rs" <<'RUST'
#![allow(dead_code)]
// `updates` and `update_feed` are an earlier version's; `goosic_shell_support` is this checkout's.
#[cfg(feature = "feed")]
mod update_feed;
mod updates;

use updates::UpdateChannel;

/// Each place this version learns of a release from, and whether it offers `new` from there.
#[cfg(not(feature = "feed"))]
fn offers(current: &str, new: &str, channel: UpdateChannel) -> Vec<(String, bool)> {
    let release = |tag: &str| updates::ReleaseInfo {
        tag: format!("v{tag}"),
        draft: false,
        prerelease: tag.contains("-beta."),
    };
    let releases = [release(new), release(current)];
    let chosen = updates::choose_release(Some(current), channel, &releases);
    vec![("the release list".to_owned(), chosen == Some(0))]
}

#[cfg(feature = "feed")]
fn offers(current: &str, new: &str, channel: UpdateChannel) -> Vec<(String, bool)> {
    let base = "https://github.com/AnalogicGoose/GoosicReborn/releases";
    let assets: Vec<_> = ["windows-x64-setup.exe", "linux-x86_64.AppImage"]
        .iter()
        .map(|file| {
            let file = format!("Goosic-{new}-{file}");
            serde_json::json!({
                "name": file,
                "browser_download_url": format!("{base}/download/v{new}/{file}"),
                "digest": format!("sha256:{}", "0".repeat(64)),
            })
        })
        .collect();
    let list = serde_json::json!([{
        "tag_name": format!("v{new}"), "draft": false, "prerelease": new.contains("-beta."),
        "html_url": format!("{base}/tag/v{new}"), "assets": assets,
    }])
    .to_string();
    let published = goosic_shell_support::update_feed::build_feed(&list).unwrap();
    let own = update_feed::build_feed(&list).unwrap_or_default();
    let mut answers = Vec::new();
    for platform in [update_feed::WINDOWS_X64, update_feed::LINUX_X86_64] {
        for (source, feed) in [("the published feed", &published), ("its own feed", &own)] {
            let wanted = update_feed::Wanted::Newer;
            let offer = update_feed::choose(feed, Some(current), platform, channel, wanted);
            // A Flatpak's own rules list only Flatpaks, and Linux ships an AppImage since 0.5.0. They
            // are used only while the published feed cannot be read, and that one names the AppImage.
            if platform == update_feed::LINUX_X86_64 && source == "its own feed" && !own.contains("AppImage") {
                println!("  not asked: {source} on {platform} knows no AppImage; the published feed has to offer it");
                continue;
            }
            answers.push((format!("{source} on {platform}"), matches!(offer, Ok(Some(_)))));
        }
    }
    answers
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let (current, new) = (arguments.next().unwrap(), arguments.next().unwrap());
    let mut channels = vec![("experimental", UpdateChannel::Experimental)];
    if !new.contains("-beta.") {
        channels.push(("stable", UpdateChannel::Stable));
    }
    let mut failed = false;
    for (name, channel) in channels {
        for (source, offered) in offers(&current, &new, channel) {
            let answer = if offered { "offered" } else { "NOT OFFERED" };
            println!("  {answer} on {name}, from {source}");
            failed |= !offered;
        }
    }
    std::process::exit(i32::from(failed));
}
RUST

failed=""
checked=0
# Read from a file, so the loop runs in this shell and what it counts survives it.
printf '%s\n' "$shipped" > "$crate/shipped"
while read -r _ commit tag; do
    git cat-file -e "$commit^{commit}" 2>/dev/null \
        || git fetch --quiet --no-tags --depth=1 origin "refs/tags/$tag"
    rules=crates/goosic-shell-support/src
    if ! git cat-file -e "$commit:$rules/updates.rs" 2>/dev/null; then
        echo "$tag has no shared update rule to check."
        continue
    fi
    git show "$commit:$rules/updates.rs" > "$crate/src/updates.rs"
    feature=""
    if git cat-file -e "$commit:$rules/update_feed.rs" 2>/dev/null; then
        git show "$commit:$rules/update_feed.rs" > "$crate/src/update_feed.rs"
        feature="--features feed"
    fi
    echo "$tag:"
    checked=$((checked + 1))
    # A build that fails counts as a failure too: an updater nobody could check is not a pass.
    # shellcheck disable=SC2086 # $feature is empty or two words.
    cargo run --quiet --manifest-path "$crate/Cargo.toml" --target-dir "$crate/target" $feature \
        -- "${tag#v}" "$version" </dev/null || failed="$failed $tag"
done < "$crate/shipped"

[ "$checked" -gt 0 ] || { echo "None of the earlier versions could be checked." >&2; exit 1; }
if [ -n "$failed" ]; then
    echo "Installed copies of$failed would not be offered $version." >&2
    exit 1
fi
echo "Installed copies will be offered $version."
