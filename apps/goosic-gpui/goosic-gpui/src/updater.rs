//! Updates where no system framework does them: Windows runs the release's own Setup, and Linux
//! puts the new AppImage in the place of the old one. The Mac has Sparkle (mac.rs).
//!
//! Which release is offered is `goosic_shell_support::update_feed`'s decision, the rule every
//! installed copy asks. A download is opened only once its checksum matches the one in the feed,
//! and nothing is downloaded or installed until the listener presses the button. The requests are
//! anonymous: no cookies, and nothing about the listener.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use futures::channel::mpsc;
use futures::StreamExt;
use goosic_shell_support::update_feed::{self, FeedOffer, Wanted};
use goosic_shell_support::updates::UpdateChannel;
use gpui::{App, Global};
use sha2::{Digest, Sha256};

const FEED: &str =
    "https://raw.githubusercontent.com/AnalogicGoose/GoosicReborn/updates/releases.json";
const RELEASES: &str =
    "https://api.github.com/repos/AnalogicGoose/GoosicReborn/releases?per_page=30";
const MAX_FEED: u64 = 4 * 1024 * 1024;
const MAX_DOWNLOAD: u64 = 1024 * 1024 * 1024;
/// The check at launch never competes with the first page for the network.
const SETTLES: Duration = Duration::from_secs(8);

/// The release this was packaged as. A development build has none, and is offered nothing.
const CURRENT: Option<&str> = option_env!("GOOSIC_VERSION");

const PLATFORM: &str = if cfg!(all(windows, target_arch = "x86_64")) {
    update_feed::WINDOWS_X64
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    update_feed::LINUX_X86_64
} else {
    "none"
};
/// The one kind of file that can replace this copy.
const ENDING: &str = if cfg!(windows) {
    "-setup.exe"
} else {
    ".AppImage"
};

#[derive(Debug, Clone, Default)]
pub enum Status {
    #[default]
    Unknown,
    Checking,
    Current,
    Available(FeedOffer),
    /// How much of the download has arrived, in percent.
    Downloading(FeedOffer, u8),
    Failed(&'static str),
}

#[derive(Default)]
pub struct Updates {
    pub status: Status,
    /// The release found at launch, until the shell has said so.
    news: Option<String>,
    /// An available release waiting to be shown in the in-app Update popup.
    prompt: Option<FeedOffer>,
    /// A build the listener dismissed with "Not Now" this session.
    dismissed_build: Option<u64>,
    /// The channel the status is about.
    channel: Option<UpdateChannel>,
    /// Counts the checks, so that one overtaken by a change of channel is not listened to.
    checks: u64,
}

impl Global for Updates {}

impl Updates {
    /// What the listener should be told once, that they did not ask for.
    pub fn take_news(cx: &mut App) -> Option<String> {
        cx.global::<Self>().news.as_ref()?;
        cx.global_mut::<Self>().news.take()
    }

    pub fn has_prompt(&self) -> bool {
        self.prompt.is_some()
    }

    pub fn take_prompt(cx: &mut App) -> Option<FeedOffer> {
        cx.global::<Self>().prompt.as_ref()?;
        cx.global_mut::<Self>().prompt.take()
    }

    pub fn dismiss_prompt(build: u64, cx: &mut App) {
        let updates = cx.global_mut::<Self>();
        updates.dismissed_build = Some(build);
        updates.prompt = None;
    }

    pub fn open_prompt(offer: FeedOffer, cx: &mut App) {
        let updates = cx.global_mut::<Self>();
        updates.dismissed_build = None;
        updates.prompt = Some(offer);
    }

    fn record_offer(&mut self, offer: FeedOffer, asked: bool) {
        if asked || self.dismissed_build != Some(offer.build) {
            self.prompt = Some(offer.clone());
        }
        self.status = Status::Available(offer);
    }

    /// Whether another channel was followed until now. What it offered goes, and so does the answer to
    /// a check still under way.
    fn turn_to(&mut self, channel: UpdateChannel) -> bool {
        self.checks += 1;
        self.status = Status::Unknown;
        self.news = None;
        self.prompt = None;
        self.dismissed_build = None;
        self.channel.replace(channel).is_some()
    }

    pub fn busy(&self) -> bool {
        matches!(self.status, Status::Checking | Status::Downloading(..))
    }

    /// The line under the version in Settings.
    pub fn words(&self) -> Option<String> {
        Some(match &self.status {
            Status::Unknown => return None,
            Status::Checking => "Checking for updates…".into(),
            Status::Current => "Goosic is up to date.".into(),
            Status::Available(offer) => format!(
                "Goosic {} is available. Installing closes Goosic and reopens it when it's done.",
                offer.title
            ),
            Status::Downloading(offer, percent) => {
                format!("Downloading Goosic {}… {percent}%", offer.title)
            }
            Status::Failed(why) => (*why).into(),
        })
    }
}

/// What an update would replace, when this copy is one that can be: Setup's installation, or an
/// AppImage in a folder this user may write to.
fn installed() -> Option<PathBuf> {
    CURRENT?;
    if cfg!(windows) {
        let program = std::env::current_exe().ok()?;
        let uninstaller = program.with_file_name("unins000.exe");
        return uninstaller.is_file().then_some(program);
    }
    let image = PathBuf::from(std::env::var_os("APPIMAGE")?);
    let folder = image.parent()?;
    let probe = folder.join(format!(".goosic-{}", uuid::Uuid::new_v4()));
    std::fs::write(&probe, b"").ok()?;
    let _ = std::fs::remove_file(probe);
    image.is_file().then_some(image)
}

pub fn install(cx: &mut App) {
    cx.set_global(Updates::default());
}

/// Whether this copy can put an update in its own place.
pub fn updates_itself() -> bool {
    static CAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CAN.get_or_init(|| installed().is_some())
}

/// A test build installs this file as if it had just downloaded it (packaging/rehearsal). A release
/// is not built with the switch, and has no such door.
fn rehearsed() -> Option<PathBuf> {
    option_env!("GOOSIC_REHEARSAL").filter(|set| !set.is_empty())?;
    std::env::var_os("GOOSIC_UPDATE_FILE").map(PathBuf::from)
}

/// Looks shortly after launch, for a copy that can do something about what it finds, and again when
/// the listener changes channel: what one channel offered is not on offer in the other.
pub fn follow(channel: UpdateChannel, cx: &mut App) {
    let updates = cx.global::<Updates>();
    // A download the listener asked for is finished, whatever they choose meanwhile.
    let downloading = matches!(updates.status, Status::Downloading(..));
    if updates.channel == Some(channel) || downloading || CURRENT.is_none() {
        return;
    }
    if cx.global_mut::<Updates>().turn_to(channel) {
        return check(channel, false, cx);
    }
    if let (Some(file), Some(target)) = (rehearsed(), installed()) {
        match hand_over(&file, &target) {
            Ok(()) => return cx.quit(),
            Err(error) => log::error!("the rehearsed update failed: {error}"),
        }
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(SETTLES).await;
        cx.update(|cx| {
            let channel = cx.global::<Updates>().channel.unwrap_or(channel);
            check(channel, false, cx);
        });
    })
    .detach();
}

/// `asked` is a listener waiting for the answer. A check of its own that fails says nothing.
pub fn check(channel: UpdateChannel, asked: bool, cx: &mut App) {
    if cx.global::<Updates>().busy() {
        return;
    }
    let updates = cx.global_mut::<Updates>();
    updates.status = Status::Checking;
    if asked {
        updates.dismissed_build = None;
    }
    updates.checks += 1;
    let ticket = updates.checks;
    let found = cx.background_executor().spawn(async move { find(channel) });
    cx.spawn(async move |cx| {
        let found = found.await;
        cx.update(|cx| {
            if cx.global::<Updates>().checks != ticket {
                return;
            }
            let updates = cx.global_mut::<Updates>();
            match found {
                Ok(Some(offer)) => updates.record_offer(offer, asked),
                Ok(None) => updates.status = Status::Current,
                Err(error) => {
                    log::warn!("update check failed: {error}");
                    updates.status = if asked {
                        Status::Failed(
                            "Couldn’t reach GitHub to check for updates. Try again later.",
                        )
                    } else {
                        Status::Unknown
                    };
                }
            }
        });
    })
    .detach();
}

/// Downloads the offered release, puts it in this copy's place and starts it.
pub fn install_offered(cx: &mut App) {
    let Status::Available(offer) = cx.global::<Updates>().status.clone() else {
        return;
    };
    install_offer(offer, cx);
}

/// Downloads `offer`, puts it in this copy's place and starts it.
pub fn install_offer(offer: FeedOffer, cx: &mut App) {
    if cx.global::<Updates>().busy() {
        return;
    }
    let Some(target) = installed() else { return };
    let updates = cx.global_mut::<Updates>();
    updates.prompt = None;
    updates.status = Status::Downloading(offer.clone(), 0);
    let (tell, mut told) = mpsc::unbounded::<u8>();
    let work = {
        let offer = offer.clone();
        cx.background_executor().spawn(async move {
            let file = download(&offer, &target, |percent| {
                let _ = tell.unbounded_send(percent);
            })?;
            hand_over(&file, &target)
        })
    };
    cx.spawn(async move |cx| {
        while let Some(percent) = told.next().await {
            let offer = offer.clone();
            cx.update(|cx| {
                cx.global_mut::<Updates>().status = Status::Downloading(offer, percent);
            });
        }
        let done = work.await;
        cx.update(|cx| match done {
            Ok(()) => {
                log::info!("closing for an update");
                cx.quit();
            }
            Err(error) => {
                log::warn!("the update was not installed: {error}");
                cx.global_mut::<Updates>().status = Status::Failed(
                    "The update couldn’t be installed. Try again, or download it from GitHub.",
                );
            }
        });
    })
    .detach();
}

// ---- Off the main thread ---------------------------------------------------------------------

fn agent(patience: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(patience))
        .user_agent(format!("Goosic/{}", CURRENT.unwrap_or("dev")))
        .build()
        .into()
}

fn read(url: &str) -> Result<String> {
    let answer = agent(Duration::from_secs(12)).get(url).call()?;
    let body = answer.into_body().into_with_config().limit(MAX_FEED);
    Ok(body.read_to_string()?)
}

fn find(channel: UpdateChannel) -> Result<Option<FeedOffer>> {
    let choose = |feed: &str| {
        update_feed::choose(feed, CURRENT, PLATFORM, channel, Wanted::Newer)
            .map(|offer| offer.filter(|offer| replaces_this(&offer.name)))
            .map_err(|error| anyhow!("{error}"))
    };
    match read(FEED).and_then(|feed| choose(&feed)) {
        Ok(offer) => Ok(offer),
        // A feed that is missing never reads as being up to date: the same rule writes one from
        // GitHub's own list.
        Err(error) => {
            log::warn!("update feed unavailable: {error}");
            choose(&update_feed::build_feed(&read(RELEASES)?)?)
        }
    }
}

/// A plain file name of the kind that can replace this copy. It becomes a path here.
fn replaces_this(name: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b".-_".contains(&byte);
    name.ends_with(ENDING) && name.starts_with("Goosic-") && name.bytes().all(plain)
}

/// Where a download waits: beside the AppImage it replaces, so the last step is one rename, or in
/// a temporary folder of its own that earlier Setups are cleared from.
fn waiting_place(offer: &FeedOffer, target: &Path) -> Result<PathBuf> {
    if !cfg!(windows) {
        let mut name = target.as_os_str().to_owned();
        name.push(".update");
        return Ok(name.into());
    }
    let folder = std::env::temp_dir().join("Goosic-update");
    std::fs::create_dir_all(&folder)?;
    for earlier in std::fs::read_dir(&folder)?.flatten() {
        if earlier.file_name().to_string_lossy().ends_with(ENDING) {
            // A Setup that is still running keeps its file, which is no reason to stop.
            let _ = std::fs::remove_file(earlier.path());
        }
    }
    Ok(folder.join(&offer.name))
}

fn download(offer: &FeedOffer, target: &Path, arrived: impl Fn(u8)) -> Result<PathBuf> {
    let answer = agent(Duration::from_secs(1800)).get(&offer.url).call()?;
    let body = answer.into_body();
    let total = body.content_length();
    let mut from = body.into_with_config().limit(MAX_DOWNLOAD).reader();
    let path = waiting_place(offer, target)?;
    let kept = keep(&mut from, &path, &offer.sha256, total, arrived);
    if kept.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    kept.map(|()| path)
}

fn keep(
    from: &mut impl Read,
    path: &Path,
    expected: &str,
    total: Option<u64>,
    arrived: impl Fn(u8),
) -> Result<()> {
    let mut file = std::fs::File::create(path)?;
    let mut sum = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    let (mut received, mut said) = (0u64, 0u8);
    loop {
        let count = from.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count])?;
        sum.update(&buffer[..count]);
        received += count as u64;
        let percent = total.map_or(0, |total| (received * 100 / total.max(1)).min(100) as u8);
        if percent != said {
            said = percent;
            arrived(percent);
        }
    }
    file.sync_all()?;
    let sum: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sum != expected {
        bail!("the download did not match the release's checksum");
    }
    Ok(())
}

/// Starts what takes over once this copy has closed.
fn hand_over(file: &Path, target: &Path) -> Result<()> {
    if cfg!(windows) {
        // Setup waits for this copy to close, and opens the new one when it is done.
        Command::new(file)
            .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
            .args(["/CLOSEAPPLICATIONS", "/RELAUNCH=1"])
            .env_remove("GOOSIC_UPDATE_FILE")
            .spawn()?;
        return Ok(());
    }
    replace(file, target)?;
    // A moment, so the profiles this copy holds are let go of first. The running AppImage is a
    // folder that goes away with it, so nothing of the new one may stand in there.
    Command::new("/bin/sh")
        .args(["-c", "sleep 2; exec \"$0\""])
        .arg(target)
        .current_dir("/")
        .env_remove("GOOSIC_UPDATE_FILE")
        .spawn()?;
    Ok(())
}

/// The file changes in one step, so there is always a whole Goosic there. The copy that is running
/// keeps the file it was opened from.
fn replace(file: &Path, target: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(file, target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_file_that_can_replace_this_copy_is_taken() {
        let good = format!("Goosic-0.4.8-x{ENDING}");
        assert!(replaces_this(&good));
        for bad in [
            "Goosic-0.4.8-linux-x86_64.flatpak".to_owned(),
            format!("Goosic-/../x{ENDING}"),
            format!("Goosic-..\\x{ENDING}"),
            format!("Other{ENDING}"),
        ] {
            assert!(!replaces_this(&bad), "{bad}");
        }
    }

    #[test]
    fn a_change_of_channel_withdraws_the_offer_and_the_check_under_way() {
        let mut updates = Updates::default();
        assert!(!updates.turn_to(UpdateChannel::Experimental));
        let under_way = updates.checks;
        updates.status = Status::Checking;
        updates.news = Some("news".into());
        updates.dismissed_build = Some(50001);
        assert!(updates.turn_to(UpdateChannel::Stable));
        assert!(matches!(updates.status, Status::Unknown) && updates.news.is_none());
        assert!(!updates.has_prompt() && updates.dismissed_build.is_none());
        assert_ne!(updates.checks, under_way);
    }

    #[test]
    fn dismissing_a_build_suppresses_automatic_reprompt_until_asked_or_newer() {
        let offer = |build: u64| {
            FeedOffer {
            build,
            version: format!("0.5.0-beta.{build}"),
            title: format!("0.5.0 beta {build}"),
            page: "https://github.com/AnalogicGoose/GoosicReborn/releases".into(),
            name: format!("Goosic-0.5.0-beta.{build}-windows-x64-setup.exe"),
            url: "https://github.com/AnalogicGoose/GoosicReborn/releases/download/v0.5.0-beta.2/a.exe".into(),
            sha256: "ab".repeat(32),
        }
        };
        let mut updates = Updates::default();
        updates.record_offer(offer(2), false);
        assert!(updates.has_prompt());
        updates.dismissed_build = Some(2);
        updates.prompt = None;

        updates.record_offer(offer(2), false);
        assert!(!updates.has_prompt());

        updates.record_offer(offer(2), true);
        assert!(updates.has_prompt());

        updates.dismissed_build = Some(2);
        updates.prompt = None;
        updates.record_offer(offer(3), false);
        assert!(updates.has_prompt());
    }

    #[test]
    fn a_wrong_checksum_is_refused_and_a_right_one_replaces_the_copy() {
        let folder = std::env::temp_dir().join(format!("goosic-update-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let (new, old) = (folder.join("new"), folder.join("old"));
        std::fs::write(&old, b"old").unwrap();
        let right = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let heard = std::cell::Cell::new(0);
        assert!(keep(&mut &b"abd"[..], &new, right, None, |_| ()).is_err());
        keep(&mut &b"abc"[..], &new, right, Some(3), |p| heard.set(p)).unwrap();
        assert_eq!(heard.get(), 100);
        replace(&new, &old).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), b"abc");
        assert!(!new.exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
