//! The way back to a queue that another one replaced.
//!
//! Playing one song from a search or a shelf replaces everything the listener had lined up. The
//! replaced queue waits here for a while, whole, so that trying a song costs nothing. It waits only
//! until the new queue has become what they are listening to.
use super::*;

/// How many songs of the new queue may play before the old one is let go.
pub const WAY_BACK_SONGS: u64 = 3;

/// A replaced queue, with its order, its station and the entry the listener was on. Entry ids are
/// never used twice, so the ones in here still name the same rows when it returns.
#[derive(Debug)]
pub struct WayBack {
    entries: Vec<Entry>,
    current: usize,
    unshuffled: Option<Vec<u64>>,
    placed: HashSet<u64>,
    source_title: Option<String>,
    source_key: Option<String>,
    shuffle: bool,
    station: Option<Station>,
    cleared_on_purpose: bool,
    /// How many plays the engine had asked for when the new queue took over.
    since: u64,
    /// The same for a later choice that the queue has not answered yet.
    again: Option<u64>,
}

impl WayBack {
    pub fn entry_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.entries.iter().map(|entry| entry.id)
    }

    /// The entry the listener was on.
    pub fn current_entry_id(&self) -> u64 {
        self.entries[self.current].id
    }

    pub fn source_title(&self) -> Option<&str> {
        self.source_title.as_deref()
    }

    /// The listener is choosing again while this waits, so the count starts over if that plays.
    pub fn wait_from(&mut self, queue: &QueueEngine) {
        self.again = Some(queue.play_sequence);
    }
}

impl QueueEngine {
    /// What `command` is about to replace, taken before it is handled. Nothing when it replaces no
    /// queue, or only moves within the list that is already playing.
    pub fn way_back_from(&self, command: &Command) -> Option<WayBack> {
        match command {
            Command::StartRadio { .. } => {}
            Command::Launch {
                source_key, kind, ..
            } => {
                let same_list = *kind == LaunchKind::Ordered
                    && source_key.is_some()
                    && *source_key == self.source_key;
                if same_list {
                    return None;
                }
            }
            _ => return None,
        }
        Some(WayBack {
            current: self.current.filter(|at| *at < self.entries.len())?,
            entries: self.entries.clone(),
            unshuffled: self.unshuffled.clone(),
            placed: self.placed.clone(),
            source_title: self.source_title.clone(),
            source_key: self.source_key.clone(),
            shuffle: self.shuffle,
            station: self.station.clone(),
            cleared_on_purpose: self.cleared_on_purpose,
            since: self.play_sequence,
            again: None,
        })
    }

    /// Whether `way` still waits: a new queue has started, and has not played for long.
    /// Asked after every command, so a choice that was refused leaves the count as it was.
    pub fn way_back_waits(&self, way: &mut WayBack) -> bool {
        if let Some(again) = way.again.take().filter(|at| self.play_sequence > *at) {
            way.since = again;
        }
        let played = self.play_sequence.saturating_sub(way.since);
        (1..=WAY_BACK_SONGS).contains(&played)
    }

    /// Puts the replaced queue back and asks for the song the listener was on. Songs heard in
    /// between stay heard, so its radio does not offer them again.
    pub fn go_back(&mut self, way: WayBack) -> Outcome {
        let mut out = Output::default();
        let preference_changed = way.shuffle != self.shuffle;
        self.entries = way.entries;
        self.unshuffled = way.unshuffled;
        self.placed = way.placed;
        self.source_title = way.source_title;
        self.source_key = way.source_key;
        self.shuffle = way.shuffle;
        self.cleared_on_purpose = way.cleared_on_purpose;
        self.cleared = None;
        self.pending_radio = None;
        self.station_revision += 1;
        let account = self.radio_account.clone();
        self.station = way.station.map(|station| {
            if station.usable_with(account.as_deref()) {
                station
            } else {
                Station::new(station.seed, account)
            }
        });
        self.revision += 1;
        if preference_changed {
            out.effects.push(self.save_preferences());
        }
        self.point(&mut out, way.current);
        Outcome {
            effects: out.effects,
            added: out.added,
            snapshot: self.snapshot(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str) -> QueueTrack {
        QueueTrack::new(id, id)
    }

    fn album(shuffle: bool) -> Command {
        Command::Launch {
            tracks: ["a", "b", "b", "c", "d"].map(song).into(),
            start: Some(1),
            kind: LaunchKind::Ordered,
            source_title: Some("An album".into()),
            source_key: Some("album:x".into()),
            shuffle: Some(shuffle),
        }
    }

    fn radio(id: &str) -> Command {
        Command::StartRadio { track: song(id) }
    }

    /// Handles `command` and returns what it replaced.
    fn replace(queue: &mut QueueEngine, command: Command) -> WayBack {
        let way = queue.way_back_from(&command).expect("a queue to leave");
        queue.handle(command);
        way
    }

    #[test]
    fn a_replaced_queue_returns_whole_shuffled_or_not() {
        for shuffle in [false, true] {
            let mut queue = QueueEngine::with_seed(3);
            queue.handle(album(shuffle));
            queue.handle(Command::Next);
            let (before, order) = (queue.snapshot(), queue.unshuffled.clone());
            let way = replace(&mut queue, radio("z"));
            assert_eq!(
                way.current_entry_id(),
                before.entries[before.current.unwrap()]
            );
            queue.handle(Command::ToggleShuffle);

            let outcome = queue.go_back(way);
            let after = outcome.snapshot;
            assert_eq!(
                (after.entries.clone(), after.current, after.source_key),
                (before.entries, before.current, before.source_key)
            );
            assert_eq!((after.shuffle, &queue.unshuffled), (shuffle, &order));
            assert!(outcome.effects.contains(&Effect::Play {
                entry: after.entries[after.current.unwrap()]
            }));
        }
    }

    #[test]
    fn a_song_placed_next_keeps_its_place_after_the_queue_returns() {
        let mut queue = QueueEngine::with_seed(3);
        queue.handle(album(false));
        queue.handle(Command::PlayNext { track: song("z") });
        let kept_to = queue.after_placed();
        let next = queue.snapshot().entries[2];
        let way = replace(&mut queue, radio("y"));
        queue.go_back(way);
        assert_eq!(queue.after_placed(), kept_to);
        queue.handle(Command::ToggleShuffle);
        assert_eq!(queue.snapshot().entries[2], next);
    }

    #[test]
    fn a_radio_can_be_left_and_returned_to_with_what_it_had_loaded() {
        let mut queue = QueueEngine::with_seed(3);
        queue.handle(radio("a"));
        let request = queue.pending_radio.as_ref().unwrap().request;
        queue.handle(Command::RadioLoaded {
            request,
            tracks: ["b", "c", "d", "e"].map(song).into(),
            next_cursor: Some("more".into()),
        });
        let before = queue.snapshot();
        let way = replace(&mut queue, album(false));
        let after = queue.go_back(way).snapshot;
        assert_eq!(after.entries, before.entries);
        assert!(after.radio);
        assert_eq!(
            queue.station.as_ref().unwrap().continuation.as_deref(),
            Some("more")
        );
    }

    #[test]
    fn it_waits_for_three_songs_of_the_new_queue() {
        let mut queue = QueueEngine::with_seed(3);
        queue.handle(radio("z"));
        let mut way = replace(&mut queue, album(false));
        assert!(queue.way_back_waits(&mut way));
        queue.handle(Command::Next);
        queue.handle(Command::Next);
        assert!(queue.way_back_waits(&mut way), "the third song");
        way.wait_from(&queue);
        queue.handle(radio("y"));
        assert!(
            queue.way_back_waits(&mut way),
            "another choice counts afresh"
        );
        queue.handle(album(false));
        queue.handle(Command::Next);
        queue.handle(Command::Next);
        assert!(!queue.way_back_waits(&mut way));
    }

    #[test]
    fn a_refused_choice_leaves_it_waiting_as_long_as_before() {
        let mut queue = QueueEngine::with_seed(3);
        queue.handle(radio("z"));
        let mut way = replace(&mut queue, album(false));
        queue.handle(Command::Next);
        assert!(queue.way_back_waits(&mut way));
        let mut gone = song("gone");
        gone.unavailable = true;
        way.wait_from(&queue);
        queue.handle(Command::StartRadio { track: gone });
        assert!(queue.way_back_waits(&mut way), "nothing replaced it");
        queue.handle(Command::Next);
        assert!(queue.way_back_waits(&mut way), "the third song");
        queue.handle(Command::Next);
        assert!(!queue.way_back_waits(&mut way), "the count went on");
    }

    #[test]
    fn moving_within_the_list_or_replacing_nothing_leaves_no_way_back() {
        let mut queue = QueueEngine::with_seed(3);
        assert!(queue.way_back_from(&radio("a")).is_none(), "no queue yet");
        queue.handle(album(false));
        assert!(queue.way_back_from(&album(true)).is_none(), "the same list");
        assert!(queue.way_back_from(&Command::Next).is_none());
        let refused = Command::Launch {
            tracks: Vec::new(),
            start: None,
            kind: LaunchKind::Ordered,
            source_title: None,
            source_key: Some("empty".into()),
            shuffle: None,
        };
        let mut way = replace(&mut queue, refused);
        assert!(!queue.way_back_waits(&mut way), "nothing took its place");
    }
}
