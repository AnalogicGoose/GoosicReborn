//! Which album a song is on, for a row or a card that did not say.
//!
//! The watch queue names the album of every official audio track. A music video names none, so
//! its audio version is looked for among the songs, and taken only when both the title and the
//! artist match: a wrong album is worse than none. A fan upload is on no album and is not guessed
//! at.

use goosic_protocol::CatalogItem;
use serde_json::Value;

use crate::{json, parse};

/// What the watch queue says about one video.
pub(crate) struct Watched {
    pub item: CatalogItem,
    /// Whether it is an official music video, the one kind worth matching to a song.
    pub official_video: bool,
}

pub(crate) fn watched(video_id: &str, response: &Value) -> Option<Watched> {
    json::collect(response, "playlistPanelVideoRenderer")
        .into_iter()
        .find(|row| row.get("videoId").and_then(Value::as_str) == Some(video_id))
        .and_then(|row| {
            Some(Watched {
                item: parse::queue_item(row)?,
                official_video: json::first(row, "musicVideoType").and_then(Value::as_str)
                    == Some("MUSIC_VIDEO_TYPE_OMV"),
            })
        })
}

/// What to search the songs for to find a video's audio version.
pub(crate) fn query(video: &CatalogItem) -> Option<String> {
    let artist = video.artist.as_deref()?;
    Some(format!("{} {artist}", plain_title(&video.title, artist)))
}

/// The first of `songs` that is the same song by the same artist and names its album.
pub(crate) fn audio_version<'a>(
    video: &CatalogItem,
    songs: impl IntoIterator<Item = &'a CatalogItem>,
) -> Option<&'a CatalogItem> {
    let artist = video.artist.as_deref()?;
    let title = key(&plain_title(&video.title, artist));
    songs.into_iter().find(|song| {
        let by_same = match (&video.artist_id, &song.artist_id) {
            (Some(one), Some(other)) if one == other => true,
            _ => song
                .artist
                .as_deref()
                .is_some_and(|name| key(name) == key(artist)),
        };
        by_same && song.album_id.is_some() && !title.is_empty() && key(&song.title) == title
    })
}

/// A video's title without what only says it is a video: a leading "Artist - " and brackets such
/// as "(Official Video)". "(Remix)" and "(Live)" stay, because those are different songs.
fn plain_title(title: &str, artist: &str) -> String {
    let title = match title.split_once(" - ") {
        Some((lead, rest)) if key(lead) == key(artist) => rest,
        _ => title,
    };
    let mut plain = String::new();
    let mut rest = title;
    while let Some(open) = rest.find(['(', '[']) {
        let close = if rest[open..].starts_with('(') {
            ')'
        } else {
            ']'
        };
        let Some(length) = rest[open..].find(close) else {
            break;
        };
        let end = open + length + 1;
        plain.push_str(&rest[..open]);
        if !describes_the_video(&rest[open + 1..end - 1]) {
            plain.push_str(&rest[open..end]);
        }
        rest = &rest[end..];
    }
    plain.push_str(rest);
    plain.trim().to_owned()
}

fn describes_the_video(bracketed: &str) -> bool {
    let words = bracketed.to_lowercase();
    !["remix", "live", "acoustic", "version", "edit"]
        .iter()
        .any(|other| words.contains(other))
        && ["official", "video", "audio", "lyric", "visualizer"]
            .iter()
            .any(|mark| words.contains(mark))
}

/// Letters and digits only, lower case, so punctuation and spacing do not part two spellings.
fn key(text: &str) -> String {
    text.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_protocol::CatalogItemKind;

    fn song(title: &str, artist: &str, album_id: Option<&str>) -> CatalogItem {
        CatalogItem {
            kind: CatalogItemKind::Song,
            id: "videoid".into(),
            title: title.into(),
            subtitle: String::new(),
            artist: Some(artist.into()),
            artist_id: None,
            album: None,
            album_id: album_id.map(str::to_owned),
            duration: None,
            thumbnail: None,
            video_id: Some("videoid".into()),
            explicit: false,
            unavailable: false,
            color: None,
        }
    }

    #[test]
    fn a_videos_title_loses_only_what_says_it_is_a_video() {
        for (title, plain) in [
            ("Signal Fires (Official Video)", "Signal Fires"),
            (
                "Night Windows - Signal Fires [Official Audio]",
                "Signal Fires",
            ),
            ("Signal Fires (Remix) (Lyric Video)", "Signal Fires (Remix)"),
            ("Signal Fires (Live Video)", "Signal Fires (Live Video)"),
            (
                "Signal Fires (feat. Blue North)",
                "Signal Fires (feat. Blue North)",
            ),
            ("Signal Fires (unclosed", "Signal Fires (unclosed"),
        ] {
            assert_eq!(plain_title(title, "Night Windows"), plain, "{title}");
        }
    }

    #[test]
    fn only_the_same_song_by_the_same_artist_lends_its_album() {
        let video = song("Signal Fires (Official Video)", "Night Windows", None);
        let songs = [
            song("Signal Fires", "Blue North", Some("MPREb_cover")),
            song("Signal Fires (Remix)", "Night Windows", Some("MPREb_remix")),
            song("Signal Fires", "Night Windows", None),
            song("Signal fires", "Night Windows", Some("MPREb_right")),
        ];
        let found = audio_version(&video, &songs).unwrap();
        assert_eq!(found.album_id.as_deref(), Some("MPREb_right"));
        assert!(audio_version(&video, &songs[..3]).is_none());
    }
}
