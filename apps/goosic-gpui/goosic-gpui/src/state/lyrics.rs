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
}

impl Lyrics {
    pub(super) fn clear(&mut self) {
        // The ticket stays, so an answer on its way is not taken for a later one.
        self.video_id = None;
        self.words = Words::None;
    }
}

fn query(track: &Track) -> LyricsQuery {
    LyricsQuery {
        title: track.title.clone(),
        artist: track.artist.clone(),
        album: track.album.clone(),
        duration_seconds: duration_seconds(&track.duration),
    }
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
        let Some(connection) = &self.connection else {
            return;
        };
        let (ticket, replies) = (self.lyrics.ticket, connection.replies.clone());
        let payload = RequestPayload {
            lyrics: Some(query(&track)),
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
