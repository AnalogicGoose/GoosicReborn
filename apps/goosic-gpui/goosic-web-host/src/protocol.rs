//! C1. See docs/WEB_HOST_PROTOCOL.md. Never serialise a bridge event directly.
use serde::{Deserialize, Serialize};
use std::num::NonZeroU64;

#[derive(Serialize, Deserialize)]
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
    #[serde(rename = "quit")]
    Quit {},
}

#[derive(Serialize, Deserialize)]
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
    },
    Radio {
        #[serde(deserialize_with = "video")]
        video_id: String,
    },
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
        items: Vec<Item>,
        cursor: Option<NonZeroU64>,
        truncated: bool,
    },
    NavigationRefused {
        surface: Surface,
    },
    Error {
        code: Code,
        request_id: Option<NonZeroU64>,
    },
}

/// The shell receives the two generated identifiers and one sanitised display label.
/// Completion evidence (email, channel, avatar and the raw response) stays in the host.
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
        let result =
            goosic_shell_support::login::make_result(account_id, profile_id, metadata, origin)?;
        Self::try_from(AccountFields {
            account_id: result.account_id.to_string(),
            webkit_profile_id: result.profile_id.to_string(),
            display_name: result.summary.display_name,
        })
        .ok()
    }

    pub fn into_parts(self) -> (String, String, String) {
        (
            self.0.account_id,
            self.0.webkit_profile_id,
            self.0.display_name,
        )
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub kind: Kind,
    #[serde(deserialize_with = "identifier")]
    pub id: String,
    pub title: String,
}

#[derive(Serialize, Deserialize)]
pub enum Engine {
    WKWebView,
    WebView2,
    WebKitGTK,
}

macro_rules! choices {
 ($name:ident: $($value:ident),+) => {
 #[derive(Serialize,Deserialize)]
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
choices!(Code: Unavailable,InvalidCommand,NoProfile,Timeout);
choices!(Kind: Track,Album,Artist,Playlist);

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
