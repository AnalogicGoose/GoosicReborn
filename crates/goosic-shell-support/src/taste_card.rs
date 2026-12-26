//! A private, in-memory card. It is filled from the listener's own music (see `taste_picks`), and
//! they swap, remove or add picks. The renderer can preview and copy it on request; this module
//! never performs I/O, and nothing here leaves the device before the listener saves or copies.
use std::collections::VecDeque;
use url::Url;

pub const MAX_ITEMS: usize = 8;
/// How many picks a card is filled to, which leaves room to add some.
pub const FILLED_TO: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub link: String,
    pub label: String,
    /// Whose song it is, when Goosic chose the pick. Words of the listener's own stand alone.
    pub by: Option<String>,
    /// The listener added it and worded it. Goosic offers to swap only what it found itself.
    pub own: bool,
    /// A song's cover, as the catalog gave it, for its row in the list.
    pub cover: Option<String>,
    /// The id of the artist whose song it is.
    pub artist: Option<String>,
}

/// A pick as the picture shows it, without its link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub label: String,
    pub by: Option<String>,
}

impl Pick {
    /// What the link points to, which its canonical shape already says.
    pub fn is_artist(&self) -> bool {
        self.artist_link().is_some()
    }

    fn artist_link(&self) -> Option<&str> {
        self.link.rsplit_once("/browse/").map(|(_, id)| id)
    }

    /// The artist whose picture goes with this pick: itself, or whoever's song it is.
    pub fn portrait(&self) -> Option<&str> {
        self.artist_link().or(self.artist.as_deref())
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Card {
    picks: Vec<Pick>,
}

fn identifier(id: &str, len: usize) -> bool {
    id.len() == len
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Keep only an official song or artist reference, not account, tracking or session parameters.
/// We deliberately do not contact YouTube or claim that its visibility or availability is verified.
pub fn reference(input: &str) -> Option<String> {
    let input = input.trim();
    if input.len() > 2048 || input.chars().any(char::is_control) {
        return None;
    }
    let url = Url::parse(input).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("music.youtube.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return None;
    }
    const SITE: &str = "https://music.youtube.com";
    if url.path() == "/watch" {
        let mut videos = url.query_pairs().filter(|(key, _)| key == "v");
        let video = videos.next()?.1;
        return (identifier(&video, 11) && videos.next().is_none())
            .then(|| format!("{SITE}/watch?v={video}"));
    }
    let artist = url
        .path()
        .strip_prefix("/browse/")
        .or_else(|| url.path().strip_prefix("/channel/"))?;
    (artist.starts_with("UC") && identifier(artist, 24)).then(|| format!("{SITE}/browse/{artist}"))
}

impl Card {
    pub fn picks(&self) -> &[Pick] {
        &self.picks
    }
    pub fn keep(&mut self, link: &str, label: &str) -> Result<(), &'static str> {
        let link = reference(link).ok_or("Use a public YouTube Music song or artist link.")?;
        let label = label.trim();
        if label.is_empty()
            || label.chars().count() > 80
            || label.len() > 320
            || label.chars().any(|c| {
                c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
        {
            return Err("Enter your own label, up to 80 characters, on one line.");
        }
        let pick = Pick {
            link,
            label: label.into(),
            by: None,
            own: true,
            cover: None,
            artist: None,
        };
        if let Some(old) = self.picks.iter_mut().find(|old| old.link == pick.link) {
            *old = pick;
            return Ok(());
        }
        if self.picks.len() == MAX_ITEMS {
            return Err("Choose up to eight picks. Remove one first.");
        }
        self.picks.push(pick);
        Ok(())
    }
    pub fn remove(&mut self, link: &str) {
        self.picks.retain(|pick| pick.link != link);
    }
    fn holds(&self, link: &str) -> bool {
        self.picks.iter().any(|pick| pick.link == link)
    }
    /// The exact, plain-text preview: names and links, with no account, dates or pictures.
    pub fn preview(&self) -> Option<String> {
        if self.picks.is_empty() {
            return None;
        }
        let mut text = String::from("My Taste Card · Goosic\n");
        for (i, pick) in self.picks.iter().enumerate() {
            let by = pick.by.iter().map(|by| format!(", {by}"));
            let by: String = by.collect();
            text.push_str(&format!("\n{}. {}{by}\n{}\n", i + 1, pick.label, pick.link));
        }
        Some(text)
    }
}

/// A draft belongs to the scope known when the renderer opened it. A scope mismatch revokes it
/// permanently; returning to the earlier profile requires a new draft, never a stale fallback.
#[derive(Debug)]
pub struct Draft {
    owner: Option<uuid::Uuid>,
    card: Card,
    preview: Option<String>,
    /// What else of the listener's music could go on the card, the best first.
    more: VecDeque<Pick>,
}

impl Draft {
    pub fn new(owner: uuid::Uuid, current: Option<uuid::Uuid>) -> Self {
        Self {
            owner: (current == Some(owner)).then_some(owner),
            card: Card::default(),
            preview: None,
            more: VecDeque::new(),
        }
    }
    pub fn active(&self, current: Option<uuid::Uuid>) -> bool {
        self.owner.is_some() && self.owner == current
    }
    pub fn restrict(&mut self, current: Option<uuid::Uuid>) -> bool {
        if self.owner.is_some() && !self.active(current) {
            self.owner = None;
            self.card = Card::default();
            self.preview = None;
            self.more.clear();
            true
        } else {
            false
        }
    }
    pub fn picks(&self, current: Option<uuid::Uuid>) -> &[Pick] {
        if self.active(current) {
            self.card.picks()
        } else {
            &[]
        }
    }
    /// The bounded picks still on this card or in its existing swap sequence.
    /// Used only to retain already obtained portraits, not to fetch suggestions eagerly.
    pub fn retained_picks(&self, current: Option<uuid::Uuid>) -> impl Iterator<Item = &Pick> {
        self.picks(current)
            .iter()
            .chain(self.more.iter().filter(move |_| self.active(current)))
    }
    pub fn keep(
        &mut self,
        current: Option<uuid::Uuid>,
        link: &str,
        label: &str,
    ) -> Result<(), &'static str> {
        self.restrict(current);
        if !self.active(current) {
            return Err("Account changed. Reopen to start a new draft.");
        }
        self.card.keep(link, label)?;
        // A new selection can never be copied through an old preview.
        self.preview = None;
        Ok(())
    }
    pub fn remove(&mut self, current: Option<uuid::Uuid>, link: &str) {
        self.restrict(current);
        if self.active(current) {
            self.card.remove(link);
            self.preview = None;
        }
    }
    /// Takes the listener's own music, the best first. With `fill` it goes on the card as far as
    /// [`FILLED_TO`], after anything they added meanwhile; the rest waits to be swapped in.
    pub fn offer(&mut self, current: Option<uuid::Uuid>, picks: Vec<Pick>, fill: bool) {
        self.restrict(current);
        if !self.active(current) {
            return;
        }
        self.more = picks.into();
        self.more.retain(|pick| !self.card.holds(&pick.link));
        if fill {
            while self.card.picks.len() < FILLED_TO && self.add_next(current) {}
            self.sort_artists_first();
        }
    }
    /// Artists over songs, as the card is first filled. What the listener does later stays put.
    fn sort_artists_first(&mut self) {
        self.card.picks.sort_by_key(|pick| !pick.is_artist());
        self.preview = None;
    }
    /// Whether there is more of their music to swap in or add.
    pub fn has_more(&self, current: Option<uuid::Uuid>) -> bool {
        self.active(current) && !self.more.is_empty()
    }
    /// Adds the next of their music. False when the card is full or nothing is left.
    pub fn add_next(&mut self, current: Option<uuid::Uuid>) -> bool {
        self.restrict(current);
        if !self.active(current) || self.card.picks.len() >= MAX_ITEMS {
            return false;
        }
        while let Some(pick) = self.more.pop_front() {
            if !self.card.holds(&pick.link) {
                self.card.picks.push(pick);
                self.preview = None;
                return true;
            }
        }
        false
    }
    /// Puts the next of their music where `link` is, an artist for an artist while there is one.
    /// What it replaces goes to the end of the line, so swapping on comes round to it again.
    pub fn swap(&mut self, current: Option<uuid::Uuid>, link: &str) -> bool {
        self.restrict(current);
        if !self.active(current) {
            return false;
        }
        let card = &self.card;
        self.more.retain(|pick| !card.holds(&pick.link));
        let Some(place) = self.card.picks.iter().position(|pick| pick.link == link) else {
            return false;
        };
        let artist = self.card.picks[place].is_artist();
        let alike = self.more.iter().position(|pick| pick.is_artist() == artist);
        let Some(next) = self.more.remove(alike.unwrap_or(0)) else {
            return false;
        };
        let old = std::mem::replace(&mut self.card.picks[place], next);
        self.more.push_back(old);
        self.preview = None;
        true
    }
    pub fn show_preview(&mut self, current: Option<uuid::Uuid>) {
        self.restrict(current);
        if self.active(current) {
            self.preview = self.card.preview();
        }
    }
    /// Only these previewed words may enter the image renderer. It receives no references, no
    /// account identity, and nothing of when or how often anything was played.
    pub fn preview_lines(&self, current: Option<uuid::Uuid>) -> Option<Vec<Line>> {
        self.preview_text(current)?;
        let line = |pick: &Pick| Line {
            label: pick.label.clone(),
            by: pick.by.clone(),
        };
        Some(self.card.picks.iter().map(line).collect())
    }

    /// Only the exact current preview can be copied, and only under the opening scope.
    pub fn preview_text(&self, current: Option<uuid::Uuid>) -> Option<&str> {
        self.active(current)
            .then_some(self.preview.as_deref())
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SONG: &str = "https://music.youtube.com/watch?v=ABCDEFGHIJK";
    const ARTIST: &str = "https://music.youtube.com/browse/UC0123456789012345678901";

    fn words(draft: &Draft, current: Option<uuid::Uuid>) -> Vec<String> {
        let lines = draft.preview_lines(current).unwrap();
        lines.into_iter().map(|line| line.label).collect()
    }

    fn found(id: usize, artist: bool) -> Pick {
        Pick {
            link: if artist {
                format!("https://music.youtube.com/browse/UC{id:022}")
            } else {
                format!("https://music.youtube.com/watch?v={id:011}")
            },
            label: format!("Found {id}"),
            by: (!artist).then(|| "Someone".into()),
            own: false,
            cover: None,
            artist: (!artist).then(|| "UCsomeone".into()),
        }
    }

    fn labels(draft: &Draft, current: Option<uuid::Uuid>) -> Vec<&str> {
        let picks = draft.picks(current).iter();
        picks.map(|pick| pick.label.as_str()).collect()
    }

    #[test]
    fn an_artist_and_a_song_lead_to_whose_picture_goes_with_them() {
        let own = |link: &str| {
            let mut card = Card::default();
            card.keep(link, "Ours").unwrap();
            card.picks()[0].portrait().map(str::to_owned)
        };
        assert_eq!(own(ARTIST).as_deref(), ARTIST.rsplit('/').next());
        assert_eq!(own(SONG), None, "a link to a song doesn't say whose it is");
        assert_eq!(found(3, false).portrait(), Some("UCsomeone"));
    }

    #[test]
    fn a_card_fills_itself_round_what_was_added_and_keeps_the_rest_for_swaps() {
        let current = Some(uuid::Uuid::from_u128(9));
        let mut draft = Draft::new(current.unwrap(), current);
        // Added by hand while the music was read, and one of what is found.
        draft.keep(current, &found(2, false).link, "Ours").unwrap();
        let music = (0..9).map(|id| found(id, id == 0 || id == 8)).collect();
        draft.offer(current, music, true);
        assert_eq!(
            labels(&draft, current),
            ["Found 0", "Ours", "Found 1", "Found 3", "Found 4", "Found 5"]
        );
        assert!(draft.preview_text(current).is_none(), "drawn afresh");
        // An artist for an artist, a song for a song, and round again to the first.
        assert!(draft.swap(current, &found(0, true).link));
        assert_eq!(labels(&draft, current)[0], "Found 8");
        assert!(draft.swap(current, &found(1, false).link));
        assert_eq!(labels(&draft, current)[2], "Found 6");
        assert!(draft.swap(current, &found(6, false).link));
        assert!(draft.swap(current, &found(7, false).link));
        assert_eq!(labels(&draft, current)[2], "Found 1");
        // What is removed is not offered again.
        draft.remove(current, &found(1, false).link);
        while draft.add_next(current) {}
        assert_eq!(draft.picks(current).len(), MAX_ITEMS);
        assert!(!labels(&draft, current).contains(&"Found 1"));
        assert!(!draft.add_next(current));
        assert!(!draft.has_more(current));
        assert!(!draft.swap(current, &found(3, false).link));
        assert_eq!(draft.picks(current).len(), MAX_ITEMS);
    }

    #[test]
    fn portrait_retention_includes_swap_candidates_but_not_removed_or_revoked_picks() {
        let owner = uuid::Uuid::from_u128(9);
        let mut draft = Draft::new(owner, Some(owner));
        let picks: Vec<_> = (0..9).map(|id| found(id, false)).collect();
        let original = picks[0].link.clone();
        draft.offer(Some(owner), picks, true);
        assert!(draft
            .picks(Some(owner))
            .iter()
            .any(|pick| pick.link == original));
        assert!(draft.swap(Some(owner), &original));
        assert!(!draft
            .picks(Some(owner))
            .iter()
            .any(|pick| pick.link == original));
        assert!(draft
            .retained_picks(Some(owner))
            .any(|pick| pick.link == original));
        let removed = draft.picks(Some(owner))[0].link.clone();
        draft.remove(Some(owner), &removed);
        assert!(!draft
            .retained_picks(Some(owner))
            .any(|pick| pick.link == removed));
        draft.restrict(None);
        assert_eq!(draft.retained_picks(Some(owner)).count(), 0);
    }

    #[test]
    fn music_found_goes_with_the_account_it_is_of() {
        let (a, b) = (uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2));
        let mut draft = Draft::new(a, Some(a));
        draft.offer(Some(a), (0..9).map(|id| found(id, false)).collect(), true);
        assert!(draft.has_more(Some(a)));
        assert!(draft.restrict(Some(b)));
        assert!(!draft.has_more(Some(a)) && draft.picks(Some(a)).is_empty());
        assert!(!draft.add_next(Some(a)));
        draft.offer(Some(b), vec![found(1, false)], true);
        assert!(draft.picks(Some(b)).is_empty());
    }

    #[test]
    fn the_text_names_whose_song_it_is() {
        let mut draft = Draft::new(uuid::Uuid::from_u128(3), Some(uuid::Uuid::from_u128(3)));
        let current = Some(uuid::Uuid::from_u128(3));
        draft.offer(current, vec![found(1, false)], true);
        draft.show_preview(current);
        let text = draft.preview_text(current).unwrap();
        assert!(text.contains("1. Found 1, Someone\n"), "{text}");
        // Their own words replace both.
        draft.keep(current, &found(1, false).link, "Ours").unwrap();
        draft.show_preview(current);
        assert!(draft.preview_text(current).unwrap().contains("1. Ours\n"));
    }

    #[test]
    fn preview_is_explicit_edited_picks_revoke_copy_and_scope_loss_is_permanent() {
        let a = uuid::Uuid::from_u128(42);
        let b = uuid::Uuid::from_u128(43);
        let mut draft = Draft::new(a, Some(a));
        draft.keep(Some(a), SONG, "First").unwrap();
        assert!(draft.preview_text(Some(a)).is_none());
        draft.show_preview(Some(a));
        assert!(draft.preview_text(Some(a)).unwrap().contains("First"));
        draft.keep(Some(a), ARTIST, "Second").unwrap();
        assert!(
            draft.preview_text(Some(a)).is_none(),
            "editing invalidates the preview"
        );
        draft.show_preview(Some(a));
        assert!(draft.preview_text(Some(a)).unwrap().contains("Second"));
        assert!(
            draft.preview_text(Some(b)).is_none(),
            "stale action or render cannot see another scope"
        );
        assert!(draft.picks(Some(b)).is_empty());
        assert!(draft.restrict(None));
        assert!(
            draft.picks(Some(a)).is_empty(),
            "the old draft cannot return"
        );
        assert!(draft.keep(Some(a), SONG, "Stale").is_err());
        draft.show_preview(Some(a));
        assert!(draft.preview_text(Some(a)).is_none());
    }

    #[test]
    fn image_lines_are_scoped_preview_only_and_do_not_include_references() {
        let owner = uuid::Uuid::from_u128(7);
        let current = Some(owner);
        let mut d = Draft::new(owner, current);
        d.keep(current, &format!("{SONG}&si=secret"), "First choice")
            .unwrap();
        assert!(d.preview_lines(current).is_none());
        d.show_preview(current);
        assert_eq!(words(&d, current), ["First choice"]);
        assert!(d.preview_lines(Some(uuid::Uuid::from_u128(8))).is_none());
        d.keep(current, ARTIST, "Another").unwrap();
        assert!(d.preview_lines(current).is_none());
        d.show_preview(current);
        assert_eq!(words(&d, current), ["First choice", "Another"]);
        assert!(d.restrict(None));
        assert!(d.preview_lines(current).is_none());
    }

    #[test]
    fn revoking_the_in_app_draft_does_not_revoke_an_explicit_copy() {
        let owner = uuid::Uuid::from_u128(42);
        let other = uuid::Uuid::from_u128(43);
        let mut draft = Draft::new(owner, Some(owner));
        draft.keep(Some(owner), SONG, "Synthetic pick").unwrap();
        draft.show_preview(Some(owner));
        // Model the external clipboard with a synthetic owned String, never using
        // the actual system clipboard or making assumptions about its retention.
        let copied = draft.preview_text(Some(owner)).unwrap().to_owned();
        assert!(draft.restrict(Some(other)));
        assert!(draft.preview_text(Some(other)).is_none());
        assert!(draft.preview_text(Some(owner)).is_none());
        assert!(draft.picks(Some(owner)).is_empty());
        assert_eq!(
            copied,
            format!("My Taste Card · Goosic\n\n1. Synthetic pick\n{SONG}\n")
        );
    }

    #[test]
    fn only_public_facing_song_and_artist_shapes_survive() {
        assert_eq!(
            reference(&format!("{SONG}&si=discarded&list=PLsecret#also-discarded")).as_deref(),
            Some(SONG)
        );
        assert_eq!(
            reference("https://music.youtube.com/channel/UC0123456789012345678901?si=discarded")
                .as_deref(),
            Some(ARTIST)
        );
        for bad in [
            "https://music.youtube.com.evil.test/watch?v=ABCDEFGHIJK",
            "https://secret@music.youtube.com/watch?v=ABCDEFGHIJK",
            "http://music.youtube.com/watch?v=ABCDEFGHIJK",
            "https://music.youtube.com/watch?v=ABCDEFGHIJK&v=98765432101",
            "https://music.youtube.com/playlist?list=PLabc",
            "https://music.youtube.com/watch?v=short",
            "https://music.youtube.com/browse/MPREbFake",
            "https://music.youtube.com/browse/UCshort",
            "https://music.youtube.com/watch?v=ABCDEFGHIJ%2F",
        ] {
            assert!(reference(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn card_needs_explicit_picks_and_never_contains_ignored_parameters() {
        let mut card = Card::default();
        assert!(card.preview().is_none());
        card.keep(&format!("{SONG}&si=old"), "My song").unwrap();
        card.keep(ARTIST, "My artist").unwrap();
        card.keep(SONG, "Updated label").unwrap();
        assert_eq!(card.picks().len(), 2);
        assert_eq!([false, true], [0, 1].map(|at| card.picks()[at].is_artist()));
        let preview = card.preview().unwrap();
        assert_eq!(
            preview,
            format!(
                "My Taste Card · Goosic\n\n1. Updated label\n{SONG}\n\n2. My artist\n{ARTIST}\n"
            )
        );
        assert!(card.keep(SONG, "Fake\nextra").is_err());
        assert!(card.keep(SONG, " ").is_err());
        card.remove(SONG);
        assert_eq!(card.picks().len(), 1);
        card.remove(ARTIST);
        assert!(card.preview().is_none());
    }

    #[test]
    fn card_is_bounded_and_duplicate_updates_are_not_new_picks() {
        let mut card = Card::default();
        for i in 0..MAX_ITEMS {
            card.keep(
                &format!("https://music.youtube.com/watch?v={i:011}"),
                "A pick",
            )
            .unwrap();
        }
        assert!(card
            .keep("https://music.youtube.com/watch?v=00000000099", "Another")
            .is_err());
        card.keep("https://music.youtube.com/watch?v=00000000000", "Updated")
            .unwrap();
        assert_eq!(card.picks().len(), MAX_ITEMS);
    }
}
