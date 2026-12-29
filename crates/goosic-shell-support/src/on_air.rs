//! Plain-text, user-enabled local sharing metadata. No media, links or account data.

use crate::catalog::Track;
use goosic_protocol::{Owner, PlaybackState};

/// Keep one readable line, preserve Unicode, and bound arbitrary catalog text.
fn field(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(512)
        .collect();
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An optimistic player or a previous lease cannot provide a caption, even if it still has
/// a playing progress sample. The accepted sample must match this generation and account.
pub fn accepted_sample(
    current_generation: Option<u64>,
    sample: Option<&PlaybackState>,
    active_account: Option<&str>,
    transitioning: bool,
) -> bool {
    !transitioning
        && current_generation.is_some()
        && sample.is_some_and(|sample| {
            sample.owner == Owner::OfficialWebView
                && Some(sample.generation) == current_generation
                && sample.sample_sequence > 0
                && sample.account_id.as_deref() == active_account
        })
}

/// Only acknowledged, non-advertisement, uninterrupted playback has a caption.
pub fn caption(track: Option<&Track>, playing: bool, ad: bool, buffering: bool) -> String {
    if !playing || ad || buffering {
        return String::new();
    }
    let Some(track) = track else {
        return String::new();
    };
    let title = field(&track.title);
    let artist = field(&track.artist);
    if title.is_empty() || artist.is_empty() {
        return String::new();
    }
    format!("{title} · {artist}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> Track {
        Track {
            id: "test".into(),
            video_id: "test".into(),
            title: "  Evening\nWater ".into(),
            subtitle: "Not shared".into(),
            artist: "The Harbor Lights".into(),
            artist_id: None,
            album: "Not shared".into(),
            album_id: None,
            duration: String::new(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: Some("https://example.invalid/never-shared".into()),
        }
    }

    #[test]
    fn only_current_acknowledged_generation_and_account_can_share() {
        let mut sample = PlaybackState {
            account_id: Some("synthetic-slot".into()),
            owner: Owner::OfficialWebView,
            generation: 7,
            sample_sequence: 1,
        };
        assert!(accepted_sample(
            Some(7),
            Some(&sample),
            Some("synthetic-slot"),
            false
        ));
        assert!(!accepted_sample(
            None,
            Some(&sample),
            Some("synthetic-slot"),
            false
        ));
        assert!(!accepted_sample(
            Some(7),
            None,
            Some("synthetic-slot"),
            false
        ));
        assert!(!accepted_sample(
            Some(8),
            Some(&sample),
            Some("synthetic-slot"),
            false
        ));
        assert!(!accepted_sample(
            Some(7),
            Some(&sample),
            Some("another-slot"),
            false
        ));
        assert!(!accepted_sample(
            Some(7),
            Some(&sample),
            Some("synthetic-slot"),
            true
        ));
        sample.sample_sequence = 0;
        assert!(!accepted_sample(
            Some(7),
            Some(&sample),
            Some("synthetic-slot"),
            false
        ));
        sample.sample_sequence = 1;
        sample.owner = Owner::None;
        assert!(!accepted_sample(
            Some(7),
            Some(&sample),
            Some("synthetic-slot"),
            false
        ));
        sample.owner = Owner::OfficialWebView;
        sample.account_id = None;
        assert!(accepted_sample(Some(7), Some(&sample), None, false));
    }

    #[test]
    fn only_title_and_artist_are_written_as_one_line() {
        let song = track();
        assert_eq!(
            caption(Some(&song), true, false, false),
            "Evening Water · The Harbor Lights"
        );
    }

    #[test]
    fn nothing_is_written_for_paused_ad_buffering_or_incomplete_metadata() {
        let mut song = track();
        for (playing, ad, buffering) in [
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            assert_eq!(caption(Some(&song), playing, ad, buffering), "");
        }
        assert_eq!(caption(None, true, false, false), "");
        song.artist.clear();
        assert_eq!(caption(Some(&song), true, false, false), "");
    }

    #[test]
    fn unicode_is_preserved_and_control_characters_and_size_are_bounded() {
        let mut song = track();
        song.title = "雨\r\n音".into();
        song.artist = "Écho".repeat(1000);
        let value = caption(Some(&song), true, false, false);
        assert!(value.starts_with("雨 音 · Écho"));
        assert!(!value.contains('\n') && !value.contains('\r'));
        assert!(value.chars().count() <= 1027);
    }
}
