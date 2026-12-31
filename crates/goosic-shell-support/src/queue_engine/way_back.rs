//! The way back to the queues that others replaced.
//!
//! Playing one song from a search or a shelf replaces everything the listener had lined up. A
//! replaced queue is kept, whole, so that trying a song costs nothing, however briefly it played.
//! Going back to one keeps the one that was playing in its turn.
use super::*;

/// How many queues are kept.
pub const QUEUES_KEPT: usize = 20;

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
}

impl WayBack {
    pub fn entry_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.entries.iter().map(|entry| entry.id)
    }

    /// The entry the listener was on.
    pub fn current_entry_id(&self) -> u64 {
        self.entries[self.current].id
    }

    pub fn source_key(&self) -> Option<&str> {
        self.source_key.as_deref()
    }

    pub fn is_shuffled(&self) -> bool {
        self.shuffle
    }

    pub fn is_cleared_on_purpose(&self) -> bool {
        self.cleared_on_purpose
    }

    pub fn source_title(&self) -> Option<&str> {
        self.source_title.as_deref()
    }

    /// Whether it was playing that same list: an album, a playlist.
    fn is_list(&self, key: Option<&str>) -> bool {
        key.is_some() && self.source_key.as_deref() == key
    }

    /// Whether both came from one choice: the same list, or the radio of the same song.
    fn came_from_where(&self, other: &WayBack) -> bool {
        let radio_of = |way: &WayBack| {
            let named = way.source_key.is_none() && way.source_title.is_some();
            named.then(|| way.entries[0].track.video_id.clone())
        };
        self.is_list(other.source_key())
            || (radio_of(self).is_some() && radio_of(self) == radio_of(other))
    }
}

/// The queues that others replaced, the last one first, each with what the shell keeps of it.
#[derive(Debug)]
pub struct QueuesLeft<T> {
    kept: Vec<(WayBack, T)>,
}

impl<T> Default for QueuesLeft<T> {
    fn default() -> Self {
        Self { kept: Vec::new() }
    }
}

impl<T> QueuesLeft<T> {
    pub fn iter(&self) -> impl Iterator<Item = (&WayBack, &T)> {
        self.kept.iter().map(|(way, with)| (way, with))
    }

    /// The one left last.
    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.kept.first_mut().map(|(_, with)| with)
    }

    /// Keeps `way` once `queue` has handled what was to replace it. Nothing is kept when that was
    /// refused. A list that plays again is in reach already, and one choice is listed once, so an
    /// older place in either is let go.
    pub fn keep(&mut self, way: WayBack, with: T, queue: &QueueEngine) {
        if queue.play_sequence <= way.since {
            return;
        }
        self.kept.retain(|(kept, _)| {
            !kept.is_list(queue.source_key.as_deref()) && !kept.came_from_where(&way)
        });
        self.kept.insert(0, (way, with));
        self.kept.truncate(QUEUES_KEPT);
    }

    /// Puts one from an earlier run back, after those that are there.
    pub fn restore(&mut self, way: WayBack, with: T) {
        if self.kept.len() < QUEUES_KEPT {
            self.kept.push((way, with));
        }
    }

    pub fn take(&mut self, place: usize) -> Option<(WayBack, T)> {
        (place < self.kept.len()).then(|| self.kept.remove(place))
    }

    /// Puts back what a Clear took, after what was left since. What the listener has again is not
    /// listed twice.
    pub fn put_back(&mut self, cleared: QueuesLeft<T>, queue: &QueueEngine) {
        for (way, with) in cleared.kept {
            let again = way.is_list(queue.source_key.as_deref())
                || self.kept.iter().any(|(kept, _)| kept.came_from_where(&way));
            if !again {
                self.restore(way, with);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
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
        self.way_back()
    }

    /// The queue as it is, for another to take its place. Nothing when no song of it is on.
    pub fn way_back(&self) -> Option<WayBack> {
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
        })
    }

    /// A queue left in an earlier run, with ids for its rows. Nothing when none of them can play. Its
    /// station is not kept, as a restored queue's is not: more like it is asked for when it runs out.
    pub fn way_back_to(
        &mut self,
        tracks: Vec<QueueTrack>,
        current: usize,
        source: (Option<String>, Option<String>),
        shuffle: bool,
        cleared_on_purpose: bool,
    ) -> Option<(WayBack, Vec<Added>)> {
        let (entries, added, current) = self.admit(tracks, current)?;
        let upcoming = entries[current + 1..].iter().map(|entry| entry.id);
        let way = WayBack {
            current,
            unshuffled: shuffle.then(|| upcoming.collect()),
            placed: HashSet::new(),
            source_title: source.0.filter(|title| !title.is_empty()),
            source_key: source.1,
            shuffle,
            station: None,
            cleared_on_purpose,
            since: self.play_sequence,
            entries,
        };
        Some((way, added))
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

    /// Handles `command` and keeps what it replaced.
    fn leave(
        left: &mut QueuesLeft<&'static str>,
        queue: &mut QueueEngine,
        name: &'static str,
        command: Command,
    ) {
        let way = queue.way_back_from(&command).expect("a queue to leave");
        queue.handle(command);
        left.keep(way, name, queue);
    }

    fn names(left: &QueuesLeft<&'static str>) -> Vec<&'static str> {
        left.iter().map(|(_, name)| *name).collect()
    }

    #[test]
    fn every_queue_left_is_kept_and_the_newest_is_first() {
        let (mut queue, mut left) = (QueueEngine::with_seed(3), QueuesLeft::default());
        let songs = [
            "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q",
            "r", "s", "t", "u", "v",
        ];
        queue.handle(radio("a"));
        for pair in songs.windows(2) {
            leave(&mut left, &mut queue, pair[0], radio(pair[1]));
        }
        let newest: Vec<_> = songs[..21].iter().rev().copied().collect();
        assert_eq!(names(&left), newest[..QUEUES_KEPT]);
        // However long the next one plays, they stay.
        for _ in 0..5 {
            queue.handle(Command::Next);
        }
        assert_eq!(names(&left).len(), QUEUES_KEPT);
    }

    #[test]
    fn the_radio_of_one_song_is_listed_once() {
        let (mut queue, mut left) = (QueueEngine::with_seed(3), QueuesLeft::default());
        queue.handle(radio("a"));
        for (name, next) in [("a", "b"), ("b", "a"), ("a again", "c")] {
            leave(&mut left, &mut queue, name, radio(next));
        }
        assert_eq!(names(&left), ["a again", "b"]);
    }

    #[test]
    fn what_a_clear_took_comes_back_after_what_was_left_since() {
        let (mut queue, mut left) = (QueueEngine::with_seed(3), QueuesLeft::default());
        queue.handle(album(false));
        for (name, next) in [("album", "a"), ("a", "b"), ("b", "c"), ("c", "d")] {
            leave(&mut left, &mut queue, name, radio(next));
        }
        let cleared = std::mem::take(&mut left);
        leave(&mut left, &mut queue, "d", radio("b"));
        leave(&mut left, &mut queue, "b again", album(false));
        left.put_back(cleared, &queue);
        // The album plays, and the radio of "b" was left again.
        assert_eq!(names(&left), ["b again", "d", "c", "a"]);
    }

    #[test]
    fn a_queue_from_an_earlier_run_can_be_returned_to() {
        for shuffle in [false, true] {
            let mut queue = QueueEngine::with_seed(3);
            queue.handle(radio("z"));
            let tracks = ["a", "", "b", "c"].map(song).into();
            let source = (Some("An album".into()), Some("album:x".into()));
            let (way, added) = queue
                .way_back_to(tracks, 2, source, shuffle, false)
                .unwrap();
            let inputs: Vec<_> = added.iter().map(|added| added.input).collect();
            assert_eq!(inputs, [0, 2, 3], "a row with no song is left out");
            assert_eq!(way.current_entry_id(), added[1].entry);
            let after = queue.go_back(way).snapshot;
            assert_eq!((after.entries.len(), after.current), (3, Some(1)));
            assert_eq!(after.shuffle, shuffle);
            assert_eq!(after.source_key.as_deref(), Some("album:x"));
            assert!(queue
                .way_back_to(vec![song("")], 0, (None, None), false, false)
                .is_none());
        }
    }

    #[test]
    fn a_list_is_kept_once_and_not_while_it_plays() {
        let (mut queue, mut left) = (QueueEngine::with_seed(3), QueuesLeft::default());
        queue.handle(album(false));
        leave(&mut left, &mut queue, "album", radio("a"));
        leave(&mut left, &mut queue, "a", album(false));
        assert_eq!(names(&left), ["a"], "it plays again");
        leave(&mut left, &mut queue, "album", radio("b"));
        assert_eq!(names(&left), ["album", "a"]);
    }

    #[test]
    fn going_back_leaves_a_way_to_what_was_playing() {
        let (mut queue, mut left) = (QueueEngine::with_seed(3), QueuesLeft::default());
        queue.handle(album(false));
        leave(&mut left, &mut queue, "album", radio("a"));
        let before = queue.snapshot().entries;
        let was = queue.way_back().unwrap();
        let (way, _) = left.take(0).unwrap();
        queue.go_back(way);
        left.keep(was, "a", &queue);
        assert_eq!(names(&left), ["a"]);
        let (way, _) = left.take(0).unwrap();
        queue.go_back(way);
        assert_eq!(queue.snapshot().entries, before);
        assert!(left.is_empty() && left.take(0).is_none());
    }

    #[test]
    fn a_refused_choice_leaves_them_as_they_were() {
        let (mut queue, mut left) = (QueueEngine::with_seed(3), QueuesLeft::default());
        queue.handle(radio("a"));
        leave(&mut left, &mut queue, "a", radio("b"));
        let mut gone = song("gone");
        gone.unavailable = true;
        let refused = Command::StartRadio { track: gone };
        let way = queue.way_back_from(&refused).unwrap();
        queue.handle(refused);
        left.keep(way, "b", &queue);
        assert_eq!(names(&left), ["a"]);
    }

    #[test]
    fn moving_within_the_list_or_replacing_nothing_leaves_no_way_back() {
        let mut queue = QueueEngine::with_seed(3);
        assert!(queue.way_back_from(&radio("a")).is_none(), "no queue yet");
        queue.handle(album(false));
        assert!(queue.way_back_from(&album(true)).is_none(), "the same list");
        assert!(queue.way_back_from(&Command::Next).is_none());
    }
}
