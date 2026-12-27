//! Queue edits preserve the playing entry; an undo snapshot belongs to one revision.
//! Kept to the same cases as the Swift shell's `QueueEditing.swift`.

pub const UNDO_WINDOW_SECONDS: f64 = 10.0;

pub fn retained_count(count: usize, current_index: usize) -> Option<usize> {
    (current_index < count).then(|| current_index + 1)
}

use crate::navigation::RepeatMode;
use crate::queue_engine::Snapshot;

pub fn can_undo(expected_revision: u64, revision: u64, deadline: f64, now: f64) -> bool {
    expected_revision == revision && now.is_finite() && deadline.is_finite() && now < deadline
}

/// A cursor over matching queue occurrences, without any playback or UI state.
#[derive(Default)]
pub struct FindCursor {
    rows: Vec<(usize, u64)>,
    selected: usize,
}

impl FindCursor {
    /// Match all query words across title and artist without creating a synthetic boundary
    /// match. When rebuilding the same search after a queue edit, retain the occurrence
    /// (if still present), otherwise select the next surviving position and wrap as needed.
    pub fn rebuild<'a>(
        &mut self,
        query: &str,
        keep_occurrence: bool,
        rows: impl Iterator<Item = (usize, u64, &'a str, &'a str)>,
    ) {
        let previous = if keep_occurrence {
            self.current()
        } else {
            None
        };
        self.rows.clear();
        let lower = query.to_lowercase();
        let words: Vec<_> = lower.split_whitespace().collect();
        if !words.is_empty() {
            self.rows
                .extend(rows.filter_map(|(index, entry, title, artist)| {
                    let (title, artist) = (title.to_lowercase(), artist.to_lowercase());
                    words
                        .iter()
                        .all(|word| title.contains(word) || artist.contains(word))
                        .then_some((index, entry))
                }));
        }
        // A move keeps the same occurrence of a repeated song selected. A removal
        // picks the next surviving result from its old position, wrapping to the start.
        self.selected = previous
            .and_then(|(index, entry)| {
                self.rows
                    .iter()
                    .position(|&(_, candidate)| candidate == entry)
                    .or_else(|| self.rows.iter().position(|&(later, _)| later >= index))
            })
            .unwrap_or(0);
    }

    pub fn current(&self) -> Option<(usize, u64)> {
        self.rows.get(self.selected).copied()
    }

    pub fn count(&self) -> usize {
        self.rows.len()
    }

    /// One-based selected result, or none when no result exists.
    pub fn ordinal(&self) -> Option<usize> {
        self.current().map(|_| self.selected + 1)
    }

    pub fn step(&mut self, forward: bool) {
        if !self.rows.is_empty() {
            self.selected = if forward {
                (self.selected + 1) % self.rows.len()
            } else if self.selected == 0 {
                self.rows.len() - 1
            } else {
                self.selected - 1
            };
        }
    }
}

/// One upcoming occurrence that may be moved to play next, as the queue stood when the
/// listener was offered the move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayNext {
    pub entry: u64,
    pub playing: u64,
    /// The position it moves to.
    pub next: usize,
    revision: u64,
}

impl PlayNext {
    /// Only a song after the next one can move. Repeat-one and sleep would not play it next,
    /// a station or shuffle keeps its own order, and a detour owns the queue until it ends.
    pub fn capture(queue: &Snapshot, entry: u64, detour_pending: bool) -> Option<Self> {
        if detour_pending
            || queue.shuffle
            || queue.radio
            || queue.radio_loading
            || queue.sleep_at_end
            || queue.repeat == RepeatMode::One
        {
            return None;
        }
        let current = queue.current?;
        let playing = *queue.entries.get(current)?;
        let next = current + 1;
        queue
            .entries
            .get(next..)?
            .iter()
            .skip(1)
            .any(|&id| id == entry)
            .then_some(Self {
                entry,
                playing,
                next,
                revision: queue.revision,
            })
    }

    /// Whether the move still means what it did when it was offered.
    pub fn still_valid(&self, queue: &Snapshot, detour_pending: bool) -> bool {
        Self::capture(queue, self.entry, detour_pending).as_ref() == Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue() -> Snapshot {
        Snapshot {
            entries: vec![10, 11, 12, 13],
            current: Some(1),
            source_title: None,
            source_key: None,
            shuffle: false,
            repeat: RepeatMode::Off,
            autoplay: false,
            sleep_at_end: false,
            radio: false,
            radio_loading: false,
            up_next_count: 2,
            up_next_text: String::new(),
            can_clear: true,
            undo_deadline: None,
            revision: 4,
        }
    }

    #[test]
    fn only_a_song_after_the_next_one_can_move_to_play_next() {
        let offered = PlayNext::capture(&queue(), 13, false).unwrap();
        assert_eq!((offered.playing, offered.next), (11, 2));
        for entry in [10, 11, 12, 99] {
            assert!(
                PlayNext::capture(&queue(), entry, false).is_none(),
                "{entry}"
            );
        }
        assert!(PlayNext::capture(&queue(), 13, true).is_none());
        let blocked: [fn(&mut Snapshot); 6] = [
            |q| q.shuffle = true,
            |q| q.radio = true,
            |q| q.radio_loading = true,
            |q| q.sleep_at_end = true,
            |q| q.repeat = RepeatMode::One,
            |q| q.current = None,
        ];
        for change in blocked {
            let mut changed = queue();
            change(&mut changed);
            assert!(PlayNext::capture(&changed, 13, false).is_none());
        }
    }

    #[test]
    fn a_changed_queue_withdraws_the_offered_move() {
        let offered = PlayNext::capture(&queue(), 13, false).unwrap();
        assert!(offered.still_valid(&queue(), false));
        assert!(!offered.still_valid(&queue(), true));
        let mut changed = queue();
        changed.revision += 1;
        assert!(!offered.still_valid(&changed, false));
        let mut moved_on = queue();
        moved_on.current = Some(0);
        assert!(!offered.still_valid(&moved_on, false));
    }

    #[test]
    fn find_cursor_matches_words_and_preserves_occurrences_without_ui_or_cache() {
        let mut found = FindCursor::default();
        let rows = [
            (2, 41, "Ámbar", "Cloud Archive"),
            (5, 17, "Cloud Visit", "Ámbar"),
            (6, 81, "Ámbar", "Stone"),
        ];
        found.rebuild(" clOuD   ÁMB ", false, rows.into_iter());
        assert_eq!(
            (found.count(), found.current(), found.ordinal()),
            (2, Some((2, 41)), Some(1))
        );
        found.step(false);
        assert_eq!((found.current(), found.ordinal()), (Some((5, 17)), Some(2)));
        found.step(true);
        assert_eq!(found.current(), Some((2, 41)));
        found.rebuild("rcloud", false, rows.into_iter());
        assert_eq!(found.count(), 0);
        found.rebuild("  ", false, rows.into_iter());
        assert_eq!((found.current(), found.ordinal()), (None, None));

        found.rebuild("a", false, [(1, 55, "A", ""), (3, 17, "A", "")].into_iter());
        found.step(true);
        found.rebuild("a", true, [(0, 17, "A", ""), (4, 55, "A", "")].into_iter());
        assert_eq!(found.current(), Some((0, 17)));
        found.rebuild("a", true, [(4, 55, "A", "")].into_iter());
        assert_eq!(found.current(), Some((4, 55)));
        found.rebuild("a", true, [(1, 99, "A", ""), (3, 42, "A", "")].into_iter());
        assert_eq!(found.current(), Some((1, 99)), "wrap after removal");
        found.step(true);
        found.rebuild("A", false, [(0, 42, "A", ""), (1, 99, "A", "")].into_iter());
        assert_eq!(found.current(), Some((0, 42)), "new search resets");
        found.rebuild("z", false, [(4, 55, "A", "")].into_iter());
        found.step(false);
        assert_eq!(found.current(), None);
    }

    #[test]
    fn clearing_keeps_history_and_the_current_entry() {
        assert_eq!(retained_count(4, 1), Some(2));
        assert_eq!(retained_count(4, 3), Some(4));
        assert_eq!(retained_count(0, 0), None);
        assert_eq!(retained_count(4, 4), None);
    }

    #[test]
    fn undo_expires_or_is_invalidated_by_another_revision() {
        assert!(can_undo(7, 7, 20.0, 19.0));
        assert!(!can_undo(7, 8, 20.0, 19.0));
        assert!(!can_undo(7, 7, 20.0, 20.0));
        assert!(!can_undo(7, 7, 20.0, f64::NAN));
        assert!(!can_undo(7, 7, f64::INFINITY, 19.0));
    }
}
