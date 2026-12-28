//! Turning protocol catalog pages into the shapes a screen renders.
//!
//! The decisions here are the ones that would otherwise be made three times and made differently:
//! which row may be played, which only opened, which shown but left inert; how duplicate ids from
//! upstream are kept apart; when a shelf reads better as a track list. None of them depends on a
//! toolkit.

use std::borrow::Cow;
use std::collections::HashSet;

use goosic_protocol::{ArtistHeader, CatalogItem, CatalogItemKind, CatalogPage, ShelfLayout};

use crate::navigation::EntityReference;
use crate::text::trim_spaces;

/// A playable catalog row. Every track carries a real official-player video id; rows that are not
/// directly playable are cards, never tracks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Track {
    pub id: String,
    pub title: String,
    /// The upstream descriptor, e.g. `Song • Artist • Album • 3:42`.
    pub subtitle: String,
    pub artist: String,
    pub artist_id: Option<String>,
    pub album: String,
    pub album_id: Option<String>,
    pub duration: String,
    pub video_id: String,
    pub explicit: bool,
    /// YouTube Music lists the song but has disabled it. Its row says so, and nothing plays it.
    pub unavailable: bool,
    /// A music video, which a shelf draws wide, in its picture's own shape.
    pub is_video: bool,
    pub thumbnail: Option<String>,
}

impl Track {
    /// Builds a track from a catalog row, or `None` when the row is not directly playable.
    pub fn from_catalog(item: &CatalogItem) -> Option<Track> {
        let video_id = item.video_id.as_deref().filter(|id| !id.is_empty())?;
        Some(Track {
            id: video_id.to_owned(),
            title: item.title.clone(),
            subtitle: item.subtitle.clone(),
            artist: item.artist.clone().unwrap_or_default(),
            artist_id: item.artist_id.clone(),
            album: item.album.clone().unwrap_or_default(),
            album_id: item.album_id.clone(),
            duration: item.duration.clone().unwrap_or_default(),
            video_id: video_id.to_owned(),
            explicit: item.explicit,
            unavailable: item.unavailable,
            is_video: item.kind == CatalogItemKind::Video,
            thumbnail: item.thumbnail.clone(),
        })
    }

    /// One line under the title.
    ///
    /// Prefers the artist and album the parser resolved. Otherwise it falls back to the upstream
    /// descriptor with the parts the row already shows elsewhere removed, so a row does not read
    /// "Song • 5:21" next to its own "5:21" column.
    pub fn secondary_text(&self) -> String {
        let known: Vec<&str> = [self.artist.as_str(), self.album.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        if !known.is_empty() {
            return known.join(" · ");
        }
        let redundant = ["Song", "Video", self.duration.as_str()];
        self.subtitle
            .split('•')
            .map(trim_spaces)
            .filter(|part| !part.is_empty() && !redundant.contains(part))
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

/// What activating a card does.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CardAction {
    Show(EntityReference),
    /// Boxed because a track is several times the size of an entity reference, and every card
    /// would otherwise carry that space whether it plays or only opens something.
    Play(Box<Track>),
}

/// One catalog row as a card on a shelf.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Card {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    /// `None` for a row this build does not understand: visible, but inert.
    pub action: Option<CardAction>,
    pub thumbnail: Option<String>,
    /// The colour YouTube Music gives a mood or genre, as sent. See [`category_color`].
    pub color: Option<String>,
}

impl Card {
    pub fn from_catalog(item: &CatalogItem) -> Card {
        let action = match item.kind {
            CatalogItemKind::Song | CatalogItemKind::Video => {
                Track::from_catalog(item).map(|track| CardAction::Play(Box::new(track)))
            }
            CatalogItemKind::Album => {
                Some(CardAction::Show(EntityReference::Album(item.id.clone())))
            }
            CatalogItemKind::Artist => {
                Some(CardAction::Show(EntityReference::Artist(item.id.clone())))
            }
            CatalogItemKind::Playlist => {
                Some(CardAction::Show(EntityReference::Playlist(item.id.clone())))
            }
            CatalogItemKind::Category => {
                Some(CardAction::Show(EntityReference::Category(item.id.clone())))
            }
            // A row this build does not understand stays visible but inert rather than
            // navigating somewhere the shell cannot render.
            CatalogItemKind::Unknown => None,
        };
        Card {
            id: item.id.clone(),
            title: item.title.clone(),
            subtitle: item.subtitle.clone(),
            action,
            thumbnail: item.thumbnail.clone(),
            color: item.color.clone(),
        }
    }

    pub fn track(&self) -> Option<&Track> {
        match &self.action {
            Some(CardAction::Play(track)) => Some(track.as_ref()),
            _ => None,
        }
    }
}

/// A titled row of cards.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Shelf {
    pub id: String,
    pub title: String,
    pub cards: Vec<Card>,
    /// Upstream sent the shelf as rows of songs rather than a row of cards.
    pub is_list: bool,
}

impl Shelf {
    /// The shelf as an ordered track list, when every row in it is playable.
    ///
    /// Search returns songs and albums in the same page shape; songs read far better as rows than
    /// as artwork cards, so the shelf decides its own presentation.
    pub fn track_list(&self) -> Option<Vec<Track>> {
        // A mixed shelf is rendered as cards. Inspect it before cloning (possibly
        // every song except the last), then reserve exactly once for an all-song shelf.
        if self.cards.is_empty() || self.cards.iter().any(|card| card.track().is_none()) {
            return None;
        }
        Some(
            self.cards
                .iter()
                .map(|card| {
                    card.track()
                        .expect("an immutable, preflighted track shelf")
                        .clone()
                })
                .collect(),
        )
    }

    /// Original positions of loaded Library cards matching every word in the title or byline.
    /// A blank query leaves the untouched, virtualized grid in use. No catalog request is made.
    pub fn matching_library_cards(&self, query: &str) -> Option<Vec<usize>> {
        let folded = query.to_lowercase();
        let words: Vec<_> = folded.split_whitespace().collect();
        if words.is_empty() {
            return None;
        }
        Some(
            self.cards
                .iter()
                .enumerate()
                .filter_map(|(index, card)| {
                    let title = card.title.to_lowercase();
                    // Title-only hits never need to allocate a folded subtitle. If
                    // more than one word needs it, fold precisely once for this card.
                    let mut byline = None;
                    words
                        .iter()
                        .all(|&word| {
                            title.contains(word)
                                || byline
                                    .get_or_insert_with(|| card.subtitle.to_lowercase())
                                    .contains(word)
                        })
                        .then_some(index)
                })
                .collect(),
        )
    }

    /// Keeps the first card for each id. A search page can legitimately return the same album
    /// twice, and duplicate ids render unpredictably in every toolkit's list.
    pub fn uniqued(cards: Vec<Card>) -> Vec<Card> {
        let mut seen = HashSet::new();
        cards
            .into_iter()
            .filter(|card| seen.insert(card.id.clone()))
            .collect()
    }
}

/// A catalog page in the shape the screens render.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PageView {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub shelves: Vec<Shelf>,
    pub tracks: Vec<Track>,
    /// The playlist behind "Show all" when `tracks` is only the first few of a longer list.
    pub all_tracks_id: Option<String>,
    /// The service clamped this page to fit one protocol frame. A screen must say so.
    pub truncated: bool,
    /// An artist page's header: its banner or portrait and the facts shown under the name.
    pub artist: Option<ArtistHeader>,
    /// The page's own cover, such as an album's, a playlist's or Liked Music's. See `cover`.
    pub thumbnail: Option<String>,
}

impl PageView {
    pub fn from_wire(page: &CatalogPage) -> PageView {
        let mut seen_shelf_ids = HashSet::new();
        let shelves = page
            .shelves
            .iter()
            .enumerate()
            .map(|(index, shelf)| {
                // Upstream ids are not guaranteed unique within a page, and a list needs them to
                // be, so collisions are disambiguated by position rather than silently merged.
                let id = if seen_shelf_ids.insert(shelf.id.clone()) {
                    shelf.id.clone()
                } else {
                    format!("{}-{index}", shelf.id)
                };
                Shelf {
                    id,
                    title: shelf.title.clone(),
                    cards: Shelf::uniqued(shelf.items.iter().map(Card::from_catalog).collect()),
                    is_list: shelf.layout == ShelfLayout::List,
                }
            })
            .collect();
        PageView {
            id: page.id.clone(),
            title: page.title.clone(),
            subtitle: page.subtitle.clone(),
            shelves,
            tracks: page.tracks.iter().filter_map(Track::from_catalog).collect(),
            all_tracks_id: page.all_tracks_id.clone().filter(|id| !id.is_empty()),
            truncated: page.truncated,
            artist: page.artist.clone(),
            thumbnail: page.thumbnail.clone().filter(|url| !url.is_empty()),
        }
    }

    /// The picture at the top of an album or playlist: the page's own cover, then its first
    /// song's, then its first card's.
    ///
    /// The page's own cover comes first because borrowing a song's made a playlist look like that
    /// song's album, and a screen that dropped it showed the first song's art on every playlist.
    /// The song's is the fallback for a page whose header has no picture. Each shell draws a
    /// placeholder in the same place when this is `None`, so the header never loses its artwork.
    pub fn cover(&self) -> Option<&str> {
        self.thumbnail
            .as_deref()
            .or_else(|| {
                self.tracks
                    .iter()
                    .find_map(|track| track.thumbnail.as_deref())
            })
            .or_else(|| {
                self.shelves
                    .first()
                    .and_then(|shelf| shelf.cards.first())
                    .and_then(|card| card.thumbnail.as_deref())
            })
            .filter(|url| !url.is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.shelves.is_empty() && self.tracks.is_empty()
    }

    /// The page with the next part of it after its own rows, as a screen shows it once loaded.
    ///
    /// A filtered search continues one list: its next rows come back as the shelf already shown,
    /// same id and same title, and belong at the end of it rather than under a second heading.
    /// Both must match, because browse continuations number their shelves from zero again and
    /// can reuse an id for a shelf that is not the same one; such a shelf is kept, under an id
    /// made unique by a suffix. The cursor is not part of the view, so the caller keeps the
    /// continuation's own.
    pub fn appending(&self, continuation: &PageView) -> PageView {
        let mut seen: HashSet<String> = self.shelves.iter().map(|shelf| shelf.id.clone()).collect();
        let mut shelves = self.shelves.clone();
        for shelf in &continuation.shelves {
            if let Some(last) = shelves.last_mut() {
                if last.id == shelf.id && last.title == shelf.title {
                    let cards = std::mem::take(&mut last.cards);
                    let more = shelf.cards.iter().cloned();
                    last.cards = Shelf::uniqued(cards.into_iter().chain(more).collect());
                    continue;
                }
            }
            let mut candidate = shelf.clone();
            let mut suffix = 2;
            while !seen.insert(candidate.id.clone()) {
                candidate.id = format!("{}-{suffix}", shelf.id);
                suffix += 1;
            }
            shelves.push(candidate);
        }
        PageView {
            shelves,
            tracks: self
                .tracks
                .iter()
                .chain(&continuation.tracks)
                .cloned()
                .collect(),
            truncated: self.truncated || continuation.truncated,
            artist: self.artist.clone().or_else(|| continuation.artist.clone()),
            thumbnail: self
                .thumbnail
                .clone()
                .or_else(|| continuation.thumbnail.clone()),
            ..self.clone()
        }
    }

    /// The page's songs as one list. An artist answer can carry its top songs twice, as `tracks`
    /// and again as a list shelf, the latter sometimes in a continuation; that shelf's songs join
    /// the list once, in order, and the shelf itself is not shown. Any other page is unchanged.
    pub fn listed_tracks(&self) -> Cow<'_, [Track]> {
        self.merged_top_songs().0
    }

    /// The page's shelves without a list shelf that repeats its songs. See `listed_tracks`.
    pub fn listed_shelves(&self) -> Cow<'_, [Shelf]> {
        self.merged_top_songs().1
    }

    fn merged_top_songs(&self) -> (Cow<'_, [Track]>, Cow<'_, [Shelf]>) {
        if self.artist.is_none() || self.tracks.is_empty() {
            return (Cow::Borrowed(&self.tracks), Cow::Borrowed(&self.shelves));
        }
        // The next page may repeat the last track of this one, not only repeat it in a
        // shelf. Keep the first entry (and its metadata) for the artist's top-songs list.
        // Playlists are not sets: the early return above preserves their separate entries.
        let mut tracks = self.tracks.clone();
        let mut seen = HashSet::with_capacity(tracks.len());
        tracks.retain(|track| seen.insert(track.video_id.clone()));
        let mut shelves = Vec::new();
        for shelf in &self.shelves {
            // Only a list of songs that shares one with the list is the same list; albums,
            // singles, videos and related artists are left alone.
            match shelf.track_list() {
                Some(rows)
                    if shelf.is_list && rows.iter().any(|row| seen.contains(&row.video_id)) =>
                {
                    for row in rows {
                        if seen.insert(row.video_id.clone()) {
                            tracks.push(row);
                        }
                    }
                }
                _ => shelves.push(shelf.clone()),
            }
        }
        (Cow::Owned(tracks), Cow::Owned(shelves))
    }

    /// Every playable row on the page, in display order, for queueing.
    pub fn playable_tracks(&self) -> Vec<Track> {
        self.listed_tracks()
            .iter()
            .cloned()
            .chain(
                self.listed_shelves()
                    .iter()
                    .flat_map(|shelf| shelf.cards.iter().filter_map(Card::track).cloned()),
            )
            .collect()
    }
}

/// The subtitle for an album, artist, or playlist page.
///
/// Upstream headers often already lead with the kind ("Playlist • 2026"), so prefixing blindly
/// produces "Playlist · Playlist • 2026".
pub fn detail_subtitle(kind_label: &str, page_subtitle: &str) -> String {
    let trimmed = trim_spaces(page_subtitle);
    if trimmed.is_empty() {
        return kind_label.to_owned();
    }
    if trimmed
        .to_lowercase()
        .starts_with(&kind_label.to_lowercase())
    {
        return trimmed.to_owned();
    }
    format!("{kind_label} · {trimmed}")
}

/// A category's `#RRGGBB` as red, green and blue, or `None` for anything else.
pub fn category_color(hex: &str) -> Option<[u8; 3]> {
    let digits = hex.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// The lines under an album's or a playlist's title: who made it, then the facts about it.
///
/// The Swift shell's `CollectionHeaderLines`, held to its cases.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CollectionLines {
    pub byline: Option<String>,
    pub facts: Vec<String>,
}

impl CollectionLines {
    /// Splits an upstream subtitle such as `Album • Metro Boomin • 2023`. The kind is left out,
    /// because the page says it already, and a part that starts with a digit is a fact.
    pub fn new(subtitle: &str, kind: &str) -> Self {
        const KINDS: [&str; 8] = [
            "album",
            "single",
            "ep",
            "playlist",
            "auto playlist",
            "liked music",
            "song",
            "video",
        ];
        let parts: Vec<String> = subtitle
            .split(['•', '·'])
            .map(trim_spaces)
            .filter(|part| {
                let lower = part.to_lowercase();
                !part.is_empty() && !KINDS.contains(&lower.as_str()) && lower != kind.to_lowercase()
            })
            .map(str::to_owned)
            .collect();
        let is_fact = |part: &String| part.chars().next().is_some_and(char::is_numeric);
        let byline = parts.iter().find(|part| !is_fact(part)).cloned();
        let facts = parts
            .into_iter()
            .filter(|part| Some(part) != byline.as_ref())
            .collect();
        Self { byline, facts }
    }
}

/// How long a list of songs is, such as `41 min` or `1 hr 12 min`, or `None` when no row says.
pub fn total_length(tracks: &[Track]) -> Option<String> {
    let seconds: u64 = tracks
        .iter()
        .filter_map(|track| crate::lyrics::duration_seconds(&track.duration))
        .map(u64::from)
        .sum();
    let minutes = seconds / 60;
    match (seconds, minutes) {
        (0, _) => None,
        (_, 60..) => Some(format!("{} hr {} min", minutes / 60, minutes % 60)),
        _ => Some(format!("{minutes} min")),
    }
}

/// A service failure in words a person can act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureText {
    pub title: String,
    pub detail: String,
}

/// Turns a service error code into something worth showing a person.
pub fn failure_text(code: &str, message: &str, subject: &str) -> FailureText {
    let (title, detail) = match code {
        "catalogEmpty" => ("No results", format!("{subject} returned nothing to show.")),
        "catalogUnavailable" => (
            "Catalog unreachable",
            "Could not reach YouTube Music. Check your connection and try again.".to_owned(),
        ),
        "catalogUpstreamError" => ("Catalog rejected the request", message.to_owned()),
        "catalogDecodeError" => (
            "Unreadable catalog response",
            "YouTube Music answered in a shape this build does not understand.".to_owned(),
        ),
        "offline" => ("Service not connected", message.to_owned()),
        _ => ("Could not load", message.to_owned()),
    };
    FailureText {
        title: title.to_owned(),
        detail,
    }
}

/// A stable alphabetical view of loaded cards, expressed as original shelf positions.
/// Blank titles go after named cards. Fold case and trim for comparison only: never
/// change a card's text, identity or position in the canonical catalog.
pub fn library_title_order(titles: &[impl AsRef<str>]) -> Vec<usize> {
    let mut positions: Vec<_> = (0..titles.len()).collect();
    positions.sort_by_cached_key(|&i| {
        let name = titles[i].as_ref().trim();
        (name.is_empty(), name.to_lowercase())
    });
    positions
}

/// Find produces increasing original positions. Intersect without re-sorting or changing
/// card identities; an unfiltered title view borrows the cached positions directly.
pub fn visible_library_cards(
    sorted: Option<&[usize]>,
    matches: Option<Vec<usize>>,
) -> Option<Cow<'_, [usize]>> {
    match (sorted, matches) {
        (None, matches) => matches.map(Cow::Owned),
        (Some(sorted), None) => Some(Cow::Borrowed(sorted)),
        (Some(sorted), Some(matches)) => {
            let mut keep = vec![false; sorted.len()];
            for i in matches {
                keep[i] = true;
            }
            Some(Cow::Owned(
                sorted.iter().copied().filter(|&i| keep[i]).collect(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_protocol::CatalogShelf;

    fn item(kind: CatalogItemKind, id: &str, title: &str, video_id: Option<&str>) -> CatalogItem {
        CatalogItem {
            kind,
            id: id.into(),
            title: title.into(),
            subtitle: String::new(),
            artist: None,
            artist_id: None,
            album: None,
            album_id: None,
            duration: None,
            thumbnail: None,
            video_id: video_id.map(Into::into),
            explicit: false,
            unavailable: false,
            color: None,
        }
    }

    fn track(subtitle: &str, artist: &str, album: &str, duration: &str) -> Track {
        Track {
            id: "v".into(),
            title: "T".into(),
            subtitle: subtitle.into(),
            artist: artist.into(),
            artist_id: None,
            album: album.into(),
            album_id: None,
            duration: duration.into(),
            video_id: "v".into(),
            explicit: false,
            unavailable: false,
            is_video: false,
            thumbnail: None,
        }
    }

    #[test]
    fn library_title_order_is_stable_case_folded_and_blanks_last() {
        let titles = [
            "Tide", "  dawn", "", "Dawn", "  ", "Álbum", "álbum", "a", "İ", "i",
        ];
        let order = library_title_order(&titles);
        assert_eq!(order, [7, 1, 3, 9, 8, 0, 5, 6, 2, 4]);
        // Original positions distinguish all entries, including equal names.
        assert_eq!(
            visible_library_cards(Some(&order), Some(vec![0, 3, 6])).as_deref(),
            Some(&[3, 0, 6][..])
        );
        assert!(matches!(
            visible_library_cards(Some(&order), None),
            Some(Cow::Borrowed(_))
        ));
        assert_eq!(
            visible_library_cards(Some(&order), Some(vec![])).as_deref(),
            Some(&[][..])
        );
        assert!(visible_library_cards(None, None).is_none());
        assert_eq!(
            visible_library_cards(None, Some(vec![0, 2])).as_deref(),
            Some(&[0, 2][..])
        );
        assert_eq!(library_title_order(&["West", "East"]), [1, 0]);
        assert_eq!(library_title_order(&["West", "East", "Bay"]), [2, 1, 0]);
        assert_eq!(library_title_order(&["A", "East", "Bay"]), [0, 2, 1]);
        assert!(library_title_order(&[] as &[&str]).is_empty());
    }

    #[test]
    fn mixed_and_playable_shelves_and_library_queries_match_the_reference() {
        let mut corpus = vec![
            item(CatalogItemKind::Song, "1", "Árbol blue", Some("a")),
            item(CatalogItemKind::Album, "2", "ALBUM", None),
            item(CatalogItemKind::Song, "3", "Σ 🌊", Some("b")),
        ];
        corpus[0].subtitle = "Red 月".into();
        corpus[1].subtitle = "Blue red".into();
        corpus[2].subtitle = "İstanbul".into();
        let mut checked = 0;
        for size in 0..=7 {
            for mut pattern in 0..3usize.pow(size as u32) {
                let cards = (0..size)
                    .map(|_| {
                        let card = Card::from_catalog(&corpus[pattern % 3]);
                        pattern /= 3;
                        card
                    })
                    .collect();
                let shelf = Shelf {
                    id: "test".into(),
                    title: String::new(),
                    is_list: true,
                    cards,
                };
                let previous: Vec<_> = shelf
                    .cards
                    .iter()
                    .filter_map(Card::track)
                    .cloned()
                    .collect();
                let reference =
                    (!previous.is_empty() && previous.len() == size).then_some(previous);
                assert_eq!(shelf.track_list(), reference);
                for query in [
                    "",
                    "  ",
                    "BLUE",
                    "red blue",
                    "ÁrBol 月",
                    "Σ",
                    "🌊 ist",
                    "İstanbul",
                    "absent",
                ] {
                    let folded = query.to_lowercase();
                    let words: Vec<_> = folded.split_whitespace().collect();
                    let expected = (!words.is_empty()).then(|| {
                        shelf
                            .cards
                            .iter()
                            .enumerate()
                            .filter_map(|(i, c)| {
                                let (t, b) = (c.title.to_lowercase(), c.subtitle.to_lowercase());
                                words
                                    .iter()
                                    .all(|w| t.contains(w) || b.contains(w))
                                    .then_some(i)
                            })
                            .collect::<Vec<_>>()
                    });
                    assert_eq!(shelf.matching_library_cards(query), expected);
                }
                checked += 1;
            }
        }
        assert_eq!(checked, 3280);
    }

    fn page(id: &str, shelf_id: &str, title: &str, items: Vec<CatalogItem>) -> PageView {
        PageView::from_wire(&CatalogPage {
            id: id.into(),
            title: String::new(),
            shelves: vec![CatalogShelf {
                id: shelf_id.into(),
                title: title.into(),
                items,
                layout: Default::default(),
            }],
            ..Default::default()
        })
    }

    #[test]
    fn library_find_uses_only_visible_labels_and_preserves_original_card_targets() {
        let mut first = item(
            CatalogItemKind::Album,
            "private-synthetic-id",
            "Café North",
            None,
        );
        first.subtitle = "Ashe".into();
        let mut second = item(CatalogItemKind::Album, "different", "Blue North", None);
        second.subtitle = "Ashe".into();
        let source = page("library", "albums", "Albums", vec![first, second]);
        let shelf = &source.shelves[0];
        assert_eq!(shelf.matching_library_cards("   "), None);
        assert_eq!(shelf.matching_library_cards("ASH NORTH"), Some(vec![0, 1]));
        assert_eq!(shelf.matching_library_cards(" ashe   CAFÉ "), Some(vec![0]));
        assert_eq!(
            shelf.matching_library_cards("private-synthetic-id"),
            Some(vec![])
        );
        let selected = shelf.matching_library_cards("blue").unwrap();
        assert_eq!(
            shelf.cards[selected[0]].action,
            Some(CardAction::Show(EntityReference::Album("different".into())))
        );
    }

    // The same cases as the macOS `ListRulesTests`.
    #[test]
    fn a_collections_subtitle_splits_into_its_maker_and_facts() {
        let album = CollectionLines::new("Album • Metro Boomin • 2023", "Album");
        assert_eq!(album.byline.as_deref(), Some("Metro Boomin"));
        assert_eq!(album.facts, ["2023"]);
        let liked = CollectionLines::new("Liked Music · Auto playlist • 2026", "Liked Music");
        assert_eq!(liked.byline, None);
        assert_eq!(liked.facts, ["2026"]);
        assert_eq!(
            CollectionLines::new("", "Playlist"),
            CollectionLines::new(" • ", "Playlist")
        );
    }

    #[test]
    fn a_category_colour_is_six_hex_digits_or_nothing() {
        assert_eq!(category_color("#FF8000"), Some([255, 128, 0]));
        for bad in ["", "FF8000", "#FF80", "#GG8000", "#ÿ8000"] {
            assert_eq!(category_color(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_lists_length_counts_only_the_rows_that_say() {
        let row = |length: &str| track("", "", "", length);
        assert_eq!(total_length(&[row(""), row("")]), None);
        assert_eq!(
            total_length(&[row("3:42"), row("")]).as_deref(),
            Some("3 min")
        );
        assert_eq!(
            total_length(&[row("1:00:30"), row("12:00")]).as_deref(),
            Some("1 hr 12 min")
        );
    }

    #[test]
    fn an_artist_header_survives_the_page_view_and_its_continuation() {
        let header = ArtistHeader {
            banner: Some("https://lh3.googleusercontent.com/banner=w2880-h1200".into()),
            audience: Some("28.9M monthly audience".into()),
            ..Default::default()
        };
        let artist = PageView::from_wire(&CatalogPage {
            id: "UCartist".into(),
            title: "Omar Courtz".into(),
            artist: Some(header.clone()),
            ..Default::default()
        });
        assert_eq!(artist.artist.as_ref(), Some(&header));
        let more = page("continuation", "shelf", "More", vec![]);
        assert_eq!(artist.appending(&more).artist, Some(header));
    }

    #[test]
    fn continuation_pages_append_their_own_shelves() {
        let album = |id: &str| item(CatalogItemKind::Album, id, id, None);
        let first = page("home", "shelf", "First", vec![album("a")]);
        let second = page("continuation", "shelf", "Second", vec![album("b")]);
        let merged = first.appending(&second);
        let titles: Vec<&str> = merged
            .shelves
            .iter()
            .map(|shelf| shelf.title.as_str())
            .collect();
        assert_eq!(titles, ["First", "Second"]);
        assert_ne!(merged.shelves[0].id, merged.shelves[1].id);
    }

    #[test]
    fn a_search_continuation_extends_the_list_it_continues() {
        let song = |id: &str| item(CatalogItemKind::Song, id, id, Some(id));
        let first = page(
            "search:sofia",
            "shelf-0",
            "Songs",
            vec![song("a"), song("b")],
        );
        let second = page(
            "continuation",
            "shelf-0",
            "Songs",
            vec![song("b"), song("c")],
        );
        let merged = first.appending(&second);
        assert_eq!(
            merged.shelves.len(),
            1,
            "the continued rows do not get a second heading"
        );
        let ids: Vec<&str> = merged.shelves[0]
            .cards
            .iter()
            .map(|card| card.id.as_str())
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }

    #[test]
    fn only_rows_with_a_video_id_become_tracks() {
        assert!(Track::from_catalog(&item(
            CatalogItemKind::Song,
            "abc",
            "Afterglow",
            Some("abc")
        ))
        .is_some());
        assert!(Track::from_catalog(&item(
            CatalogItemKind::Album,
            "MPRE1",
            "Night Windows",
            None
        ))
        .is_none());
    }

    #[test]
    fn an_empty_video_id_is_not_treated_as_playable() {
        assert!(
            Track::from_catalog(&item(CatalogItemKind::Song, "x", "Ghost", Some(""))).is_none()
        );
    }

    #[test]
    fn card_actions_follow_the_row_kind() {
        let action = |kind, id: &str| Card::from_catalog(&item(kind, id, "t", None)).action;
        assert_eq!(
            action(CatalogItemKind::Album, "MPRE1"),
            Some(CardAction::Show(EntityReference::Album("MPRE1".into())))
        );
        assert_eq!(
            action(CatalogItemKind::Artist, "UC1"),
            Some(CardAction::Show(EntityReference::Artist("UC1".into())))
        );
        assert_eq!(
            action(CatalogItemKind::Playlist, "VLPL1"),
            Some(CardAction::Show(EntityReference::Playlist("VLPL1".into())))
        );
    }

    #[test]
    fn an_unknown_kind_stays_visible_but_inert() {
        let card = Card::from_catalog(&item(CatalogItemKind::Unknown, "?", "Something new", None));
        assert_eq!(card.action, None);
        assert_eq!(card.title, "Something new");
    }

    #[test]
    fn an_unknown_kind_from_a_newer_service_does_not_fail_the_page() {
        let wire = r#"{"kind":"podcast","id":"p","title":"A show","subtitle":"Podcast"}"#;
        let item: CatalogItem = serde_json::from_str(wire).expect("a new kind must still decode");
        assert_eq!(item.kind, CatalogItemKind::Unknown);
    }

    #[test]
    fn a_song_card_carries_its_playable_track() {
        let card = Card::from_catalog(&item(
            CatalogItemKind::Song,
            "abc",
            "Afterglow",
            Some("abc"),
        ));
        match card.action {
            Some(CardAction::Play(track)) => assert_eq!(track.video_id, "abc"),
            other => panic!("a song card should be playable, got {other:?}"),
        }
    }

    #[test]
    fn duplicate_shelf_and_card_ids_are_disambiguated() {
        let repeated = item(CatalogItemKind::Album, "MPRE1", "Night Windows", None);
        let page = CatalogPage {
            id: "search:x".into(),
            title: "x".into(),
            shelves: vec![
                CatalogShelf {
                    id: "shelf".into(),
                    title: "One".into(),
                    items: vec![repeated.clone(), repeated.clone()],
                    layout: Default::default(),
                },
                CatalogShelf {
                    id: "shelf".into(),
                    title: "Two".into(),
                    items: vec![repeated],
                    layout: Default::default(),
                },
            ],
            ..Default::default()
        };
        let view = PageView::from_wire(&page);
        assert_eq!(view.shelves.len(), 2);
        assert_ne!(view.shelves[0].id, view.shelves[1].id);
        assert_eq!(
            view.shelves[0].cards.len(),
            1,
            "duplicate card ids collapse to the first"
        );
    }

    #[test]
    fn a_shelf_of_songs_exposes_a_track_list_and_a_mixed_shelf_does_not() {
        let song = item(CatalogItemKind::Song, "a", "A", Some("a"));
        let other = item(CatalogItemKind::Song, "b", "B", Some("b"));
        let album = item(CatalogItemKind::Album, "MPRE1", "Album", None);
        let songs = Shelf {
            id: "s".into(),
            title: "Songs".into(),
            cards: [&song, &other].map(Card::from_catalog).to_vec(),
            is_list: false,
        };
        let mixed = Shelf {
            id: "m".into(),
            title: "Mixed".into(),
            cards: [&song, &album].map(Card::from_catalog).to_vec(),
            is_list: false,
        };
        assert_eq!(songs.track_list().map(|tracks| tracks.len()), Some(2));
        assert_eq!(mixed.track_list(), None);
    }

    #[test]
    fn a_page_view_keeps_the_full_list_behind_show_all() {
        let linked = CatalogPage {
            id: "UCartist".into(),
            all_tracks_id: Some("VLOLAK5uy_every_song".into()),
            ..Default::default()
        };
        let blank = CatalogPage {
            all_tracks_id: Some(String::new()),
            ..Default::default()
        };
        assert_eq!(
            PageView::from_wire(&linked).all_tracks_id.as_deref(),
            Some("VLOLAK5uy_every_song")
        );
        assert_eq!(PageView::from_wire(&blank).all_tracks_id, None);
    }

    #[test]
    fn a_page_view_keeps_only_playable_tracks() {
        let page = CatalogPage {
            id: "MPRE1".into(),
            title: "Night Windows".into(),
            subtitle: "Signal Fires".into(),
            tracks: vec![
                item(CatalogItemKind::Song, "a", "A", Some("a")),
                item(CatalogItemKind::Album, "MPRE2", "Not a track", None),
            ],
            truncated: true,
            ..Default::default()
        };
        let view = PageView::from_wire(&page);
        assert_eq!(view.tracks.len(), 1);
        assert!(view.truncated);
        assert!(!view.is_empty());
    }

    #[test]
    fn playable_tracks_span_tracks_and_song_shelves() {
        let page = CatalogPage {
            id: "artist".into(),
            title: "Signal Fires".into(),
            shelves: vec![CatalogShelf {
                id: "s".into(),
                title: "Songs".into(),
                items: vec![item(CatalogItemKind::Song, "b", "B", Some("b"))],
                layout: Default::default(),
            }],
            tracks: vec![item(CatalogItemKind::Song, "a", "A", Some("a"))],
            ..Default::default()
        };
        let ids: Vec<String> = PageView::from_wire(&page)
            .playable_tracks()
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(ids, ["a", "b"]);
    }

    fn artist_page(tracks: &[&str], shelves: Vec<CatalogShelf>, artist: bool) -> PageView {
        let song = |id: &&str| item(CatalogItemKind::Song, id, id, Some(id));
        PageView::from_wire(&CatalogPage {
            id: "UCartist".into(),
            title: "Signal Fires".into(),
            shelves,
            tracks: tracks.iter().map(song).collect(),
            artist: artist.then(ArtistHeader::default),
            ..Default::default()
        })
    }

    fn song_shelf(id: &str, ids: &[&str], layout: ShelfLayout) -> CatalogShelf {
        CatalogShelf {
            id: id.into(),
            title: id.into(),
            items: ids
                .iter()
                .map(|video| item(CatalogItemKind::Song, video, video, Some(video)))
                .collect(),
            layout,
        }
    }

    fn album_shelf(id: &str) -> CatalogShelf {
        CatalogShelf {
            id: id.into(),
            title: id.into(),
            items: vec![item(CatalogItemKind::Album, &format!("MPRE{id}"), id, None)],
            layout: ShelfLayout::Cards,
        }
    }

    fn ids(tracks: Vec<Track>) -> Vec<String> {
        tracks.into_iter().map(|t| t.id).collect()
    }

    fn shelf_ids(shelves: Vec<Shelf>) -> Vec<String> {
        shelves.into_iter().map(|s| s.id).collect()
    }

    // The same four cases as the Swift `ArtistTopSongsTests`.
    #[test]
    fn a_repeated_top_song_shelf_joins_the_list_once() {
        let page = artist_page(
            &["a", "b"],
            vec![
                song_shelf("Top songs", &["b", "c"], ShelfLayout::List),
                album_shelf("Albums"),
            ],
            true,
        );
        assert_eq!(ids(page.listed_tracks().into_owned()), ["a", "b", "c"]);
        assert_eq!(shelf_ids(page.listed_shelves().into_owned()), ["Albums"]);
        assert_eq!(ids(page.playable_tracks()), ["a", "b", "c"]);
    }

    #[test]
    fn unrelated_song_shelves_and_carousels_stay() {
        let page = artist_page(
            &["a"],
            vec![
                song_shelf("Singles", &["x", "y"], ShelfLayout::List),
                song_shelf("Videos", &["a"], ShelfLayout::Cards),
            ],
            true,
        );
        assert_eq!(ids(page.listed_tracks().into_owned()), ["a"]);
        assert_eq!(
            shelf_ids(page.listed_shelves().into_owned()),
            ["Singles", "Videos"]
        );
    }

    #[test]
    fn other_pages_keep_their_shelves() {
        let page = artist_page(
            &["a"],
            vec![song_shelf("Top songs", &["a", "b"], ShelfLayout::List)],
            false,
        );
        assert_eq!(ids(page.listed_tracks().into_owned()), ["a"]);
        assert_eq!(shelf_ids(page.listed_shelves().into_owned()), ["Top songs"]);
    }

    #[test]
    fn a_continuation_that_repeats_the_songs_is_merged_too() {
        let first = artist_page(&["a", "b"], vec![], true);
        let next = artist_page(
            &[],
            vec![song_shelf("Top songs", &["a", "b", "c"], ShelfLayout::List)],
            false,
        );
        let joined = first.appending(&next);
        assert_eq!(ids(joined.listed_tracks().into_owned()), ["a", "b", "c"]);
        assert!(joined.listed_shelves().is_empty());
    }

    /// A radio page is tracks-only, unlike the shelf pages the browse routes return.
    #[test]
    fn a_radio_page_decodes_into_playable_tracks_with_artwork() {
        let wire = r#"{"id":"radio:JhulBGMA7G4","title":"Radio","tracks":[
            {"kind":"song","id":"qXI87eMP-bs","title":"Face to Face","subtitle":"Daft Punk",
             "artist":"Daft Punk","duration":"4:01","videoId":"qXI87eMP-bs",
             "thumbnail":"https://yt3.googleusercontent.com/a"},
            {"kind":"song","id":"mllzzUjMezU","title":"Shooting Stars","subtitle":"Bag Raiders",
             "artist":"Bag Raiders","duration":"3:56","videoId":"mllzzUjMezU"}]}"#;
        let page = PageView::from_wire(&serde_json::from_str(wire).unwrap());
        assert_eq!(page.id, "radio:JhulBGMA7G4");
        assert!(page.shelves.is_empty());
        let ids: Vec<String> = page
            .playable_tracks()
            .into_iter()
            .map(|t| t.video_id)
            .collect();
        assert_eq!(ids, ["qXI87eMP-bs", "mllzzUjMezU"]);
        assert_eq!(
            page.tracks[0].thumbnail.as_deref(),
            Some("https://yt3.googleusercontent.com/a")
        );
        assert_eq!(
            page.tracks[1].thumbnail, None,
            "artwork is optional on a queue row"
        );
    }

    #[test]
    fn a_playlists_own_cover_is_kept_and_wins_over_its_songs() {
        let wire = r#"{"id":"VLPLx","title":"Road trip","thumbnail":"https://yt3.googleusercontent.com/cover",
            "tracks":[{"kind":"song","id":"qXI87eMP-bs","title":"Face to Face","subtitle":"Daft Punk",
             "videoId":"qXI87eMP-bs","thumbnail":"https://lh3.googleusercontent.com/song"}]}"#;
        let page = PageView::from_wire(&serde_json::from_str(wire).unwrap());
        assert_eq!(
            page.thumbnail.as_deref(),
            Some("https://yt3.googleusercontent.com/cover")
        );
        assert_eq!(
            page.cover(),
            Some("https://yt3.googleusercontent.com/cover")
        );
        let more = PageView::from_wire(
            &serde_json::from_str(r#"{"id":"VLPLx","title":"Road trip"}"#).unwrap(),
        );
        assert_eq!(
            page.appending(&more).cover(),
            Some("https://yt3.googleusercontent.com/cover"),
            "the next part of a playlist carries no header, and the cover stays"
        );
    }

    #[test]
    fn a_page_without_a_cover_falls_back_to_its_first_song_with_art_then_its_first_card() {
        let wire = r#"{"id":"VLPLx","title":"Mix","thumbnail":"","tracks":[
            {"kind":"song","id":"a1","title":"A","subtitle":"","videoId":"a1"},
            {"kind":"song","id":"b2","title":"B","subtitle":"","videoId":"b2","thumbnail":"https://lh3.googleusercontent.com/b"}]}"#;
        let page = PageView::from_wire(&serde_json::from_str(wire).unwrap());
        assert_eq!(page.thumbnail, None, "an empty cover is no cover");
        assert_eq!(page.cover(), Some("https://lh3.googleusercontent.com/b"));

        let shelves = r#"{"id":"x","title":"x","shelves":[{"id":"s","title":"s","items":[
            {"kind":"album","id":"MPREa","title":"A","subtitle":"","thumbnail":"https://lh3.googleusercontent.com/card"}]}]}"#;
        let page = PageView::from_wire(&serde_json::from_str(shelves).unwrap());
        assert_eq!(page.cover(), Some("https://lh3.googleusercontent.com/card"));

        let bare = PageView::from_wire(
            &serde_json::from_str(r#"{"id":"VLPLx","title":"New playlist"}"#).unwrap(),
        );
        assert_eq!(bare.cover(), None, "the screen draws its placeholder");
    }

    #[test]
    fn a_radio_page_that_came_back_empty_is_nothing_to_play() {
        let page = PageView::from_wire(
            &serde_json::from_str(r#"{"id":"radio:x","title":"Radio"}"#).unwrap(),
        );
        assert!(page.is_empty());
        assert!(page.playable_tracks().is_empty());
    }

    #[test]
    fn resolved_artist_and_album_win_over_the_upstream_descriptor() {
        let row = track(
            "Song • Signal Fires • Night Windows • 3:42",
            "Signal Fires",
            "Night Windows",
            "",
        );
        assert_eq!(row.secondary_text(), "Signal Fires · Night Windows");
    }

    #[test]
    fn the_descriptor_drops_what_the_row_already_shows() {
        // Upstream gives this shape when it resolves no artist link for the row.
        assert_eq!(track("Song • 5:21", "", "", "5:21").secondary_text(), "");
        assert_eq!(track("Video • 4:00", "", "", "4:00").secondary_text(), "");
    }

    #[test]
    fn unrecognized_descriptor_parts_survive() {
        assert_eq!(
            track("Song • 993K plays", "", "", "5:21").secondary_text(),
            "993K plays"
        );
    }

    #[test]
    fn the_kind_is_not_repeated_when_upstream_already_leads_with_it() {
        assert_eq!(
            detail_subtitle("Playlist", "Playlist • 2026"),
            "Playlist • 2026"
        );
        assert_eq!(
            detail_subtitle("Album", "album • Signal Fires"),
            "album • Signal Fires"
        );
    }

    #[test]
    fn the_kind_is_added_when_upstream_omits_it() {
        assert_eq!(
            detail_subtitle("Album", "Signal Fires"),
            "Album · Signal Fires"
        );
    }

    #[test]
    fn an_empty_subtitle_falls_back_to_the_kind() {
        assert_eq!(detail_subtitle("Artist", "   "), "Artist");
    }

    #[test]
    fn failure_text_explains_known_service_codes() {
        assert_eq!(failure_text("catalogEmpty", "", "“x”").title, "No results");
        assert_eq!(
            failure_text("catalogUnavailable", "", "home").title,
            "Catalog unreachable"
        );
        assert_eq!(failure_text("somethingNew", "boom", "home").detail, "boom");
    }
}
