//! A private, in-memory card made only from links chosen by the listener and their own labels.
//! The renderer can preview and copy it on request; this module never performs I/O.
use url::Url;

pub const MAX_ITEMS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub link: String,
    pub label: String,
}

impl Pick {
    /// What the link points to, which its canonical shape already says.
    pub fn is_artist(&self) -> bool {
        self.link.contains("/browse/")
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
    /// The exact, plain-text preview. No account identifiers, history, artwork or inferred tastes.
    pub fn preview(&self) -> Option<String> {
        if self.picks.is_empty() {
            return None;
        }
        let mut text = String::from("My Taste Card · Goosic\n");
        for (i, pick) in self.picks.iter().enumerate() {
            text.push_str(&format!("\n{}. {}\n{}\n", i + 1, pick.label, pick.link));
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
}

impl Draft {
    pub fn new(owner: uuid::Uuid, current: Option<uuid::Uuid>) -> Self {
        Self {
            owner: (current == Some(owner)).then_some(owner),
            card: Card::default(),
            preview: None,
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
    pub fn show_preview(&mut self, current: Option<uuid::Uuid>) {
        self.restrict(current);
        if self.active(current) {
            self.preview = self.card.preview();
        }
    }
    /// Only these explicitly previewed words may enter the image renderer. It receives no
    /// references, account identity, inferred taste or history.
    pub fn preview_labels(&self, current: Option<uuid::Uuid>) -> Option<Vec<String>> {
        self.preview_text(current)?;
        Some(self.card.picks.iter().map(|p| p.label.clone()).collect())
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
    fn image_labels_are_scoped_preview_only_and_do_not_include_references() {
        let owner = uuid::Uuid::from_u128(7);
        let current = Some(owner);
        let mut d = Draft::new(owner, current);
        d.keep(current, &format!("{SONG}&si=secret"), "First choice")
            .unwrap();
        assert!(d.preview_labels(current).is_none());
        d.show_preview(current);
        assert_eq!(d.preview_labels(current).unwrap(), ["First choice"]);
        assert!(d.preview_labels(Some(uuid::Uuid::from_u128(8))).is_none());
        d.keep(current, ARTIST, "Another").unwrap();
        assert!(d.preview_labels(current).is_none());
        d.show_preview(current);
        assert_eq!(
            d.preview_labels(current).unwrap(),
            ["First choice", "Another"]
        );
        assert!(d.restrict(None));
        assert!(d.preview_labels(current).is_none());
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
