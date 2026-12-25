//! The words of the song the queue is on, from the service or a file the listener chose.
use super::{snapshots::Reply, ShellState};
use goosic_protocol::{LyricsDocument, LyricsQuery, RequestPayload};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::lyrics::duration_seconds;
use std::rc::Rc;

pub(super) enum LyricsAnswer {
    Found(LyricsDocument),
    Missing,
    Failed,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub enum Words {
    #[default]
    None,
    Loading,
    /// Shared, since what shows the words reads them for every frame.
    Found(Rc<LyricsDocument>),
    /// The song has none that anyone published.
    Missing,
    Failed,
}

#[derive(Default)]
pub struct Lyrics {
    /// The song `words` belongs to.
    pub video_id: Option<String>,
    pub words: Words,
    ticket: u64,
    /// The length the page reports for the recording that plays, in whole seconds, and the song
    /// it is for. YouTube Music may play another cut than the catalog row lists, such as a music
    /// video with an intro, and a length off by that intro matches the wrong lyrics.
    measured: Option<(String, u32)>,
    /// The length the service was last asked with for `video_id`. Nothing when the words came
    /// from a file, or no one was asked.
    asked: Option<Option<u32>>,
}

impl Lyrics {
    pub(super) fn clear(&mut self) {
        // The ticket stays, so an answer on its way is not taken for a later one.
        self.video_id = None;
        self.words = Words::None;
        self.asked = None;
    }

    fn measured_for(&self, video_id: &str) -> Option<u32> {
        let (id, seconds) = self.measured.as_ref()?;
        (id == video_id).then_some(*seconds)
    }
}

/// What the lookup is asked for a song: the length of the recording that plays when the page has
/// reported one, and the catalog's otherwise.
fn query(track: &Track, measured: Option<u32>) -> LyricsQuery {
    LyricsQuery {
        title: track.title.clone(),
        artist: artist(track),
        album: track.album.clone(),
        duration_seconds: measured.or_else(|| duration_seconds(&track.duration)),
    }
}

/// The row's artist. A row without one may say it in its subtitle, which counts only when it is
/// nothing but a name: a home shelf's "Song • The Weeknd" or "Ecoficient • 356K views" would match
/// whatever record happened to carry that text.
fn artist(track: &Track) -> String {
    let artist = track.artist.trim();
    if !artist.is_empty() {
        return artist.to_owned();
    }
    let subtitle = track.subtitle.trim();
    if subtitle.contains(['•', '·']) {
        return String::new();
    }
    subtitle.to_owned()
}

/// A reported length in whole seconds, when it is one.
fn whole_seconds(seconds: f64) -> Option<u32> {
    (seconds > 0. && seconds < 86_400.).then(|| seconds.round() as u32)
}

/// Whether words found with one length should be looked for again with the recording's own. Two
/// seconds either way is the same recording.
fn asks_again(asked: Option<u32>, measured: u32) -> bool {
    asked.is_none_or(|asked| asked.abs_diff(measured) >= 2)
}

impl ShellState {
    /// Finds the current song's lyrics, once per song. `again` asks after a failure.
    /// ShellViewModel.cs:1259 LoadLyricsAsync
    pub fn load_lyrics(&mut self, again: bool) {
        let Some(track) = self.current_track().cloned() else {
            self.lyrics.clear();
            return;
        };
        if !again && self.lyrics.video_id.as_deref() == Some(track.video_id.as_str()) {
            return;
        }
        self.lyrics.ticket += 1;
        self.lyrics.video_id = Some(track.video_id.clone());
        self.lyrics.words = Words::Failed;
        self.lyrics.asked = None;
        let Some(connection) = &self.connection else {
            return;
        };
        let (ticket, replies) = (self.lyrics.ticket, connection.replies.clone());
        let lyrics = query(&track, self.lyrics.measured_for(&track.video_id));
        self.lyrics.asked = Some(lyrics.duration_seconds);
        let payload = RequestPayload {
            lyrics: Some(lyrics),
            ..Default::default()
        };
        self.lyrics.words = Words::Loading;
        connection
            .client
            .send("lyrics.get", payload, move |result| {
                use goosic_shell_support::TransportError;
                let answer = match result {
                    Ok(answer) if answer.ok => answer
                        .payload
                        .and_then(|payload| payload.lyrics)
                        .filter(|document| !document.lines.is_empty())
                        .map_or(LyricsAnswer::Missing, LyricsAnswer::Found),
                    Ok(answer) => match answer.error {
                        Some(error) if is_missing(&error.code) => LyricsAnswer::Missing,
                        _ => LyricsAnswer::Failed,
                    },
                    Err(TransportError::Remote { code, .. }) if is_missing(&code) => {
                        LyricsAnswer::Missing
                    }
                    Err(_) => LyricsAnswer::Failed,
                };
                let _ = replies.unbounded_send(Reply::Lyrics(ticket, answer));
            });
    }

    /// Uses a file the listener chose, for as long as this song's words are held. Only for the song
    /// it was chosen for.
    pub fn import_lyrics(&mut self, video_id: &str, document: LyricsDocument) -> bool {
        let current = self.current_track().map(|track| track.video_id.as_str());
        if current != Some(video_id) || document.lines.is_empty() {
            return false;
        }
        // Whatever is still on its way is not wanted any more.
        self.lyrics.ticket += 1;
        self.lyrics.video_id = Some(video_id.to_owned());
        self.lyrics.words = Words::Found(document.into());
        self.lyrics.asked = None;
        true
    }

    /// The page reports how long the recording of `video_id` is. Words already asked for with a
    /// length it does not match, the catalog's most often, are looked for again. True when that
    /// changed what is shown.
    pub fn measured_length(&mut self, video_id: &str, seconds: f64) -> bool {
        let Some(measured) = whole_seconds(seconds) else {
            return false;
        };
        if self.lyrics.measured_for(video_id) == Some(measured) {
            return false;
        }
        self.lyrics.measured = Some((video_id.to_owned(), measured));
        let current = self.current_track().map(|track| track.video_id.as_str());
        let asked = match self.lyrics.asked {
            Some(asked) if current == Some(video_id) => asked,
            _ => return false,
        };
        if self.lyrics.video_id.as_deref() != Some(video_id) || !asks_again(asked, measured) {
            return false;
        }
        self.load_lyrics(true);
        true
    }

    pub(super) fn lyrics_answered(&mut self, ticket: u64, answer: LyricsAnswer) -> bool {
        if ticket != self.lyrics.ticket || self.lyrics.words != Words::Loading {
            return false;
        }
        self.lyrics.words = match answer {
            LyricsAnswer::Found(document) => Words::Found(document.into()),
            LyricsAnswer::Missing => Words::Missing,
            LyricsAnswer::Failed => Words::Failed,
        };
        true
    }
}

fn is_missing(code: &str) -> bool {
    code == "lyricsNotFound"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(artist: &str, subtitle: &str, duration: &str) -> Track {
        Track {
            id: "v".into(),
            title: "Blinding Lights".into(),
            subtitle: subtitle.into(),
            artist: artist.into(),
            artist_id: None,
            album: "After Hours".into(),
            album_id: None,
            duration: duration.into(),
            video_id: "v".into(),
            explicit: false,
            is_video: false,
            thumbnail: None,
        }
    }

    #[test]
    fn the_recording_that_plays_decides_the_length() {
        let song = track("The Weeknd", "", "3:20");
        assert_eq!(query(&song, Some(262)).duration_seconds, Some(262));
        assert_eq!(query(&song, None).duration_seconds, Some(200));
        assert_eq!(query(&track("A", "", "soon"), None).duration_seconds, None);
        assert_eq!(whole_seconds(261.5), Some(262));
        for nothing in [0., -1., f64::NAN, f64::INFINITY, 90_000.] {
            assert_eq!(whole_seconds(nothing), None, "{nothing}");
        }
    }

    #[test]
    fn only_another_recording_is_looked_for_again() {
        assert!(asks_again(Some(200), 262), "a music video with an intro");
        assert!(asks_again(None, 200), "the catalog had no length");
        assert!(
            !asks_again(Some(200), 201),
            "the same recording, rounded another way"
        );
        assert!(!asks_again(Some(262), 262));
    }

    #[test]
    fn a_subtitle_names_the_artist_only_when_it_is_nothing_else() {
        assert_eq!(
            artist(&track("The Weeknd", "Song • Other", "")),
            "The Weeknd"
        );
        assert_eq!(artist(&track("", " The Weeknd ", "")), "The Weeknd");
        assert_eq!(artist(&track("", "Song • The Weeknd", "")), "");
        assert_eq!(artist(&track("", "Ecoficient · 356K views", "")), "");
    }

    #[test]
    fn a_length_for_a_song_not_on_show_is_kept_for_later() {
        let mut state = ShellState::default();
        assert!(!state.measured_length("v", 262.), "nothing is playing");
        assert_eq!(state.lyrics.measured_for("v"), Some(262));
        assert_eq!(state.lyrics.measured_for("w"), None);
        assert!(!state.measured_length("v", 262.), "nothing changed");
    }
}
