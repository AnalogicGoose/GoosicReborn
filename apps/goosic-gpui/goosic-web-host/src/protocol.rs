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
    Rejected {
        reason: Rejection,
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
