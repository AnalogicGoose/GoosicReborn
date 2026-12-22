//! The update feed Windows and Linux read, and the rule that picks a release from it.
//!
//! The feed is one JSON file that lists published releases by build number, the number
//! [`ReleaseVersion::build_number`] derives and the Mac's Sparkle feed already carries. A copy
//! compares that number with its own and never reads a version name out of the feed. That matters
//! because an installed copy cannot be corrected from here: 0.4.7 beta 1 could only read plain
//! `x.y.z` names, so when releases began to be called `x.y.z-beta.N` it reported itself up to
//! date through every one of them.
//!
//! [`build_feed`] writes the feed from GitHub's own release list, so nothing in it is typed by
//! hand, and `.github/workflows/update-feed.yml` runs it whenever a release is published, edited
//! or withdrawn. A copy that cannot reach the published feed writes the same one for itself from
//! that list, so there is one rule either way. [`choose`] reads it. Every field an installed copy depends on is frozen: add
//! fields, never rename one or change what it means.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::updates::{parse_release_version, published_version, UpdateChannel};

/// The Windows installer's key in a feed item's downloads.
pub const WINDOWS_X64: &str = "windows-x64";
/// The Linux download's key in a feed item's downloads.
pub const LINUX_X86_64: &str = "linux-x86_64";

/// Which release file each platform installs, by the end of its name, the first a release has.
///
/// Linux shipped as a Flatpak until the GPUI shell, which is an AppImage. Installed Flatpaks open
/// whatever this key names in the browser, so the same key is how they are offered the AppImage. An
/// earlier release that has only the Flatpak keeps its entry; a copy that is an AppImage refuses it.
const PLATFORM_FILES: [(&str, &[&str]); 2] = [
    (WINDOWS_X64, &["-windows-x64-setup.exe"]),
    (
        LINUX_X86_64,
        &["-linux-x86_64.AppImage", "-linux-x86_64.flatpak"],
    ),
];

/// Where every offered file has to come from. The feed names the download, and this is what stops
/// a changed feed from sending an installer somewhere else.
const DOWNLOADS: &str = "https://github.com/AnalogicGoose/GoosicReborn/releases/download/";
const PAGES: &str = "https://github.com/AnalogicGoose/GoosicReborn/releases/";

/// How many releases of each channel the feed lists. Only the newest is ever offered; the rest
/// cover a newest release that has no file for one platform.
const KEPT_PER_CHANNEL: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedDownload {
    pub name: String,
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedItem {
    /// The number copies compare. It only ever rises.
    pub build: u64,
    /// The version as a tag spells it, "0.4.8-beta.2". Shown and logged, never compared.
    pub version: String,
    /// What a person reads: "0.4.8 beta 2".
    pub title: String,
    /// `stable` or `experimental`. An item on any other channel is offered to nobody.
    pub channel: String,
    pub page: String,
    pub downloads: BTreeMap<String, FeedDownload>,
}

/// What a check asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    /// Only a release newer than this copy.
    Newer,
    /// The newest release even when this copy already reports it, to repair an installation.
    /// Never an older one, because leaving the experimental channel never downgrades.
    Reinstall,
}

/// The release a check offers on one platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeedOffer {
    pub build: u64,
    pub version: String,
    pub title: String,
    pub page: String,
    pub name: String,
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FeedError {
    #[error("the update feed is not readable: {0}")]
    Unreadable(String),
    #[error("the update feed lists no releases")]
    Empty,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    /// `sha256:<hex>`, computed by GitHub when the file was uploaded.
    digest: Option<String>,
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn trusted(download: &FeedDownload) -> bool {
    download.url.starts_with(DOWNLOADS) && is_sha256(&download.sha256)
}

/// Writes the feed from GitHub's release list, newest first.
///
/// Drafts, platform test builds, and files without a checksum are left out, and a release with a
/// file for neither platform is not listed.
pub fn build_feed(releases: &str) -> Result<String, FeedError> {
    let releases: Vec<GitHubRelease> =
        serde_json::from_str(releases).map_err(|error| FeedError::Unreadable(error.to_string()))?;
    let mut items: Vec<FeedItem> = releases.iter().filter_map(feed_item).collect();
    items.sort_by_key(|item| std::cmp::Reverse(item.build));
    let mut kept: BTreeMap<String, usize> = BTreeMap::new();
    items.retain(|item| {
        let count = kept.entry(item.channel.clone()).or_default();
        *count += 1;
        *count <= KEPT_PER_CHANNEL
    });
    if items.is_empty() {
        return Err(FeedError::Empty);
    }
    let feed = serde_json::json!({ "schema": 1, "items": items });
    let mut text = serde_json::to_string_pretty(&feed)
        .map_err(|error| FeedError::Unreadable(error.to_string()))?;
    text.push('\n');
    Ok(text)
}

fn feed_item(release: &GitHubRelease) -> Option<FeedItem> {
    if release.draft {
        return None;
    }
    let version = published_version(&release.tag_name, release.prerelease)?;
    let downloads: BTreeMap<String, FeedDownload> = PLATFORM_FILES
        .iter()
        .filter_map(|(platform, endings)| {
            let asset = endings
                .iter()
                .find_map(|ending| release.assets.iter().find(|a| a.name.ends_with(ending)))?;
            let download = FeedDownload {
                name: asset.name.clone(),
                url: asset.browser_download_url.clone(),
                sha256: asset
                    .digest
                    .as_deref()?
                    .strip_prefix("sha256:")?
                    .to_ascii_lowercase(),
            };
            trusted(&download).then(|| ((*platform).to_owned(), download))
        })
        .collect();
    if downloads.is_empty() {
        return None;
    }
    Some(FeedItem {
        build: version.build_number()?,
        version: version.spelled(),
        title: version.label(),
        channel: if release.prerelease {
            "experimental"
        } else {
            "stable"
        }
        .to_owned(),
        page: release.html_url.clone(),
        downloads,
    })
}

/// The release the feed offers a copy running `current`, or `None` when there is none.
///
/// An error means the feed itself could not be used, which is when a shell writes one for itself
/// with [`build_feed`]; an item that cannot be read is skipped instead, so one written for a later
/// version of Goosic does not hide the others. A development build (`current` unknown) is never
/// offered anything.
pub fn choose(
    feed: &str,
    current: Option<&str>,
    platform: &str,
    channel: UpdateChannel,
    wanted: Wanted,
) -> Result<Option<FeedOffer>, FeedError> {
    let feed: Value =
        serde_json::from_str(feed).map_err(|error| FeedError::Unreadable(error.to_string()))?;
    let items = feed
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| FeedError::Unreadable("it has no list of releases".to_owned()))?;
    let items: Vec<FeedItem> = items
        .iter()
        .filter_map(|item| FeedItem::deserialize(item).ok())
        .collect();
    if items.is_empty() {
        return Err(FeedError::Empty);
    }
    let Some(current) = current
        .and_then(parse_release_version)
        .and_then(|version| version.build_number())
    else {
        return Ok(None);
    };
    Ok(items
        .into_iter()
        .filter(|item| match item.channel.as_str() {
            "stable" => true,
            "experimental" => channel == UpdateChannel::Experimental,
            _ => false,
        })
        .filter(|item| match wanted {
            Wanted::Newer => item.build > current,
            Wanted::Reinstall => item.build >= current,
        })
        .filter(|item| item.page.starts_with(PAGES))
        .filter_map(|mut item| {
            let download = item.downloads.remove(platform).filter(trusted)?;
            Some(FeedOffer {
                build: item.build,
                version: item.version,
                title: item.title,
                page: item.page,
                name: download.name,
                url: download.url,
                sha256: download.sha256.to_ascii_lowercase(),
            })
        })
        .max_by_key(|offer| offer.build))
}

/// The page that holds the newest release of a channel, for a person to install by hand. GitHub's
/// `latest` never points at a pre-release, so the experimental channel opens the whole list.
pub fn releases_page(channel: UpdateChannel) -> &'static str {
    match channel {
        UpdateChannel::Stable => "https://github.com/AnalogicGoose/GoosicReborn/releases/latest",
        UpdateChannel::Experimental => "https://github.com/AnalogicGoose/GoosicReborn/releases",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn asset(tag: &str, name: &str) -> Value {
        json!({
            "name": name,
            "browser_download_url": format!("{DOWNLOADS}{tag}/{name}"),
            "digest": format!("sha256:{}", "AB".repeat(32)),
        })
    }

    fn release(tag: &str, prerelease: bool, files: &[&str]) -> Value {
        json!({
            "tag_name": tag,
            "draft": false,
            "prerelease": prerelease,
            "html_url": format!("{PAGES}tag/{tag}"),
            "assets": files.iter().map(|name| asset(tag, name)).collect::<Vec<_>>(),
        })
    }

    /// The releases as they stood when 0.4.7 beta 1 was found to be stuck.
    fn published() -> String {
        json!([
            release(
                "v0.4.8-beta.2",
                true,
                &[
                    "Goosic-0.4.8-beta.2-linux-x86_64.flatpak",
                    "Goosic-0.4.8-beta.2-macos-universal.zip",
                    "Goosic-0.4.8-beta.2-windows-x64-setup.exe",
                    "Goosic-0.4.8-beta.2-windows-x64.zip",
                ]
            ),
            release(
                "v0.4.8-beta.1",
                true,
                &["Goosic-0.4.8-beta.1-windows-x64-setup.exe"]
            ),
            release(
                "v0.4.7-linux-alpha.2",
                true,
                &["Goosic-0.4.7-linux-alpha.2-linux-x86_64.flatpak"]
            ),
            release("v0.4.7", false, &["Goosic-0.4.7-windows-x64-setup.exe"]),
            release(
                "v0.4.7-beta.1",
                true,
                &["Goosic-0.4.7-windows-x64-setup.exe"]
            ),
        ])
        .to_string()
    }

    fn offered(
        current: &str,
        platform: &str,
        channel: UpdateChannel,
        wanted: Wanted,
    ) -> Option<String> {
        let feed = build_feed(&published()).unwrap();
        choose(&feed, Some(current), platform, channel, wanted)
            .unwrap()
            .map(|offer| offer.version)
    }

    #[test]
    fn the_feed_lists_installable_releases_by_build_number() {
        let feed: Value = serde_json::from_str(&build_feed(&published()).unwrap()).unwrap();
        let builds: Vec<_> = feed["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["build"].as_u64().unwrap())
            .collect();
        assert_eq!(builds, [40802, 40801, 40799, 40701]);
        let newest = &feed["items"][0];
        assert_eq!(newest["title"], "0.4.8 beta 2");
        assert_eq!(newest["channel"], "experimental");
        assert_eq!(
            newest["downloads"][WINDOWS_X64]["name"], "Goosic-0.4.8-beta.2-windows-x64-setup.exe",
            "Setup, not the portable ZIP"
        );
        assert_eq!(newest["downloads"][LINUX_X86_64]["sha256"], "ab".repeat(32));
    }

    #[test]
    fn each_channel_is_offered_its_newest_release() {
        use UpdateChannel::{Experimental, Stable};
        let newer = |current, channel| offered(current, WINDOWS_X64, channel, Wanted::Newer);
        assert_eq!(
            newer("0.4.7", Experimental).as_deref(),
            Some("0.4.8-beta.2")
        );
        assert_eq!(newer("0.4.7", Stable), None);
        assert_eq!(newer("0.4.6", Stable).as_deref(), Some("0.4.7"));
        assert_eq!(newer("0.4.7-beta.2", Stable).as_deref(), Some("0.4.7"));
        assert_eq!(newer("0.4.8-beta.2", Experimental), None);
    }

    #[test]
    fn a_platform_is_offered_only_a_release_that_carries_its_file() {
        let feed = json!([
            release("v0.4.9", false, &["Goosic-0.4.9-windows-x64-setup.exe"]),
            release("v0.4.8", false, &["Goosic-0.4.8-linux-x86_64.flatpak"]),
        ]);
        let feed = build_feed(&feed.to_string()).unwrap();
        let offer = choose(
            &feed,
            Some("0.4.7"),
            LINUX_X86_64,
            UpdateChannel::Stable,
            Wanted::Newer,
        );
        assert_eq!(offer.unwrap().unwrap().version, "0.4.8");
    }

    #[test]
    fn reinstalling_offers_the_same_release_but_never_an_older_one() {
        use UpdateChannel::{Experimental, Stable};
        let again = |current, channel| offered(current, WINDOWS_X64, channel, Wanted::Reinstall);
        assert_eq!(
            again("0.4.8-beta.2", Experimental).as_deref(),
            Some("0.4.8-beta.2")
        );
        assert_eq!(again("0.4.7", Stable).as_deref(), Some("0.4.7"));
        assert_eq!(again("0.4.8-beta.2", Stable), None);
    }

    #[test]
    fn drafts_and_files_without_a_checksum_are_left_out() {
        let mut draft = release("v0.5.0", false, &["Goosic-0.5.0-windows-x64-setup.exe"]);
        draft["draft"] = json!(true);
        let mut bare = release("v0.4.9", false, &["Goosic-0.4.9-windows-x64-setup.exe"]);
        bare["assets"][0]["digest"] = Value::Null;
        assert_eq!(
            build_feed(&json!([draft, bare]).to_string()),
            Err(FeedError::Empty),
            "an empty feed is an error, so the last good one stays published"
        );
    }

    #[test]
    fn an_installed_flatpak_is_offered_the_appimage() {
        let names = [
            "Goosic-0.5.0-linux-x86_64.flatpak",
            "Goosic-0.5.0-linux-x86_64.AppImage",
        ];
        let feed = build_feed(&json!([release("v0.5.0", false, &names)]).to_string()).unwrap();
        let stable = UpdateChannel::Stable;
        let offer = choose(
            &feed,
            Some("0.4.8-beta.7"),
            LINUX_X86_64,
            stable,
            Wanted::Newer,
        );
        assert_eq!(offer.unwrap().unwrap().name, names[1]);
    }

    #[test]
    fn a_download_from_anywhere_else_is_refused() {
        let feed = build_feed(&published()).unwrap();
        for elsewhere in [
            "https://github.com/someone-else/GoosicReborn/releases/download/",
            "http://github.com/AnalogicGoose/GoosicReborn/releases/download/",
            "https://example.com/",
        ] {
            let feed = feed.replace(DOWNLOADS, elsewhere);
            let offer = choose(
                &feed,
                Some("0.4.7"),
                WINDOWS_X64,
                UpdateChannel::Experimental,
                Wanted::Newer,
            );
            assert_eq!(offer, Ok(None), "{elsewhere}");
        }
    }

    #[test]
    fn an_unusable_feed_is_an_error_and_an_unreadable_item_is_not() {
        let ask = |feed: &str| {
            choose(
                feed,
                Some("0.4.7"),
                WINDOWS_X64,
                UpdateChannel::Experimental,
                Wanted::Newer,
            )
        };
        assert!(ask("404: Not Found").is_err());
        assert!(ask("{}").is_err());
        assert_eq!(ask(r#"{"items":[]}"#), Err(FeedError::Empty));
        let mut feed: Value = serde_json::from_str(&build_feed(&published()).unwrap()).unwrap();
        let items = feed["items"].as_array_mut().unwrap();
        let mut private = items[0].clone();
        private["build"] = json!(99_999_999);
        private["channel"] = json!("nightly");
        items.insert(0, private);
        items.insert(0, json!({"build": "a later format"}));
        assert_eq!(
            ask(&feed.to_string()).unwrap().unwrap().version,
            "0.4.8-beta.2"
        );
    }

    /// The feed as installed copies first learned to read it. If this fails, the change to the
    /// feed or its reader strands every copy already installed: put it back rather than editing
    /// the text below.
    #[test]
    fn the_published_format_is_frozen() {
        let sha = "ab".repeat(32);
        let frozen = format!(
            r#"{{"schema":1,"items":[{{"build":40899,"version":"0.4.8","title":"0.4.8","channel":"stable","page":"{PAGES}tag/v0.4.8","downloads":{{"windows-x64":{{"name":"a-setup.exe","url":"{DOWNLOADS}v0.4.8/a-setup.exe","sha256":"{sha}"}},"linux-x86_64":{{"name":"a.flatpak","url":"{DOWNLOADS}v0.4.8/a.flatpak","sha256":"{sha}"}}}}}}]}}"#
        );
        for (platform, name) in [
            ("windows-x64", "a-setup.exe"),
            ("linux-x86_64", "a.flatpak"),
        ] {
            let offer = choose(
                &frozen,
                Some("0.4.8-beta.3"),
                platform,
                UpdateChannel::Stable,
                Wanted::Newer,
            );
            assert_eq!(offer.unwrap().unwrap().name, name);
        }
        let written = build_feed(
            &json!([release(
                "v0.4.8",
                false,
                &["a-windows-x64-setup.exe", "a-linux-x86_64.flatpak"]
            )])
            .to_string(),
        )
        .unwrap();
        let keys =
            |value: &Value| -> Vec<String> { value.as_object().unwrap().keys().cloned().collect() };
        let (old, new): (Value, Value) = (
            serde_json::from_str(&frozen).unwrap(),
            serde_json::from_str(&written).unwrap(),
        );
        for path in [
            "",
            "/items/0",
            "/items/0/downloads",
            "/items/0/downloads/windows-x64",
        ] {
            let new = keys(new.pointer(path).unwrap());
            for key in keys(old.pointer(path).unwrap()) {
                assert!(new.contains(&key), "{path}/{key} is gone from the feed");
            }
        }
    }
}
