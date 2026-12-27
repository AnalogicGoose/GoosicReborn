//! Announcements and off switches the apps read while they run, without a new build.
//!
//! One signed file says what to tell listeners and which built-in features to leave off for now.
//! It is data and never code: plain text, dates, names of features this build already has, and a
//! link that can only lead to Goosic's own pages. It reaches every installed copy at once, so
//! nothing in it is believed until its Ed25519 signature matches the key built into the app, and a
//! file older than the one already held is refused. An installed copy cannot be corrected from
//! here: add fields, never rename one or change what it means.
//!
//! The file is an envelope, `{"payload": "...", "signature": "<hex>"}`. The signature covers the
//! payload's bytes exactly as written, so no two programs have to agree on how to spell JSON.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::christmas::Day;

/// The public half of the publishing key, as hex. Empty until the owner has made one
/// (`sh tools/announcement-key.sh`), and an app built without one asks for nothing.
pub const PUBLIC_KEY: &str = include_str!("../announcements.pub");

/// The largest file an app reads.
pub const MAX_BYTES: u64 = 64 * 1024;
const MAX_ENTRIES: usize = 20;
const MAX_TITLE: usize = 80;
const MAX_MESSAGE: usize = 600;
const MAX_LABEL: usize = 30;
const LINKS: &str = "/AnalogicGoose/GoosicReborn";

/// A feature that can be left off. Playback is not one of them: what plays is `goosic-core`'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Feature {
    Lyrics,
    DiscordStatus,
    /// Ratings, subscriptions and playlist changes made in the account.
    LibraryEdits,
}

impl Feature {
    pub fn parse(name: &str) -> Option<Self> {
        serde_json::from_value(Value::String(name.to_owned())).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub label: String,
    pub url: String,
}

/// Which copies an entry is for. Everything left out means every copy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Audience {
    /// `macos`, `windows`, `linux`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_build: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_build: Option<u64>,
}

impl Audience {
    /// A development build has no number, so an entry limited by version is not for it.
    fn includes(&self, platform: &str, build: Option<u64>) -> bool {
        let platform = self.platforms.is_empty() || self.platforms.iter().any(|p| p == platform);
        let from = self
            .min_build
            .is_none_or(|min| build.is_some_and(|b| b >= min));
        let to = self
            .max_build
            .is_none_or(|max| build.is_some_and(|b| b <= max));
        platform && from && to
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Announcement {
    /// Remembered by a copy once shown.
    pub id: String,
    pub title: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// `YYYY-MM-DD` on the listener's calendar; from the start when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts: Option<String>,
    /// The last day it is shown. Required, so a copy that stays offline forgets it too.
    pub ends: String,
    #[serde(default)]
    pub audience: Audience,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switch {
    pub feature: Feature,
    /// The last day it stays off; until switched back on when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<String>,
    #[serde(default)]
    pub audience: Audience,
}

/// Everything one accepted file says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Board {
    /// Rises with every publication.
    pub sequence: u64,
    pub announcements: Vec<Announcement>,
    pub switches: Vec<Switch>,
}

/// Which features to leave off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SwitchedOff {
    pub lyrics: bool,
    pub discord_status: bool,
    pub library_edits: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("the announcements file is too large")]
    TooLarge,
    #[error("the announcements file could not be read")]
    Unreadable,
    #[error("the announcements file is not signed by Goosic")]
    Signature,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    payload: String,
    signature: String,
}

/// Reads a file that is signed by `public_key`. An entry this build does not understand, or that
/// breaks a limit, is left out and the rest still count.
pub fn open(file: &str, public_key: &str) -> Result<Board, Refused> {
    if file.len() as u64 > MAX_BYTES {
        return Err(Refused::TooLarge);
    }
    let envelope: Envelope = serde_json::from_str(file).map_err(|_| Refused::Unreadable)?;
    let key = bytes::<32>(public_key.trim())
        .and_then(|key| VerifyingKey::from_bytes(&key).ok())
        .ok_or(Refused::Signature)?;
    let signature = bytes::<64>(&envelope.signature).ok_or(Refused::Signature)?;
    key.verify_strict(
        envelope.payload.as_bytes(),
        &Signature::from_bytes(&signature),
    )
    .map_err(|_| Refused::Signature)?;

    #[derive(Deserialize)]
    struct Payload {
        sequence: u64,
        #[serde(default)]
        announcements: Vec<Value>,
        #[serde(default)]
        switches: Vec<Value>,
    }
    let payload: Payload =
        serde_json::from_str(&envelope.payload).map_err(|_| Refused::Unreadable)?;
    Ok(Board {
        sequence: payload.sequence,
        announcements: entries(payload.announcements)
            .filter(Announcement::is_sound)
            .take(MAX_ENTRIES)
            .collect(),
        switches: entries(payload.switches)
            .filter(|switch: &Switch| switch.ends.as_deref().is_none_or(|d| day(d).is_some()))
            .take(MAX_ENTRIES)
            .collect(),
    })
}

fn entries<T: serde::de::DeserializeOwned>(values: Vec<Value>) -> impl Iterator<Item = T> {
    values
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
}

/// Signs a board into the file the apps read.
pub fn seal(board: &Board, private_key: &str) -> Result<String, Refused> {
    let key = bytes::<32>(private_key.trim()).ok_or(Refused::Signature)?;
    let key = SigningKey::from_bytes(&key);
    let payload = serde_json::to_string(board).map_err(|_| Refused::Unreadable)?;
    let signature = hex(&key.sign(payload.as_bytes()).to_bytes());
    let file =
        serde_json::to_string(&Envelope { payload, signature }).map_err(|_| Refused::Unreadable)?;
    if file.len() as u64 > MAX_BYTES {
        return Err(Refused::TooLarge);
    }
    Ok(file)
}

/// The public key that belongs to a private one, both as hex.
pub fn public_key_of(private_key: &str) -> Option<String> {
    let key = SigningKey::from_bytes(&bytes::<32>(private_key.trim())?);
    Some(hex(key.verifying_key().as_bytes()))
}

impl Board {
    /// The first announcement still to be shown to this copy.
    pub fn next(
        &self,
        today: Day,
        platform: &str,
        build: Option<u64>,
        seen: &[String],
    ) -> Option<&Announcement> {
        let today = (today.year, today.month, today.day);
        self.announcements.iter().find(|entry| {
            entry
                .starts
                .as_deref()
                .and_then(day)
                .is_none_or(|d| d <= today)
                && day(&entry.ends).is_some_and(|d| today <= d)
                && entry.audience.includes(platform, build)
                && !seen.contains(&entry.id)
        })
    }

    pub fn switched_off(&self, today: Day, platform: &str, build: Option<u64>) -> SwitchedOff {
        let today = (today.year, today.month, today.day);
        let mut off = SwitchedOff::default();
        for switch in &self.switches {
            let over = switch
                .ends
                .as_deref()
                .and_then(day)
                .is_some_and(|d| d < today);
            if over || !switch.audience.includes(platform, build) {
                continue;
            }
            match switch.feature {
                Feature::Lyrics => off.lyrics = true,
                Feature::DiscordStatus => off.discord_status = true,
                Feature::LibraryEdits => off.library_edits = true,
            }
        }
        off
    }
}

impl Announcement {
    /// Whether every field is within its limit.
    pub fn is_sound(&self) -> bool {
        let id = !self.id.is_empty()
            && self.id.len() <= 64
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        id && words(&self.title, MAX_TITLE, false)
            && words(&self.message, MAX_MESSAGE, true)
            && self.starts.as_deref().is_none_or(|d| day(d).is_some())
            && day(&self.ends).is_some()
            && self
                .link
                .as_ref()
                .is_none_or(|link| words(&link.label, MAX_LABEL, false) && allowed(&link.url))
    }
}

fn words(text: &str, most: usize, lines: bool) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= most
        && !text
            .chars()
            .any(|c| c.is_control() && !(lines && c == '\n'))
}

/// Only Goosic's own repository on GitHub.
fn allowed(link: &str) -> bool {
    url::Url::parse(link).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str() == Some("github.com")
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && url
                .path()
                .strip_prefix(LINKS)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

fn day(text: &str) -> Option<(i32, u8, u8)> {
    let shape = text.len() == 10
        && text.bytes().enumerate().all(|(at, b)| match at {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        });
    if !shape {
        return None;
    }
    let (month, date) = (text[5..7].parse().ok()?, text[8..].parse().ok()?);
    ((1..=12).contains(&month) && (1..=31).contains(&date)).then_some((
        text[..4].parse().ok()?,
        month,
        date,
    ))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn bytes<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A key for tests only.
    const PRIVATE: &str = "0707070707070707070707070707070707070707070707070707070707070707";

    fn signed(payload: Value) -> String {
        let payload = payload.to_string();
        let key = SigningKey::from_bytes(&[7; 32]);
        let signature = hex(&key.sign(payload.as_bytes()).to_bytes());
        json!({ "payload": payload, "signature": signature }).to_string()
    }

    fn key() -> String {
        public_key_of(PRIVATE).unwrap()
    }

    fn news(id: &str) -> Value {
        json!({ "id": id, "title": "Hello", "message": "Words", "ends": "2027-01-31" })
    }

    fn today(month: u8, day: u8) -> Day {
        Day {
            year: 2027,
            month,
            day,
        }
    }

    #[test]
    fn only_an_untouched_file_from_the_owner_is_read() {
        let file = signed(json!({ "sequence": 1, "announcements": [news("a")] }));
        assert_eq!(open(&file, &key()).unwrap().announcements.len(), 1);
        assert_eq!(
            open(&file.replace("Words", "Worse"), &key()),
            Err(Refused::Signature)
        );
        let other = public_key_of(&"08".repeat(32)).unwrap();
        assert_eq!(open(&file, &other), Err(Refused::Signature));
        assert_eq!(open(&file, ""), Err(Refused::Signature));
        assert_eq!(open("{", &key()), Err(Refused::Unreadable));
        let long = " ".repeat(MAX_BYTES as usize + 1);
        assert_eq!(open(&long, &key()), Err(Refused::TooLarge));
    }

    #[test]
    fn an_entry_this_build_cannot_trust_is_left_out_and_the_rest_stay() {
        let mut unknown = news("newer");
        unknown["video"] = json!("x");
        let mut elsewhere = news("elsewhere");
        elsewhere["link"] = json!({ "label": "Go", "url": "https://example.com/" });
        let mut traversal = news("traversal");
        traversal["link"] = json!({ "label": "Go",
            "url": "https://github.com/AnalogicGoose/GoosicReborn/../../someone" });
        let mut forever = news("forever");
        forever.as_object_mut().unwrap().remove("ends");
        let mut good = news("good");
        good["link"] = json!({ "label": "Notes",
            "url": "https://github.com/AnalogicGoose/GoosicReborn/releases" });
        let file = signed(json!({
            "sequence": 2,
            "later": true,
            "announcements": [unknown, elsewhere, traversal, forever, good],
            "switches": [{ "feature": "teleport" }, { "feature": "lyrics" }],
        }));
        let board = open(&file, &key()).unwrap();
        assert_eq!(board.announcements.len(), 1);
        assert_eq!(board.announcements[0].id, "good");
        assert_eq!(board.switches.len(), 1);
    }

    #[test]
    fn an_announcement_keeps_to_its_dates_and_audience_and_is_shown_once() {
        let mut windows = news("windows");
        windows["starts"] = json!("2027-01-10");
        windows["audience"] = json!({ "platforms": ["windows"], "minBuild": 60000 });
        let file = signed(json!({ "sequence": 3, "announcements": [windows] }));
        let board = open(&file, &key()).unwrap();
        let shown = |month, date, platform, build, seen: &[String]| {
            board
                .next(today(month, date), platform, build, seen)
                .is_some()
        };
        assert!(shown(1, 10, "windows", Some(60000), &[]));
        assert!(shown(1, 31, "windows", Some(60099), &[]));
        assert!(!shown(1, 9, "windows", Some(60000), &[]));
        assert!(!shown(2, 1, "windows", Some(60000), &[]));
        assert!(!shown(1, 10, "linux", Some(60000), &[]));
        assert!(!shown(1, 10, "windows", Some(50005), &[]));
        assert!(!shown(1, 10, "windows", None, &[]));
        assert!(!shown(1, 10, "windows", Some(60000), &["windows".into()]));
    }

    #[test]
    fn a_switch_is_off_until_its_date_passes_or_it_is_removed() {
        let file = signed(json!({ "sequence": 4, "switches": [
            { "feature": "lyrics", "ends": "2027-01-05" },
            { "feature": "libraryEdits", "audience": { "platforms": ["linux"] } },
        ]}));
        let board = open(&file, &key()).unwrap();
        let linux = board.switched_off(today(1, 5), "linux", Some(60099));
        assert!(linux.lyrics && linux.library_edits && !linux.discord_status);
        let later = board.switched_off(today(1, 6), "macos", None);
        assert_eq!(later, SwitchedOff::default());
    }

    #[test]
    fn what_is_sealed_opens_again() {
        let board = open(
            &signed(json!({ "sequence": 5, "announcements": [news("a")],
                "switches": [{ "feature": "discordStatus" }] })),
            &key(),
        )
        .unwrap();
        assert_eq!(open(&seal(&board, PRIVATE).unwrap(), &key()), Ok(board));
    }

    #[test]
    fn the_built_in_key_is_empty_or_a_key() {
        let built_in = PUBLIC_KEY.trim();
        assert!(built_in.is_empty() || bytes::<32>(built_in).is_some());
    }
}
