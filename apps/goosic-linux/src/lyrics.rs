//! The lyrics panel's state, decided without GTK.
//!
//! Lyrics are looked up only while the panel is open, once per track, and an answer that arrives
//! after the track changed is dropped rather than shown against the wrong song. Which line to
//! highlight, and the duration parse the lookup needs, are shared rules from
//! `goosic-shell-support`.

use goosic_protocol::{LyricsDocument, LyricsQuery, ResponseEnvelope};
use goosic_shell_support::catalog::Track;
use goosic_shell_support::lyrics::{active_line_index, duration_seconds};
use goosic_shell_support::TransportError;

const NOTHING_PLAYING: &str = "Nothing playing.";
const NOT_FOUND: &str = "No lyrics were found for this track.";
/// Local timed-lyrics import cap, matching `NativeMacLyricsImport.swift` (2 MB).
pub const MAX_IMPORT_BYTES: usize = 2 * 1024 * 1024;

/// Decodes a session-only local timed-lyrics JSON file (`LyricsDocument` wire format).
pub fn decode_imported_lyrics(bytes: &[u8]) -> Result<LyricsDocument, String> {
    if bytes.is_empty() {
        return Err("That lyrics file is empty.".to_owned());
    }
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err("Choose a lyrics file smaller than 2 MB.".to_owned());
    }
    let document: LyricsDocument = serde_json::from_slice(bytes).map_err(|_| {
        "Couldn't read that lyrics file. Check its format and try again.".to_owned()
    })?;
    if document.lines.is_empty() {
        return Err("That lyrics file has no lines.".to_owned());
    }
    Ok(document)
}

#[derive(Debug)]
pub struct Lyrics {
    pub visible: bool,
    /// The mini player's Lyrics pane is open, so lyrics are wanted even with the side panel shut.
    pub shown_in_mini: bool,
    document: Option<LyricsDocument>,
    /// The track the lyrics were asked for, so one track is not asked about twice.
    video_id: Option<String>,
    in_flight: bool,
    /// The length, in whole seconds, the last lookup for this track asked with.
    asked_length: Option<u32>,
    /// The lookup in flight is a second one, made once the real length was known.
    rechecking: bool,
    /// The lyrics were imported from a file, so no lookup replaces them.
    imported: bool,
    status: String,
    /// Bumped whenever what the panel draws changes, so the panel redraws only then.
    revision: u64,
}

impl Default for Lyrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Lyrics {
    /// Whether anything on screen shows lyrics: the side panel, the full player or the mini
    /// player's pane.
    pub fn wanted(&self) -> bool {
        self.visible || self.shown_in_mini
    }

    pub fn new() -> Lyrics {
        Lyrics {
            visible: false,
            shown_in_mini: false,
            document: None,
            video_id: None,
            in_flight: false,
            asked_length: None,
            rechecking: false,
            imported: false,
            status: NOTHING_PLAYING.to_owned(),
            revision: 0,
        }
    }

    pub fn document(&self) -> Option<&LyricsDocument> {
        self.document.as_ref()
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Forgets what was loaded, because another track is starting.
    pub fn track_changed(&mut self) {
        self.video_id = None;
        self.asked_length = None;
        self.imported = false;
        self.set(None, NOTHING_PLAYING);
    }

    /// Installs session-only imported lyrics for `video_id`, without altering playback authority.
    pub fn install_imported(&mut self, video_id: &str, mut document: LyricsDocument, label: &str) {
        self.in_flight = false;
        self.imported = true;
        self.video_id = Some(video_id.to_owned());
        if document.source.trim().is_empty() {
            document.source = label.to_owned();
        }
        let status = if document.synced {
            format!("Imported timed lyrics from {label} (this session only).")
        } else {
            format!("Imported lyrics from {label} (this session only).")
        };
        self.set(Some(document), &status);
    }

    /// A second lookup once the recording's real length is known, when it differs from the length
    /// the first one asked with. YouTube Music may play another cut than the catalog row lists, and
    /// lyrics timed to another length run seconds off, so the Mac and Windows apps look up by the
    /// length that plays. What is on screen stays until the answer comes.
    pub fn length_known(
        &mut self,
        track: &Track,
        played_seconds: Option<f64>,
    ) -> Option<(String, LyricsQuery)> {
        if !self.wanted()
            || self.in_flight
            || self.imported
            || self.video_id.as_deref() != Some(track.video_id.as_str())
        {
            return None;
        }
        let length = played_length(played_seconds)?;
        if self.asked_length == Some(length) {
            return None;
        }
        self.in_flight = true;
        self.rechecking = true;
        Some((track.video_id.clone(), self.query(track, Some(length))))
    }

    fn query(&mut self, track: &Track, length: Option<u32>) -> LyricsQuery {
        self.asked_length = length;
        LyricsQuery {
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration_seconds: length,
        }
    }

    /// The lookup `current` needs, marked as in flight — or `None` when the panel is closed, the
    /// lyrics are already loaded for it, or an earlier lookup has not answered yet. The length the
    /// player reports wins over the catalog's, which may describe another cut.
    pub fn begin(
        &mut self,
        current: Option<&Track>,
        played_seconds: Option<f64>,
    ) -> Option<(String, LyricsQuery)> {
        if !self.wanted() {
            return None;
        }
        let Some(track) = current else {
            self.video_id = None;
            self.set(None, NOTHING_PLAYING);
            return None;
        };
        if self.in_flight || self.video_id.as_deref() == Some(track.video_id.as_str()) {
            return None;
        }
        self.in_flight = true;
        self.rechecking = false;
        self.video_id = Some(track.video_id.clone());
        self.set(None, &format!("Looking up lyrics for {}…", track.title));
        let length = played_length(played_seconds).or_else(|| duration_seconds(&track.duration));
        Some((track.video_id.clone(), self.query(track, length)))
    }

    /// Takes the answer to a lookup made for `requested_for`, unless `current` is another track
    /// by now.
    pub fn finish(
        &mut self,
        requested_for: &str,
        current: Option<&str>,
        answer: Result<ResponseEnvelope, TransportError>,
    ) {
        self.in_flight = false;
        let rechecking = std::mem::take(&mut self.rechecking);
        if current != Some(requested_for) || self.imported {
            return;
        }
        // A second look that finds nothing keeps what the first one found.
        let empty = match &answer {
            Ok(response) => response
                .payload
                .as_ref()
                .and_then(|payload| payload.lyrics.as_ref())
                .is_none_or(|document| document.lines.is_empty()),
            Err(_) => true,
        };
        if rechecking && empty && self.document.is_some() {
            return;
        }
        match answer {
            Ok(response) => {
                let document = response
                    .payload
                    .and_then(|payload| payload.lyrics)
                    .filter(|document| !document.lines.is_empty());
                match document {
                    Some(document) => {
                        let status = if document.synced {
                            format!("Synced lyrics from {}.", document.source)
                        } else {
                            format!(
                                "Lyrics from {}; this version is not synced.",
                                document.source
                            )
                        };
                        self.set(Some(document), &status);
                    }
                    None => self.set(None, NOT_FOUND),
                }
            }
            Err(error) => {
                let (code, message) = error.describe();
                if code == "lyricsNotFound" {
                    self.set(None, NOT_FOUND);
                } else {
                    self.set(
                        None,
                        &crate::diagnostics::failure("Couldn't load lyrics", &message),
                    );
                }
            }
        }
    }

    /// The line to highlight at `position_seconds`, if any.
    pub fn active_line(&self, position_seconds: f64) -> Option<usize> {
        let document = self.document.as_ref()?;
        active_line_index(
            &document.lines,
            document.synced,
            (position_seconds * 1000.0) as i64,
        )
    }

    fn set(&mut self, document: Option<LyricsDocument>, status: &str) {
        self.document = document;
        self.status = status.to_owned();
        self.revision += 1;
    }
}

/// A length the player reported, in whole seconds, or `None` when it is unknown.
pub fn played_length(seconds: Option<f64>) -> Option<u32> {
    seconds
        .filter(|seconds| seconds.is_finite() && *seconds > 0.0 && *seconds < 86_400.0)
        .map(|seconds| seconds.round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_protocol::{LyricsLine, ResponsePayload};

    fn track(video_id: &str) -> Track {
        Track {
            id: video_id.into(),
            title: format!("Song {video_id}"),
            subtitle: String::new(),
            artist: "Artist".into(),
            artist_id: None,
            album: "Album".into(),
            album_id: None,
            duration: "3:42".into(),
            video_id: video_id.into(),
            explicit: false,
            thumbnail: None,
        }
    }

    fn found(synced: bool, lines: usize) -> Result<ResponseEnvelope, TransportError> {
        let lines = (0..lines)
            .map(|index| LyricsLine {
                words: Vec::new(),
                end_ms: None,
                at_ms: if synced { index as i64 * 5_000 } else { -1 },
                text: format!("line {index}"),
            })
            .collect();
        Ok(ResponseEnvelope::success(
            "r",
            ResponsePayload {
                lyrics: Some(LyricsDocument {
                    source: "LRCLIB".into(),
                    synced,
                    lines,
                    truncated: false,
                }),
                ..Default::default()
            },
        ))
    }

    fn open() -> Lyrics {
        Lyrics {
            visible: true,
            ..Lyrics::new()
        }
    }

    #[test]
    fn a_closed_panel_asks_for_nothing() {
        let mut lyrics = Lyrics::new();
        assert!(lyrics.begin(Some(&track("a")), None).is_none());
    }

    #[test]
    fn each_track_is_asked_about_once_with_its_length_in_seconds() {
        let mut lyrics = open();
        let (requested, query) = lyrics
            .begin(Some(&track("a")), None)
            .expect("a first lookup");
        assert_eq!(requested, "a");
        assert_eq!(query.duration_seconds, Some(222));
        assert_eq!(query.artist, "Artist");
        assert!(
            lyrics.begin(Some(&track("a")), None).is_none(),
            "already in flight"
        );
        lyrics.finish("a", Some("a"), found(true, 3));
        assert!(
            lyrics.begin(Some(&track("a")), None).is_none(),
            "already loaded"
        );
        assert_eq!(lyrics.status(), "Synced lyrics from LRCLIB.");
    }

    #[test]
    fn an_answer_for_a_track_that_is_no_longer_playing_is_dropped() {
        let mut lyrics = open();
        lyrics.begin(Some(&track("a")), None);
        lyrics.track_changed();
        lyrics.finish("a", Some("b"), found(true, 3));
        assert!(lyrics.document().is_none());
        assert!(
            lyrics.begin(Some(&track("b")), None).is_some(),
            "the new track is looked up once the old answer is out of the way"
        );
    }

    #[test]
    fn missing_lyrics_are_said_plainly() {
        let mut lyrics = open();
        lyrics.begin(Some(&track("a")), None);
        lyrics.finish("a", Some("a"), found(true, 0));
        assert_eq!(lyrics.status(), NOT_FOUND);

        let mut lyrics = open();
        lyrics.begin(Some(&track("a")), None);
        lyrics.finish(
            "a",
            Some("a"),
            Err(TransportError::Remote {
                code: "lyricsNotFound".into(),
                message: "none".into(),
            }),
        );
        assert_eq!(lyrics.status(), NOT_FOUND);
    }

    #[test]
    fn only_synced_lyrics_highlight_and_they_follow_the_position() {
        let mut lyrics = open();
        lyrics.begin(Some(&track("a")), None);
        lyrics.finish("a", Some("a"), found(true, 3));
        assert_eq!(lyrics.active_line(6.0), Some(1));
        assert_eq!(lyrics.active_line(11.0), Some(2));

        let mut plain = open();
        plain.begin(Some(&track("a")), None);
        plain.finish("a", Some("a"), found(false, 3));
        assert_eq!(plain.active_line(6.0), None);
        assert_eq!(
            plain.status(),
            "Lyrics from LRCLIB; this version is not synced."
        );
    }

    #[test]
    fn stopping_clears_the_panel() {
        let mut lyrics = open();
        lyrics.begin(Some(&track("a")), None);
        lyrics.finish("a", Some("a"), found(true, 3));
        let before = lyrics.revision();
        assert!(lyrics.begin(None, None).is_none());
        assert!(lyrics.document().is_none());
        assert_eq!(lyrics.status(), NOTHING_PLAYING);
        assert!(lyrics.revision() > before, "the panel is told to redraw");
    }

    #[test]
    fn imported_lyrics_validate_bounds_and_clear_on_track_change() {
        assert!(decode_imported_lyrics(b"").is_err());
        assert!(decode_imported_lyrics(&vec![b' '; MAX_IMPORT_BYTES + 1]).is_err());
        assert!(decode_imported_lyrics(b"{not json").is_err());
        let empty = br#"{"source":"local","synced":true,"lines":[],"truncated":false}"#;
        assert!(decode_imported_lyrics(empty).is_err());

        let valid = br#"{
            "source":"local",
            "synced":true,
            "lines":[
                {"atMs":1000,"endMs":3000,"text":"hello world","words":[
                    {"atMs":1000,"endMs":1800,"text":"hello "},
                    {"atMs":1800,"endMs":3000,"text":"world"}
                ]}
            ],
            "truncated":false
        }"#;
        let doc = decode_imported_lyrics(valid).expect("valid lyrics");
        let mut lyrics = open();
        lyrics.install_imported("a", doc, "song.json");
        assert!(lyrics.document().is_some());
        assert_eq!(lyrics.active_line(1.5), Some(0));
        assert!(lyrics.status().contains("song.json"));
        lyrics.track_changed();
        assert!(lyrics.document().is_none());
    }

    #[test]
    fn the_playing_length_wins_and_a_new_length_looks_again() {
        let mut lyrics = open();
        let (_, query) = lyrics
            .begin(Some(&track("a")), Some(251.6))
            .expect("a first lookup");
        assert_eq!(
            query.duration_seconds,
            Some(252),
            "the player's length, not 3:42"
        );

        let mut lyrics = open();
        lyrics.begin(Some(&track("a")), None);
        assert!(
            lyrics.length_known(&track("a"), Some(251.0)).is_none(),
            "nothing is asked twice at once"
        );
        lyrics.finish("a", Some("a"), found(false, 3));
        assert!(
            lyrics.length_known(&track("a"), Some(222.2)).is_none(),
            "the same length"
        );
        assert!(
            lyrics.length_known(&track("a"), None).is_none(),
            "no length yet"
        );
        let (_, query) = lyrics
            .length_known(&track("a"), Some(251.0))
            .expect("a second look at the real length");
        assert_eq!(query.duration_seconds, Some(251));
        assert!(
            lyrics.document().is_some(),
            "the first lyrics stay while it looks"
        );
        lyrics.finish("a", Some("a"), found(true, 0));
        assert!(
            lyrics.document().is_some(),
            "a second look that finds nothing keeps the first"
        );
        assert!(
            lyrics.length_known(&track("a"), Some(251.0)).is_none(),
            "asked once"
        );
        lyrics.length_known(&track("a"), Some(260.0));
        lyrics.finish("a", Some("a"), found(true, 4));
        assert_eq!(lyrics.status(), "Synced lyrics from LRCLIB.");
        assert!(
            lyrics.length_known(&track("b"), Some(100.0)).is_none(),
            "another track"
        );
    }

    #[test]
    fn imported_lyrics_are_never_looked_up_again() {
        let mut lyrics = open();
        let document = match found(true, 2) {
            Ok(response) => response.payload.unwrap().lyrics.unwrap(),
            Err(_) => unreachable!(),
        };
        lyrics.install_imported("a", document, "song.lrc");
        assert!(lyrics.length_known(&track("a"), Some(300.0)).is_none());
    }
}
