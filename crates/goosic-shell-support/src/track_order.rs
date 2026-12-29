//! Sorting and finding in a playlist.
//!
//! Both are views over the rows already loaded: nothing here changes a playlist, and Custom order
//! is the playlist's own. The Swift and WinUI shells hold the same rules in `ListRules`, kept to
//! the same cases.

use crate::catalog::Track;
use crate::lyrics::duration_seconds;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TrackOrder {
    #[default]
    Custom,
    Title,
    Artist,
    Album,
    Duration,
}

impl TrackOrder {
    pub const ALL: [TrackOrder; 5] = [
        TrackOrder::Custom,
        TrackOrder::Title,
        TrackOrder::Artist,
        TrackOrder::Album,
        TrackOrder::Duration,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TrackOrder::Custom => "Custom order",
            TrackOrder::Title => "Title",
            TrackOrder::Artist => "Artist",
            TrackOrder::Album => "Album",
            TrackOrder::Duration => "Duration",
        }
    }

    /// The rows matching `typed`, by their place in `tracks`, in this order. Ties keep the
    /// playlist's own order, and a row whose length is unknown goes last.
    pub fn rows(self, tracks: &[Track], typed: &str) -> Vec<usize> {
        let typed = typed.trim().to_lowercase();
        let mut rows: Vec<usize> = if typed.is_empty() {
            (0..tracks.len()).collect()
        } else {
            (0..tracks.len())
                .filter(|row| matches_folded(&tracks[*row], &typed))
                .collect()
        };
        match self {
            TrackOrder::Custom => {}
            TrackOrder::Title => rows.sort_by_cached_key(|row| tracks[*row].title.to_lowercase()),
            TrackOrder::Artist => {
                rows.sort_by_cached_key(|row| artist_line(&tracks[*row]).to_lowercase())
            }
            TrackOrder::Album => rows.sort_by_cached_key(|row| tracks[*row].album.to_lowercase()),
            TrackOrder::Duration => rows.sort_by_cached_key(|row| {
                duration_seconds(&tracks[*row].duration).unwrap_or(u32::MAX)
            }),
        }
        rows
    }
}

fn artist_line(track: &Track) -> &str {
    if track.artist.is_empty() {
        &track.subtitle
    } else {
        &track.artist
    }
}

/// Whether a row matches what was typed in the find box: its title, artist line or album.
pub fn matches(track: &Track, typed: &str) -> bool {
    matches_folded(track, &typed.trim().to_lowercase())
}

fn matches_folded(track: &Track, typed: &str) -> bool {
    typed.is_empty()
        || [&track.title, &track.artist, &track.subtitle, &track.album]
            .iter()
            .any(|text| text.to_lowercase().contains(typed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str, artist: &str, album: &str, duration: &str) -> Track {
        Track {
            id: title.into(),
            title: title.into(),
            subtitle: String::new(),
            artist: artist.into(),
            artist_id: None,
            album: album.into(),
            album_id: None,
            duration: duration.into(),
            video_id: title.into(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        }
    }

    fn list() -> Vec<Track> {
        vec![
            track("banana", "Zed", "One", "3:10"),
            track("Apple", "abe", "Two", ""),
            track("cherry", "Zed", "one", "10:01"),
            track("apple", "Moe", "", "0:59"),
        ]
    }

    #[test]
    fn ties_keep_the_playlists_order_and_unknown_lengths_go_last() {
        let list = list();
        assert_eq!(TrackOrder::Custom.rows(&list, ""), [0, 1, 2, 3]);
        assert_eq!(TrackOrder::Title.rows(&list, ""), [1, 3, 0, 2]);
        assert_eq!(TrackOrder::Artist.rows(&list, ""), [1, 3, 0, 2]);
        assert_eq!(TrackOrder::Album.rows(&list, ""), [3, 0, 2, 1]);
        assert_eq!(TrackOrder::Duration.rows(&list, ""), [3, 0, 2, 1]);
    }

    #[test]
    fn find_looks_in_the_title_the_artist_and_the_album() {
        let list = list();
        assert_eq!(TrackOrder::Custom.rows(&list, " APPLE "), [1, 3]);
        assert_eq!(TrackOrder::Title.rows(&list, "zed"), [0, 2]);
        assert_eq!(TrackOrder::Custom.rows(&list, "two"), [1]);
        assert!(TrackOrder::Custom.rows(&list, "nothing").is_empty());
    }

    #[test]
    fn whole_query_folding_and_blank_rows_preserve_every_order_and_occurrence() {
        let mut list = list();
        list.extend([
            track("ΟΣ", "", "Greek", ""),
            track("οσ", "", "Greek", "3:22"),
            track("İSTANBUL", "", "Cities", "0:57"),
            track("Árbol", "", "Forests", "0:57"),
            track("Árbol", "", "Forests", ""),
        ]);
        list[7].subtitle = "Invitado".into();

        for order in TrackOrder::ALL {
            let sorted = order.rows(&list, "");
            for query in [
                "  ", " ΟΣ ", "οσ", "i\u{307}", "árb", "INVITADO", "no match",
            ] {
                let expected: Vec<_> = sorted
                    .iter()
                    .copied()
                    .filter(|&index| {
                        // The original public predicate folded the whole query for each row.
                        let folded = query.trim().to_lowercase();
                        let row = &list[index];
                        folded.is_empty()
                            || [&row.title, &row.artist, &row.subtitle, &row.album]
                                .iter()
                                .any(|field| field.to_lowercase().contains(&folded))
                    })
                    .collect();
                assert_eq!(order.rows(&list, query), expected);
                for (index, row) in list.iter().enumerate() {
                    assert_eq!(matches(row, query), expected.contains(&index));
                }
            }
        }
    }
}
