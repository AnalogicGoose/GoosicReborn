//! Finding something already on screen: Up Next's Find and Quick Actions. Neither searches
//! the network, changes the queue or asks for playback.

/// The words of a query, case folded. Every one of them has to be found.
fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

/// Whether every word of the query is somewhere in one of the fields. A word never matches
/// across two fields. A query with no words matches everything.
pub fn every_word(query: &str, fields: &[&str]) -> bool {
    let fields: Vec<_> = fields.iter().map(|field| field.to_lowercase()).collect();
    words(query)
        .iter()
        .all(|word| fields.iter().any(|field| field.contains(word.as_str())))
}

/// The queue rows, as `(position, entry)`, whose title and artist hold every word. A blank
/// query finds nothing, and reads no row.
pub fn queue_matches<'a>(
    query: &str,
    rows: impl Iterator<Item = (usize, u64, &'a str, &'a str)>,
) -> Vec<(usize, u64)> {
    let words = words(query);
    if words.is_empty() {
        return Vec::new();
    }
    rows.filter_map(|(position, entry, title, artist)| {
        let (title, artist) = (title.to_lowercase(), artist.to_lowercase());
        words
            .iter()
            .all(|word| title.contains(word.as_str()) || artist.contains(word.as_str()))
            .then_some((position, entry))
    })
    .collect()
}

/// Which result is selected after the queue changed. A move keeps the same occurrence of a
/// repeated song selected. A removal picks the next surviving result from its old position,
/// wrapping to the start.
pub fn reselect(matches: &[(usize, u64)], previous: Option<(usize, u64)>) -> usize {
    previous
        .and_then(|(position, entry)| {
            matches
                .iter()
                .position(|&(_, candidate)| candidate == entry)
                .or_else(|| matches.iter().position(|&(later, _)| later >= position))
        })
        .unwrap_or(0)
}

/// The result before or after the selected one, wrapping at both ends.
pub fn step(selected: usize, count: usize, forward: bool) -> usize {
    match (count, forward) {
        (0, _) => selected,
        (_, true) => (selected + 1) % count,
        (_, false) => selected.checked_sub(1).unwrap_or(count - 1),
    }
}

/// What Up Next's Find says about its results.
pub fn queue_status(query: &str, selected: usize, count: usize) -> String {
    match count {
        _ if query.trim().is_empty() => "Find a song by title or artist".to_string(),
        0 => "No matches".to_string(),
        1 => "1 match".to_string(),
        _ => format!("{} of {count} matches", selected + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: [(usize, u64, &str, &str); 3] = [
        (2, 41, "Ámbar", "Cloud Archive"),
        (5, 17, "Cloud Visit", "Ámbar"),
        (6, 81, "Ámbar", "Stone"),
    ];

    #[test]
    fn every_word_is_found_in_the_title_or_artist_but_not_across_them() {
        let found = |query| queue_matches(query, ROWS.into_iter());
        assert_eq!(found(" clOuD   ÁMB "), [(2, 41), (5, 17)]);
        assert!(found("rcloud").is_empty());
        assert!(queue_matches("  ", std::iter::from_fn(|| panic!("read"))).is_empty());
        assert!(every_word("SLEEP 30", &["Sleep in 30 minutes timer"]));
        assert!(!every_word("sleep 45", &["Sleep in 30 minutes timer"]));
        assert!(every_word("  ", &["anything"]));
        assert!(!every_word("ab", &["a", "b"]));
    }

    #[test]
    fn the_selected_occurrence_survives_a_move_and_a_removal_takes_the_next() {
        let previous = Some((3, 17));
        assert_eq!(reselect(&[(0, 17), (4, 55)], previous), 0);
        assert_eq!(reselect(&[(1, 9), (4, 55)], previous), 1);
        assert_eq!(reselect(&[(1, 9), (2, 55)], previous), 0);
        assert_eq!(reselect(&[(1, 9)], None), 0);
        assert_eq!(reselect(&[], previous), 0);
    }

    #[test]
    fn stepping_wraps_and_the_status_counts_from_one() {
        assert_eq!(step(0, 3, false), 2);
        assert_eq!(step(2, 3, true), 0);
        assert_eq!(step(0, 0, true), 0);
        assert_eq!(queue_status(" ", 0, 0), "Find a song by title or artist");
        assert_eq!(queue_status("z", 0, 0), "No matches");
        assert_eq!(queue_status("a", 0, 1), "1 match");
        assert_eq!(queue_status("a", 1, 3), "2 of 3 matches");
    }
}
