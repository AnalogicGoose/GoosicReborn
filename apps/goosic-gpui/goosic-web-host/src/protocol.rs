//! C1. See docs/WEB_HOST_PROTOCOL.md. Never serialise a bridge event directly.
use goosic_protocol::CatalogPage;
use serde::{Deserialize, Serialize};
use std::num::NonZeroU64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Command {
    #[serde(rename = "profile.open")]
    Open {
        #[serde(deserialize_with = "profile")]
        webkit_profile_id: String,
    },
    #[serde(rename = "profile.close")]
    Close {
        #[serde(deserialize_with = "profile")]
        webkit_profile_id: String,
    },
    /// Signing out: deletes everything the engine keeps for an account, which is its sign-in.
    /// The profile must be closed. The guest's is never deleted.
    #[serde(rename = "profile.erase")]
    Erase {
        #[serde(deserialize_with = "profile")]
        webkit_profile_id: String,
    },
    #[serde(rename = "playback.load")]
    Load {
        generation: u64,
        #[serde(deserialize_with = "video")]
        video_id: String,
        #[serde(deserialize_with = "seconds")]
        start_position: f64,
        #[serde(deserialize_with = "gain")]
        volume: f64,
        /// The song's catalog title, so the host can tell another version of it from a
        /// different song. Compared here and never reported.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    #[serde(rename = "playback.play")]
    Play { generation: u64 },
    #[serde(rename = "playback.pause")]
    Pause { generation: u64 },
    #[serde(rename = "playback.seek")]
    Seek {
        generation: u64,
        #[serde(deserialize_with = "seconds")]
        position: f64,
    },
    #[serde(rename = "playback.volume")]
    Volume {
        generation: u64,
        #[serde(deserialize_with = "gain")]
        volume: f64,
    },
    /// What the system's Now Playing shows of the song, and which of its buttons work; nothing to
    /// clear it. Only WKWebView's host has one to show it in.
    #[serde(rename = "playback.present")]
    Present {
        generation: u64,
        shown: Option<Shown>,
    },
    #[serde(rename = "login.begin")]
    Begin { request_id: NonZeroU64 },
    #[serde(rename = "login.commit")]
    Commit { request_id: NonZeroU64 },
    #[serde(rename = "login.cancel")]
    Cancel { request_id: NonZeroU64 },
    #[serde(rename = "personal.read")]
    Read {
        request_id: NonZeroU64,
        reader: Reader,
        cursor: Option<NonZeroU64>,
    },
    /// One named change to the account. The shell never composes an authenticated request.
    #[serde(rename = "personal.change")]
    Change {
        request_id: NonZeroU64,
        change: Change,
    },
    /// Asks for the active account's own picture, which its page shows.
    #[serde(rename = "personal.picture")]
    Picture { request_id: NonZeroU64 },
    /// Asks whether the active account has Premium.
    #[serde(rename = "personal.membership")]
    Membership { request_id: NonZeroU64 },
    #[serde(rename = "quit")]
    Quit {},
}

/// Confirmed playback, already projected by the shell from Rust's state (`media.rs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shown {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// An https address, or nothing.
    #[serde(deserialize_with = "picture")]
    pub artwork: Option<String>,
    pub state: Showing,
    #[serde(deserialize_with = "seconds")]
    pub position: f64,
    #[serde(deserialize_with = "seconds")]
    pub duration: f64,
    pub next: bool,
    pub previous: bool,
    pub seek: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Showing {
    Playing,
    Paused,
}

/// A button of the system's media controls, a media key or a headset. It is a request; the shell
/// decides.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "camelCase", deny_unknown_fields)]
pub enum MediaCommand {
    Play {},
    Pause {},
    Stop {},
    Next {},
    Previous {},
    SeekTo {
        #[serde(deserialize_with = "seconds")]
        position: f64,
    },
    SeekBy {
        #[serde(deserialize_with = "offset")]
        offset: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Reader {
    Browse {
        #[serde(deserialize_with = "identifier")]
        browse_id: String,
        #[serde(default, skip_serializing_if = "Shape::is_auto")]
        shape: Shape,
    },
    Radio {
        #[serde(deserialize_with = "video")]
        video_id: String,
    },
}

/// How a page is to be read, which its answer alone does not settle: an album and an artist are
/// both shelves of rows to a parser. Only the caller knows which it asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    #[default]
    Auto,
    Tracks,
    Shelves,
}

impl Shape {
    fn is_auto(&self) -> bool {
        *self == Self::Auto
    }
}

/// Everything the shell can ask to be changed. The names and the arguments are the reader
/// program's own (`PersonalCatalog.js`), so the two cannot disagree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "operation",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Change {
    RateTrack {
        #[serde(deserialize_with = "video")]
        video_id: String,
        status: Rating,
    },
    /// Saving a playlist, or an album by its playlist id, into the library.
    RatePlaylist {
        #[serde(deserialize_with = "identifier")]
        playlist_id: String,
        saved: bool,
    },
    SetSubscription {
        #[serde(deserialize_with = "identifier")]
        channel_id: String,
        subscribed: bool,
    },
    AddToPlaylist {
        #[serde(deserialize_with = "identifier")]
        playlist_id: String,
        #[serde(deserialize_with = "video")]
        video_id: String,
    },
    /// `set_video_id` names one entry: a playlist can hold the same song twice.
    RemoveFromPlaylist {
        #[serde(deserialize_with = "identifier")]
        playlist_id: String,
        #[serde(deserialize_with = "video")]
        video_id: String,
        #[serde(deserialize_with = "identifier")]
        set_video_id: String,
    },
    /// Moves an entry before another, or to the end when there is no successor.
    MovePlaylistItem {
        #[serde(deserialize_with = "identifier")]
        playlist_id: String,
        #[serde(deserialize_with = "identifier")]
        set_video_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        successor_set_video_id: Option<String>,
    },
    CreatePlaylist {
        #[serde(deserialize_with = "name")]
        title: String,
        privacy: Privacy,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        video_ids: Vec<String>,
    },
    RenamePlaylist {
        #[serde(deserialize_with = "identifier")]
        playlist_id: String,
        #[serde(deserialize_with = "name")]
        title: String,
    },
    SetPlaylistPrivacy {
        #[serde(deserialize_with = "identifier")]
        playlist_id: String,
        privacy: Privacy,
    },
    DeletePlaylist {
        #[serde(deserialize_with = "identifier")]
        playlist_id: String,
    },
    /// Changes nothing: the playlists this account may edit.
    ListUserPlaylists {},
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Rating {
    Like,
    Dislike,
    Indifferent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Privacy {
    Private,
    Unlisted,
    Public,
}

/// A playlist the account owns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnPlaylist {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub thumbnail: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "event",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Event {
    Ready {
        engine: Engine,
    },
    Sample {
        generation: u64,
        sequence: NonZeroU64,
        state: State,
        #[serde(deserialize_with = "seconds")]
        position: f64,
        #[serde(deserialize_with = "seconds")]
        duration: f64,
        advertisement: bool,
        buffering: bool,
        #[serde(deserialize_with = "gain")]
        volume: f64,
        muted: bool,
    },
    PlayOutcome {
        generation: u64,
        outcome: Outcome,
    },
    /// The page left the granted song for one of its own. It has been paused.
    MovedOn {
        generation: u64,
        outcome: Moved,
    },
    /// An advertisement began on an account's page: what that page says of its own session, for the
    /// log. Nothing where it does not say.
    Advertised {
        generation: u64,
        signed_in: Option<bool>,
        premium: Option<bool>,
    },
    Media {
        generation: u64,
        press: MediaCommand,
    },
    Rejected {
        reason: Rejection,
    },
    #[serde(rename = "login.staged")]
    Staged {
        request_id: NonZeroU64,
        account: StagedAccount,
    },
    #[serde(rename = "login.state")]
    Login {
        request_id: NonZeroU64,
        state: LoginState,
    },
    #[serde(rename = "personal.page")]
    Page {
        request_id: NonZeroU64,
        /// The anonymous catalog's own shape: titles, ids, durations and artwork addresses.
        /// Its `nextCursor` is always absent; `cursor` is the way on.
        page: Box<CatalogPage>,
        /// Beside each of the page's `tracks`, the playlist entry it is, or nothing.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        entries: Vec<Option<String>>,
        cursor: Option<NonZeroU64>,
    },
    #[serde(rename = "personal.changed")]
    Changed {
        request_id: NonZeroU64,
        /// The playlist a creation made.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        playlist_id: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        playlists: Vec<OwnPlaylist>,
    },
    #[serde(rename = "personal.picture")]
    Picture {
        request_id: NonZeroU64,
        #[serde(deserialize_with = "portrait")]
        avatar_url: Option<String>,
    },
    /// `premium` is nothing when the account's page did not say clearly.
    #[serde(rename = "personal.membership")]
    Membership {
        request_id: NonZeroU64,
        premium: Option<bool>,
    },
    #[serde(rename = "profile.erased")]
    Erased {
        webkit_profile_id: String,
    },
    NavigationRefused {
        surface: Surface,
    },
    Error {
        code: Code,
        request_id: Option<NonZeroU64>,
    },
}

/// The shell receives the two generated identifiers, one sanitised display label and the address of
/// the account's public picture. The other completion evidence (email, channel and the raw response)
/// stays in the host.
#[derive(Serialize, Deserialize)]
#[serde(try_from = "AccountFields")]
pub struct StagedAccount(AccountFields);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AccountFields {
    #[serde(deserialize_with = "profile")]
    account_id: String,
    #[serde(deserialize_with = "profile")]
    webkit_profile_id: String,
    display_name: String,
    #[serde(
        default,
        deserialize_with = "portrait",
        skip_serializing_if = "Option::is_none"
    )]
    avatar_url: Option<String>,
}

impl TryFrom<AccountFields> for StagedAccount {
    type Error = &'static str;

    fn try_from(fields: AccountFields) -> Result<Self, Self::Error> {
        use goosic_shell_support::{bridge::GUEST_PROFILE_ID, login};
        let invalid = "invalid staged account";
        let name = &fields.display_name;
        if !login::are_distinct_profiles(&fields.account_id, &fields.webkit_profile_id)
            || [&fields.account_id, &fields.webkit_profile_id]
                .iter()
                .any(|id| {
                    uuid::Uuid::parse_str(id).map_or(true, |v| v.is_nil() || v == GUEST_PROFILE_ID)
                })
            || name.trim().is_empty()
            || name.len() > login::MAX_DISPLAY_NAME_BYTES
            || name.chars().any(char::is_control)
            || name.contains("://")
        {
            return Err(invalid);
        }
        Ok(Self(fields))
    }
}

impl StagedAccount {
    pub fn from_completion(
        account_id: uuid::Uuid,
        profile_id: uuid::Uuid,
        metadata: &[u8],
        origin: &str,
    ) -> Option<Self> {
        use goosic_shell_support::login;
        let result = login::make_result(account_id, profile_id, metadata, origin)?;
        Self::try_from(AccountFields {
            account_id: result.account_id.to_string(),
            webkit_profile_id: result.profile_id.to_string(),
            display_name: result.summary.display_name,
            avatar_url: login::account_picture(result.summary.avatar_url.as_deref()),
        })
        .ok()
    }

    /// The account, its profile, its name and its picture.
    pub fn into_parts(self) -> (String, String, String, Option<String>) {
        (
            self.0.account_id,
            self.0.webkit_profile_id,
            self.0.display_name,
            self.0.avatar_url,
        )
    }
}

#[derive(Serialize, Deserialize)]
pub enum Engine {
    WKWebView,
    WebView2,
    WebKitGTK,
}

macro_rules! choices {
 ($name:ident: $($value:ident),+) => {
 #[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,Deserialize)]
 #[serde(rename_all="camelCase")]
 pub enum $name { $($value),+ }
 };
}
choices!(State: Playing,Paused,Ended);
choices!(Outcome: Started,Blocked,Failed);
choices!(Moved: Ended,Refused);
choices!(Rejection: InvalidSample,StaleGeneration,InvalidCommand);
choices!(LoginState: SignedIn,Cancelled,Failed);
choices!(Surface: Playback,Login,Personal);
choices!(Code: Unavailable,InvalidCommand,NoProfile,Timeout,SignedOut);

macro_rules! checked {
    ($name:ident,$ty:ty,$valid:expr) => {
        fn $name<'de, D: serde::Deserializer<'de>>(d: D) -> Result<$ty, D::Error> {
            let value = <$ty>::deserialize(d)?;
            if ($valid)(&value) {
                Ok(value)
            } else {
                Err(serde::de::Error::custom("invalid field"))
            }
        }
    };
}
checked!(video, String, |s: &String| {
    goosic_shell_support::bridge::is_valid_video_id(s)
});
checked!(profile, String, |s: &String| uuid::Uuid::parse_str(s)
    .is_ok_and(|id| id.to_string() == *s));
checked!(identifier, String, |s: &String| (1..=256)
    .contains(&s.len())
    && s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)));
checked!(seconds, f64, |v: &f64| v.is_finite() && *v >= 0.0);
checked!(gain, f64, |v: &f64| (0.0..=1.0).contains(v));
checked!(name, String, |s: &String| {
    !s.trim().is_empty() && s.len() <= 600 && !s.chars().any(char::is_control)
});
checked!(offset, f64, |v: &f64| *v != 0.0 && v.abs() <= 3600.0);
checked!(portrait, Option<String>, |s: &Option<String>| {
    s.as_ref()
        .is_none_or(|s| goosic_shell_support::login::account_picture(Some(s)).as_ref() == Some(s))
});
checked!(picture, Option<String>, |s: &Option<String>| {
    s.as_ref()
        .is_none_or(|s| s.starts_with("https://") && s.len() <= 4096)
});
