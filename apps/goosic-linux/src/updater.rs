//! Anonymous update checker for the Linux shell.
//!
//! What is offered is `goosic_shell_support::update_feed`'s decision, the rule Windows asks too:
//! the published feed lists releases by build number, and when it cannot be read the same rule
//! writes one from GitHub's release list. A Linux alpha has no build number, so a copy of one
//! compares tags here until it installs a beta or a release.
//!
//! Uses `soup3` without a cookie jar or credentials (never touching account profiles or
//! `goosic-service`). Only HTTPS `github.com` release and `.flatpak` download URLs are accepted;
//! opening a download delegates to the desktop's `gtk::UriLauncher` / XDG OpenURI portal.

use goosic_shell_support::update_feed::{self, FeedError, Wanted};
use goosic_shell_support::updates::UpdateChannel;
use gtk::glib;
use serde_json::Value;
use soup::prelude::*;

/// A Linux-only test build, published from `platform/linux` under its own tag, names itself
/// here, such as `Some("0.4.8-linux-alpha.1")`. Leave it `None` for a release: the Linux app
/// then ships in the same release as the Mac and Windows apps and reports the same version.
const LINUX_TEST_BUILD: Option<&str> = None;

/// The version of this Linux build: the release tag without its leading `v`.
pub const CURRENT_VERSION: &str = match LINUX_TEST_BUILD {
    Some(version) => version,
    None => env!("GOOSIC_RELEASE_VERSION"),
};

/// Every release by build number, written by `.github/workflows/update-feed.yml` when one is
/// published.
const FEED_URL: &str =
    "https://raw.githubusercontent.com/AnalogicGoose/GoosicReborn/updates/releases.json";
const RELEASES_URL: &str =
    "https://api.github.com/repos/AnalogicGoose/GoosicReborn/releases?per_page=15";
const MAX_RESPONSE_BYTES: usize = 512 * 1024;
const TIMEOUT_SECONDS: u32 = 12;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        download_url: String,
        release_url: String,
    },
    Failed(String),
}

/// How far along its version a build is. A Linux alpha tests a version before its betas, and a
/// beta comes before the release, as in the shared `updates` order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    LinuxAlpha(u32),
    Beta(u32),
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct ParsedVersion {
    major: u32,
    minor: u32,
    patch: u32,
    stage: Stage,
}

impl ParsedVersion {
    fn parse(tag: &str) -> Option<Self> {
        let trimmed = tag.trim().strip_prefix('v').unwrap_or(tag.trim());
        if trimmed.contains("-macos-") {
            return None;
        }
        let (base, suffix) = match trimmed.split_once('-') {
            Some((b, s)) => (b, Some(s)),
            None => (trimmed, None),
        };
        let mut parts = base.split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts.next()?.parse::<u32>().ok()?;
        let patch = parts.next()?.parse::<u32>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let number = |text: &str| text.parse::<u32>().ok().filter(|n| *n > 0);
        let stage = match suffix {
            None => Stage::Release,
            Some(s) => match (s.strip_prefix("linux-alpha."), s.strip_prefix("beta.")) {
                (Some(n), _) => Stage::LinuxAlpha(number(n)?),
                (_, Some(n)) => Stage::Beta(number(n)?),
                _ => return None,
            },
        };
        Some(Self {
            major,
            minor,
            patch,
            stage,
        })
    }
}

fn is_allowed_https_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|parsed| {
        parsed.scheme() == "https"
            && matches!(
                parsed.host_str(),
                Some("github.com" | "objects.githubusercontent.com")
            )
    })
}

fn is_linux_alpha(version: &str) -> bool {
    ParsedVersion::parse(version).is_some_and(|v| matches!(v.stage, Stage::LinuxAlpha(_)))
}

/// What an update feed offers a copy running `current_version`, or an error when the feed itself
/// is unusable.
fn evaluate_feed(
    feed: &str,
    current_version: &str,
    channel: UpdateChannel,
    wanted: Wanted,
) -> Result<UpdateStatus, FeedError> {
    let platform = match std::env::consts::ARCH {
        "x86_64" => update_feed::LINUX_X86_64,
        // No Flatpak is published for any other machine.
        _ => "linux-other",
    };
    let offer = update_feed::choose(feed, Some(current_version), platform, channel, wanted)?;
    Ok(match offer {
        Some(offer) => UpdateStatus::Available {
            version: offer.title,
            download_url: offer.url,
            release_url: offer.page,
        },
        None => UpdateStatus::UpToDate,
    })
}

/// Evaluates the GitHub Releases JSON array against `current_version`, for a copy of a Linux
/// alpha.
///
/// The channel decides as it does on the Mac and Windows: a release marked as a pre-release is
/// offered only on the experimental channel. Linux alphas are test builds of the Linux shell
/// itself, offered to a copy that is one, whatever the channel.
pub fn evaluate_releases(
    body: &[u8],
    current_version: &str,
    channel: UpdateChannel,
) -> Result<UpdateStatus, String> {
    if body.is_empty() || body.len() > MAX_RESPONSE_BYTES {
        return Err("Update feed response was empty or too large.".to_owned());
    }
    let current = ParsedVersion::parse(current_version)
        .ok_or_else(|| "Current version is not recognizable.".to_owned())?;
    let releases: Vec<Value> = serde_json::from_slice(body)
        .map_err(|_| "Could not parse the GitHub Releases feed.".to_owned())?;

    let mut best: Option<(ParsedVersion, String, String, String)> = None;
    for release in releases {
        if release
            .get("draft")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let Some(tag) = release.get("tag_name").and_then(Value::as_str) else {
            continue;
        };
        let Some(parsed) = ParsedVersion::parse(tag) else {
            continue;
        };
        if parsed <= current {
            continue;
        }
        let alpha = matches!(parsed.stage, Stage::LinuxAlpha(_));
        let prerelease = release
            .get("prerelease")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let wanted = if alpha {
            matches!(current.stage, Stage::LinuxAlpha(_))
        } else {
            channel == UpdateChannel::Experimental || !prerelease
        };
        if !wanted {
            continue;
        }
        let Some(html_url) = release
            .get("html_url")
            .and_then(Value::as_str)
            .filter(|url| is_allowed_https_url(url))
        else {
            continue;
        };
        // Prefer a direct `.flatpak` asset on x86_64/current arch if attached; otherwise open the release page.
        let flatpak_url = release
            .get("assets")
            .and_then(Value::as_array)
            .and_then(|assets| {
                assets.iter().find_map(|asset| {
                    let name = asset.get("name").and_then(Value::as_str)?;
                    let url = asset.get("browser_download_url").and_then(Value::as_str)?;
                    (name.ends_with(".flatpak") && is_allowed_https_url(url)).then_some(url)
                })
            });
        // A release or beta without a Linux Flatpak asset is not offered: its downloads are for
        // another platform.
        if !alpha && flatpak_url.is_none() {
            continue;
        }
        let download_url = flatpak_url.unwrap_or(html_url).to_owned();
        if best
            .as_ref()
            .is_none_or(|(best_ver, _, _, _)| parsed > *best_ver)
        {
            best = Some((
                parsed,
                tag.trim_start_matches('v').to_owned(),
                download_url,
                html_url.to_owned(),
            ));
        }
    }

    Ok(match best {
        Some((_, version, download_url, release_url)) => UpdateStatus::Available {
            version,
            download_url,
            release_url,
        },
        None => UpdateStatus::UpToDate,
    })
}

/// Looks for a release asynchronously on the GTK main loop and passes the result to `on_done`.
///
/// [`Wanted::Reinstall`] also finds the release this copy already reports. An alpha has none to
/// find, so it is answered with the next release it could move to.
pub fn check(channel: UpdateChannel, wanted: Wanted, on_done: impl FnOnce(UpdateStatus) + 'static) {
    glib::spawn_future_local(async move {
        on_done(
            look(channel, wanted)
                .await
                .unwrap_or_else(UpdateStatus::Failed),
        );
    });
}

async fn look(channel: UpdateChannel, wanted: Wanted) -> Result<UpdateStatus, String> {
    if is_linux_alpha(CURRENT_VERSION) {
        return evaluate_releases(&fetch(RELEASES_URL).await?, CURRENT_VERSION, channel);
    }
    let published = fetch(FEED_URL).await.and_then(|feed| {
        evaluate_feed(
            &String::from_utf8_lossy(&feed),
            CURRENT_VERSION,
            channel,
            wanted,
        )
        .map_err(|error| error.to_string())
    });
    match published {
        Ok(status) => Ok(status),
        Err(reason) => {
            diag!("update feed unavailable: {reason}");
            let list = fetch(RELEASES_URL).await?;
            update_feed::build_feed(&String::from_utf8_lossy(&list))
                .and_then(|feed| evaluate_feed(&feed, CURRENT_VERSION, channel, wanted))
                .map_err(|error| error.to_string())
        }
    }
}

/// One anonymous GET, refused when it is not a success or is larger than an update list can be.
async fn fetch(url: &str) -> Result<glib::Bytes, String> {
    let session = soup::Session::new();
    session.set_timeout(TIMEOUT_SECONDS);
    let message =
        soup::Message::new("GET", url).map_err(|_| "Invalid update feed address.".to_owned())?;
    if let Some(headers) = message.request_headers() {
        headers.append("User-Agent", &format!("Goosic-Linux/{CURRENT_VERSION}"));
        headers.append("Accept", "application/vnd.github+json");
    }
    let bytes = session
        .send_and_read_future(&message, glib::Priority::LOW)
        .await
        .map_err(|_| "Could not reach GitHub.".to_owned())?;
    if message.status() != soup::Status::Ok {
        return Err(format!("GitHub returned status {:?}.", message.status()));
    }
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err("The update list was too large.".to_owned());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_a_version_the_updater_can_compare() {
        let current = ParsedVersion::parse(CURRENT_VERSION).expect("CURRENT_VERSION parses");
        if LINUX_TEST_BUILD.is_none() {
            assert!(
                !matches!(current.stage, Stage::LinuxAlpha(_)),
                "a release reports the shared version, not a Linux alpha"
            );
        }
    }

    #[test]
    fn the_feed_offers_the_flatpak_and_finds_the_installed_release_again() {
        let list = r#"[{
            "tag_name": "v0.4.8-beta.2",
            "prerelease": true,
            "html_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.8-beta.2",
            "assets": [{
                "name": "Goosic-0.4.8-beta.2-linux-x86_64.flatpak",
                "browser_download_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.4.8-beta.2/Goosic-0.4.8-beta.2-linux-x86_64.flatpak",
                "digest": "sha256:046134bb44f06173a6819e12a3f55924e65ad989ad389699ea2ad23873d1c9a2"
            }]
        }]"#;
        let feed = update_feed::build_feed(list).unwrap();
        let ask =
            |current, wanted| evaluate_feed(&feed, current, UpdateChannel::Experimental, wanted);
        let beta = UpdateStatus::Available {
            version: "0.4.8 beta 2".into(),
            download_url: "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.4.8-beta.2/Goosic-0.4.8-beta.2-linux-x86_64.flatpak".into(),
            release_url: "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.8-beta.2".into(),
        };
        assert_eq!(ask("0.4.7", Wanted::Newer).unwrap(), beta);
        assert_eq!(
            ask("0.4.8-beta.2", Wanted::Newer).unwrap(),
            UpdateStatus::UpToDate
        );
        assert_eq!(ask("0.4.8-beta.2", Wanted::Reinstall).unwrap(), beta);
        assert!(evaluate_feed(
            "404: Not Found",
            "0.4.7",
            UpdateChannel::Stable,
            Wanted::Newer
        )
        .is_err());
    }

    #[test]
    fn only_an_alpha_compares_tags() {
        assert!(is_linux_alpha("0.4.7-linux-alpha.2"));
        assert!(!is_linux_alpha("0.4.8-beta.2"));
        assert!(!is_linux_alpha("0.4.8"));
    }

    #[test]
    fn an_alpha_moves_onto_a_shared_beta_on_the_experimental_channel() {
        let feed = br#"[
            {
                "tag_name": "v0.4.8-beta.2",
                "draft": false,
                "prerelease": true,
                "html_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.8-beta.2",
                "assets": [
                    {"name": "Goosic-0.4.8-beta.2-windows-x64-setup.exe", "browser_download_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.4.8-beta.2/Goosic-0.4.8-beta.2-windows-x64-setup.exe"},
                    {"name": "Goosic-0.4.8-beta.2-linux-x86_64.flatpak", "browser_download_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.4.8-beta.2/Goosic-0.4.8-beta.2-linux-x86_64.flatpak"}
                ]
            }
        ]"#;
        let alpha = "0.4.7-linux-alpha.2";
        assert_eq!(
            evaluate_releases(feed, alpha, UpdateChannel::Experimental).unwrap(),
            UpdateStatus::Available {
                version: "0.4.8-beta.2".into(),
                download_url: "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.4.8-beta.2/Goosic-0.4.8-beta.2-linux-x86_64.flatpak".into(),
                release_url: "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.8-beta.2".into(),
            }
        );
        assert_eq!(
            evaluate_releases(feed, alpha, UpdateChannel::Stable).unwrap(),
            UpdateStatus::UpToDate
        );
        // The beta reports itself as such and is not offered itself again.
        assert_eq!(
            evaluate_releases(feed, "0.4.8-beta.2", UpdateChannel::Experimental).unwrap(),
            UpdateStatus::UpToDate
        );
    }

    #[test]
    fn parses_linux_alpha_and_stable_ordering() {
        let a1 = ParsedVersion::parse("v0.4.3-linux-alpha.1").unwrap();
        let a2 = ParsedVersion::parse("v0.4.3-linux-alpha.2").unwrap();
        let stable = ParsedVersion::parse("v0.4.3").unwrap();
        let next = ParsedVersion::parse("v0.4.4-linux-alpha.1").unwrap();
        assert!(a1 < a2);
        assert!(a2 < stable);
        assert!(stable < next);
        assert!(ParsedVersion::parse("v0.4.3-macos-alpha.1").is_none());
    }

    #[test]
    fn selects_newest_linux_flatpak_and_ignores_drafts_and_macos() {
        let feed = br#"[
            {
                "tag_name": "v0.4.3-linux-alpha.3",
                "draft": true,
                "html_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.3-linux-alpha.3",
                "assets": []
            },
            {
                "tag_name": "v0.4.4",
                "draft": false,
                "html_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.4",
                "assets": [
                    {"name": "Goosic-0.4.4-windows-x64.zip", "browser_download_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.4.4/win.zip"}
                ]
            },
            {
                "tag_name": "v0.4.3-linux-alpha.2",
                "draft": false,
                "html_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.3-linux-alpha.2",
                "assets": [
                    {"name": "Goosic-0.4.3-linux-alpha.2-linux-x86_64.flatpak", "browser_download_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.4.3-linux-alpha.2/Goosic.flatpak"}
                ]
            }
        ]"#;
        let result = evaluate_releases(feed, "0.4.3-linux-alpha.1", UpdateChannel::Stable).unwrap();
        assert_eq!(
            result,
            UpdateStatus::Available {
                version: "0.4.3-linux-alpha.2".into(),
                download_url: "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.4.3-linux-alpha.2/Goosic.flatpak".into(),
                release_url: "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.3-linux-alpha.2".into(),
            }
        );
    }

    #[test]
    fn betas_sit_between_alphas_and_the_release() {
        let alpha = ParsedVersion::parse("v0.4.7-linux-alpha.3").unwrap();
        let beta = ParsedVersion::parse("v0.4.7-beta.2").unwrap();
        let release = ParsedVersion::parse("v0.4.7").unwrap();
        assert!(alpha < beta && beta < release);
        assert!(ParsedVersion::parse("v0.4.7-beta.0").is_none());
        assert!(ParsedVersion::parse("v0.4.7-rc.1").is_none());
    }

    #[test]
    fn a_pre_release_is_offered_only_on_the_experimental_channel() {
        let feed = br#"[
            {
                "tag_name": "v0.4.8-beta.1",
                "draft": false,
                "prerelease": true,
                "html_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.8-beta.1",
                "assets": [
                    {"name": "Goosic-0.4.8-beta.1-linux-x86_64.flatpak", "browser_download_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.4.8-beta.1/Goosic.flatpak"}
                ]
            },
            {
                "tag_name": "v0.4.7",
                "draft": false,
                "prerelease": false,
                "html_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.7",
                "assets": [
                    {"name": "Goosic-0.4.7-linux-x86_64.flatpak", "browser_download_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.4.7/Goosic.flatpak"}
                ]
            },
            {
                "tag_name": "v0.4.7-linux-alpha.4",
                "draft": false,
                "prerelease": true,
                "html_url": "https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.7-linux-alpha.4",
                "assets": []
            }
        ]"#;
        let offered = |current: &str, channel| match evaluate_releases(feed, current, channel) {
            Ok(UpdateStatus::Available { version, .. }) => Some(version),
            _ => None,
        };
        assert_eq!(
            offered("0.4.6", UpdateChannel::Stable).as_deref(),
            Some("0.4.7")
        );
        assert_eq!(
            offered("0.4.6", UpdateChannel::Experimental).as_deref(),
            Some("0.4.8-beta.1")
        );
        // A release copy is never offered a Linux alpha; an alpha copy is offered the next one.
        assert_eq!(
            offered("0.4.7-linux-alpha.3", UpdateChannel::Stable).as_deref(),
            Some("0.4.7")
        );
        assert_eq!(offered("0.4.7", UpdateChannel::Stable), None);
        assert_eq!(
            offered("0.4.7-linux-alpha.1", UpdateChannel::Stable).as_deref(),
            Some("0.4.7")
        );
    }

    #[test]
    fn refuses_non_https_download_urls() {
        let feed = br#"[
            {
                "tag_name": "v0.4.3-linux-alpha.2",
                "draft": false,
                "html_url": "http://evil.example/release",
                "assets": [
                    {"name": "Goosic.flatpak", "browser_download_url": "http://evil.example/Goosic.flatpak"}
                ]
            }
        ]"#;
        let result = evaluate_releases(feed, "0.4.3-linux-alpha.1", UpdateChannel::Stable).unwrap();
        assert_eq!(result, UpdateStatus::UpToDate);
    }
}
