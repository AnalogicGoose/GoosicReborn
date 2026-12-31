//! The words of the song the queue is on, from the service.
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
    /// Switched off for now.
    Off,
}

#[derive(Default)]
pub struct Lyrics {
    /// The song `words` belongs to.
    pub video_id: Option<String>,
    pub words: Words,
    ticket: u64,
    /// A correction can be pending while the first answer remains on screen.
    pending: bool,
    /// The length the page reports for the recording that plays, in whole seconds, and the song
    /// it is for. YouTube Music may play another cut than the catalog row lists, such as a music
    /// video with an intro, and a length off by that intro matches the wrong lyrics.
    measured: Option<(String, u32)>,
    /// The length the service was last asked with for `video_id`. Nothing when no one was asked.
    asked: Option<Option<u32>>,
}

impl Lyrics {
    pub(super) fn clear(&mut self) {
        // The ticket stays, so an answer on its way is not taken for a later one.
        self.video_id = None;
        self.words = Words::None;
        self.pending = false;
        self.asked = None;
    }

    /// Starts a request. A second look for this same recording replaces usable words only when
    /// it finds better ones; another song must start with a clean slate. A look nobody asked for is
    /// `quiet`: that there are no words stands until there are some.
    fn begin(&mut self, track: &Track, quiet: bool) -> (u64, LyricsQuery) {
        let lyrics = query(track, self.measured_for(&track.video_id));
        let stands = match self.words {
            Words::Found(_) => true,
            Words::Missing => quiet,
            _ => false,
        };
        if self.video_id.as_deref() != Some(track.video_id.as_str()) || !stands {
            self.words = Words::Loading;
        }
        self.ticket += 1;
        self.pending = true;
        self.video_id = Some(track.video_id.clone());
        self.asked = Some(lyrics.duration_seconds);
        (self.ticket, lyrics)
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
    /// Whether what is known about lyrics is about another song than the current one. Whoever shows
    /// them asks for them then.
    pub fn lyrics_are_behind(&self) -> bool {
        let current = self.current_track().map(|track| track.video_id.as_str());
        self.lyrics.video_id.as_deref() != current
    }

    /// Whether the current song is known to have none to show. What was found about the song before
    /// it says nothing about this one.
    pub fn has_no_lyrics(&self) -> bool {
        matches!(self.lyrics.words, Words::Missing | Words::Off) && !self.lyrics_are_behind()
    }

    /// Finds the current song's lyrics, once per song. `again` asks after a failure.
    /// ShellViewModel.cs:1259 LoadLyricsAsync
    pub fn load_lyrics(&mut self, again: bool) {
        self.look_for_lyrics(again, false);
    }

    fn look_for_lyrics(&mut self, again: bool, quiet: bool) {
        let Some(track) = self.current_track().cloned() else {
            self.lyrics.clear();
            return;
        };
        if self.switched_off().lyrics {
            // Words already shown, or chosen from a file, stay.
            if !matches!(self.lyrics.words, Words::Found(_))
                || self.lyrics.video_id.as_deref() != Some(track.video_id.as_str())
            {
                self.lyrics.clear();
                self.lyrics.words = Words::Off;
                self.lyrics.video_id = Some(track.video_id.clone());
            }
            return;
        }
        if !again
            && self.lyrics.words != Words::Off
            && self.lyrics.video_id.as_deref() == Some(track.video_id.as_str())
        {
            return;
        }
        let (ticket, lyrics) = self.lyrics.begin(&track, quiet);
        let Some(connection) = &self.connection else {
            self.lyrics.asked = None;
            self.lyrics_answered(ticket, LyricsAnswer::Failed);
            return;
        };
        let replies = connection.replies.clone();
        let payload = RequestPayload {
            lyrics: Some(lyrics),
            ..Default::default()
        };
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
        self.look_for_lyrics(true, true);
        true
    }

    pub(super) fn lyrics_answered(&mut self, ticket: u64, answer: LyricsAnswer) -> bool {
        if ticket != self.lyrics.ticket || !std::mem::take(&mut self.lyrics.pending) {
            return false;
        }
        if self.current_track().map(|track| track.video_id.as_str())
            != self.lyrics.video_id.as_deref()
        {
            // Coming back to that song asks again. Left as they were, its words would be loading for
            // good.
            self.lyrics.clear();
            return false;
        }
        self.lyrics.words = match answer {
            LyricsAnswer::Found(document) => Words::Found(document.into()),
            // No better match: keep the same document and the view's scroll position.
            _ if matches!(self.lyrics.words, Words::Found(_)) => return false,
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
            title: "Fixture song".into(),
            subtitle: subtitle.into(),
            artist: artist.into(),
            artist_id: None,
            album: "Fixture album".into(),
            album_id: None,
            duration: duration.into(),
            video_id: "v".into(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        }
    }

    fn document(line: &str) -> LyricsDocument {
        LyricsDocument {
            source: "Fixture".into(),
            synced: false,
            lines: vec![goosic_protocol::LyricsLine {
                at_ms: -1,
                end_ms: None,
                text: line.into(),
                words: vec![],
            }],
            truncated: false,
        }
    }

    #[test]
    fn switched_off_lyrics_are_not_asked_for_and_come_back_when_switched_on() {
        let mut state = ShellState::default();
        state.play_from_shelf(track("Fixture", "", "3:20"));
        let off = goosic_shell_support::announcements::SwitchedOff {
            lyrics: true,
            ..Default::default()
        };
        assert!(state.switch_off(off));
        assert_eq!(state.lyrics.words, Words::Off);
        state.load_lyrics(true);
        assert_eq!(state.lyrics.words, Words::Off);
        assert!(!state.switch_off(off));
        assert!(state.switch_off(Default::default()));
        // With no service here, the lookup that follows fails; it is asked for again.
        assert_eq!(state.lyrics.words, Words::Failed);
    }

    #[test]
    fn what_one_song_lacks_says_nothing_about_the_next() {
        let song = track("Fixture", "", "3:20");
        let mut state = ShellState::default();
        state.play_from_shelf(song.clone());
        let (ticket, _) = state.lyrics.begin(&song, false);
        assert!(!state.has_no_lyrics());
        assert!(state.lyrics_answered(ticket, LyricsAnswer::Missing));
        assert!(state.has_no_lyrics());
        // The recording has another length. That there are none stands while it is looked for again.
        state.lyrics.measured = Some((song.video_id.clone(), 212));
        let (quiet, _) = state.lyrics.begin(&song, true);
        assert_eq!(state.lyrics.words, Words::Missing);
        assert!(state.lyrics_answered(quiet, LyricsAnswer::Found(document("Found"))));
        let (ticket, _) = state.lyrics.begin(&song, false);
        state.lyrics.words = Words::Missing;

        let other = Track {
            video_id: "other".into(),
            ..song
        };
        state.play_from_shelf(other);
        assert!(state.lyrics_are_behind() && !state.has_no_lyrics());
        // An answer that comes too late leaves nothing behind that would never be asked for.
        state.lyrics.words = Words::Loading;
        assert!(!state.lyrics_answered(ticket, LyricsAnswer::Missing));
        assert_eq!(
            (&state.lyrics.words, &state.lyrics.video_id),
            (&Words::None, &None)
        );
    }

    #[test]
    fn losing_the_service_during_a_length_correction_keeps_the_words() {
        let mut state = ShellState::default();
        state.play_from_shelf(track("Fixture", "", "3:20"));
        let original = Words::Found(document("First result").into());
        state.lyrics.video_id = Some("v".into());
        state.lyrics.words = original.clone();
        state.lyrics.asked = Some(Some(200));

        assert!(state.measured_length("v", 212.0));
        assert_eq!(state.lyrics.words, original);
        assert!(!state.measured_length("v", 212.0));
    }

    #[test]
    fn only_a_successful_correction_replaces_the_visible_document() {
        let song = track("Fixture", "", "3:20");
        let mut state = ShellState::default();
        state.play_from_shelf(song.clone());
        let (first, query) = state.lyrics.begin(&song, false);
        assert_eq!(query.duration_seconds, Some(200));
        assert_eq!(state.lyrics.words, Words::Loading);
        assert!(state.lyrics_answered(first, LyricsAnswer::Found(document("Initial row"))));
        let original = match &state.lyrics.words {
            Words::Found(shared) => shared.clone(),
            _ => panic!("first lookup should have words"),
        };
        state.lyrics.measured = Some((song.video_id.clone(), 212));
        for unsuccessful in [LyricsAnswer::Missing, LyricsAnswer::Failed] {
            let (correction, query) = state.lyrics.begin(&song, false);
            assert_eq!(query.duration_seconds, Some(212));
            assert!(matches!(&state.lyrics.words, Words::Found(doc) if Rc::ptr_eq(doc, &original)));
            assert!(!state.lyrics_answered(first, LyricsAnswer::Missing));
            assert!(!state.lyrics_answered(correction, unsuccessful));
            assert!(matches!(&state.lyrics.words, Words::Found(doc) if Rc::ptr_eq(doc, &original)));
        }
        let (last, _) = state.lyrics.begin(&song, false);
        let replacement = document("Corrected row");
        assert!(state.lyrics_answered(last, LyricsAnswer::Found(replacement.clone())));
        assert_eq!(state.lyrics.words, Words::Found(replacement.into()));
        assert!(!state.lyrics_answered(last, LyricsAnswer::Failed));
    }

    #[test]
    fn a_correction_cannot_replace_another_songs_words() {
        let song = track("Fixture", "", "3:20");
        let mut state = ShellState::default();
        state.play_from_shelf(song.clone());
        let (initial, _) = state.lyrics.begin(&song, false);
        assert!(state.lyrics_answered(initial, LyricsAnswer::Found(document("Initial row"))));
        let (correction, _) = state.lyrics.begin(&song, false);

        let other = Track {
            video_id: "other".into(),
            ..song
        };
        state.play_from_shelf(other.clone());
        let (next, _) = state.lyrics.begin(&other, false);
        assert_eq!(state.lyrics.words, Words::Loading);
        assert!(!state.lyrics_answered(correction, LyricsAnswer::Found(document("Earlier track"))));
        assert!(state.lyrics_answered(next, LyricsAnswer::Missing));
        assert_eq!(state.lyrics.words, Words::Missing);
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
