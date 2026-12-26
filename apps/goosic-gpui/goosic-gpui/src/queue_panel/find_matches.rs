//! A local cursor over queue entries, not a new queue and never a playback command.
#[derive(Default)]
pub(super) struct Matches {
    query: String,
    revision: Option<u64>,
    rows: Vec<(usize, u64)>,
    selected: usize,
}

impl Matches {
    /// Rebuild the index only for a new query or queue revision, not on playback ticks.
    pub(super) fn refresh<'a>(
        &mut self,
        query: &str,
        revision: u64,
        rows: impl Iterator<Item = (usize, u64, &'a str, &'a str)>,
    ) -> bool {
        if self.query == query && self.revision == Some(revision) {
            return false;
        }
        let previous = if self.query == query {
            self.current()
        } else {
            None
        };
        self.query = query.to_owned();
        self.revision = Some(revision);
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
        true
    }

    pub(super) fn current(&self) -> Option<(usize, u64)> {
        self.rows.get(self.selected).copied()
    }

    pub(super) fn count(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn step(&mut self, forward: bool) {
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

    pub(super) fn status(&self) -> String {
        if self.query.trim().is_empty() {
            "Find a song by title or artist".to_string()
        } else if self.rows.is_empty() {
            "No matches".to_string()
        } else if self.rows.len() == 1 {
            "1 match".to_string()
        } else {
            format!("{} of {} matches", self.selected + 1, self.rows.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_across_title_and_artist_without_fabricating_a_cross_boundary_match() {
        let mut found = Matches::default();
        let rows = [
            (2, 41, "Ámbar", "Cloud Archive"),
            (5, 17, "Cloud Visit", "Ámbar"),
            (6, 81, "Ámbar", "Stone"),
        ];
        found.refresh(" clOuD   ÁMB ", 2, rows.into_iter());
        assert_eq!((found.count(), found.current()), (2, Some((2, 41))));
        found.step(false);
        assert_eq!(found.current(), Some((5, 17)));
        found.step(true);
        assert_eq!(found.current(), Some((2, 41)));
        found.refresh("rcloud", 2, rows.into_iter());
        assert_eq!(found.status(), "No matches");
        found.refresh("  ", 2, rows.into_iter());
        assert_eq!(found.current(), None);
        assert_eq!(found.status(), "Find a song by title or artist");
    }

    #[test]
    fn duplicate_titles_have_stable_entries_even_after_a_reorder_or_removal() {
        let mut found = Matches::default();
        found.refresh("a", 1, [(1, 55, "A", ""), (3, 17, "A", "")].into_iter());
        found.step(true);
        found.refresh("a", 2, [(0, 17, "A", ""), (4, 55, "A", "")].into_iter());
        assert_eq!(found.current(), Some((0, 17)));
        found.refresh("a", 3, [(4, 55, "A", "")].into_iter());
        assert_eq!(found.current(), Some((4, 55)));
        assert_eq!(found.status(), "1 match");
        found.refresh("z", 3, [(4, 55, "A", "")].into_iter());
        found.step(false);
        assert_eq!(found.current(), None);
    }

    #[test]
    fn the_periodic_player_refresh_does_not_rescan_the_queue() {
        let mut found = Matches::default();
        found.refresh("a", 9, [(1, 11, "A", "")].into_iter());
        assert!(!found.refresh("a", 9, std::iter::from_fn(|| panic!("unnecessary scan"))));
        assert_eq!(found.current(), Some((1, 11)));
    }
}
