//! Ordered, on-device shortcuts for one verified listening profile. Owned playlists keep their
//! legacy IDs-only representation; explicitly pinned public albums/artists have a bounded display
//! title as well. No picture URL, account ID, history or catalog response is persisted here.
use crate::{bridge::GUEST_PROFILE_ID, navigation::EntityReference};
use goosic_protocol::AccountsSnapshot;
use serde::{ser::SerializeStruct, Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Bound both the persisted list and the physical size of the navigation rail.
pub const LIMIT: usize = 30;
pub const MAX_TITLE_CHARS: usize = 160;
pub const MAX_TITLE_BYTES: usize = 512;
const MAX_PICTURE_BYTES: usize = 2048;

fn identifier(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// The library and playlist pages may name the same list with or without a browse prefix.
pub fn playlist_key(id: &str) -> Option<&str> {
    let id = id.strip_prefix("VL").unwrap_or(id);
    (id != "LM" && identifier(id)).then_some(id)
}

/// A browse identity, not a display name or URL. Its type is part of its identity.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PinKey {
    Playlist(String),
    Album(String),
    Artist(String),
}

impl PinKey {
    pub fn playlist(id: &str) -> Option<Self> {
        playlist_key(id).map(|id| Self::Playlist(id.into()))
    }

    /// Only album browse IDs that the catalog recognizes, not playlist/video IDs.
    pub fn album(id: &str) -> Option<Self> {
        (id.starts_with("MPRE") && id.len() > 4 && identifier(id)).then(|| Self::Album(id.into()))
    }

    /// A public channel ID. MPLA-prefixed account-specific saved-track views are not equivalent
    /// to the public artist page and must never be silently converted into that page.
    pub fn artist(id: &str) -> Option<Self> {
        (id.starts_with("UC") && id.len() == 24 && identifier(id)).then(|| Self::Artist(id.into()))
    }

    /// Called with an authoritative catalog target, never inferred from a title, song or URL.
    pub fn entity(entity: &EntityReference) -> Option<Self> {
        match entity {
            EntityReference::Playlist(id) => Self::playlist(id),
            EntityReference::Album(id) => Self::album(id),
            EntityReference::Artist(id) => Self::artist(id),
            EntityReference::Category(_) => None,
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Playlist(id) | Self::Album(id) | Self::Artist(id) => id,
        }
    }

    pub fn to_entity(&self) -> EntityReference {
        match self {
            Self::Playlist(id) => EntityReference::Playlist(id.clone()),
            Self::Album(id) => EntityReference::Album(id.clone()),
            Self::Artist(id) => EntityReference::Artist(id.clone()),
        }
    }

    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::Playlist(_) => "Playlist",
            Self::Album(_) => "Album",
            Self::Artist(_) => "Artist",
        }
    }

    fn checked(&self) -> Option<Self> {
        match self {
            Self::Playlist(id) => Self::playlist(id),
            Self::Album(id) => Self::album(id),
            Self::Artist(id) => Self::artist(id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub key: PinKey,
    /// A public display label only for a chosen album/artist. Playlist titles still come from
    /// the current owned library, and the label never participates in target identity.
    pub title: Option<String>,
    /// Where the public cover of a chosen album or artist is. A playlist's comes from the library.
    pub picture: Option<String>,
}

impl Pin {
    pub fn new(key: PinKey, title: &str) -> Option<Self> {
        let key = key.checked()?;
        let title = match &key {
            PinKey::Playlist(_) => None,
            PinKey::Album(_) | PinKey::Artist(_) => {
                let title = title.trim();
                if title.is_empty()
                    || title.len() > MAX_TITLE_BYTES
                    || title.chars().count() > MAX_TITLE_CHARS
                    || title.chars().any(char::is_control)
                {
                    return None;
                }
                Some(title.into())
            }
        };
        Some(Self {
            key,
            title,
            picture: None,
        })
    }

    /// With the cover the listener saw when choosing it, if it is one that may be shown.
    pub fn with_picture(mut self, picture: Option<&str>) -> Self {
        let public = !matches!(self.key, PinKey::Playlist(_));
        self.picture = picture
            .filter(|url| public && url.len() <= MAX_PICTURE_BYTES)
            .filter(|url| crate::artwork::is_allowed(url))
            .map(Into::into);
        self
    }

    /// Checked again, for a pin that was put together elsewhere.
    fn checked(&self) -> Option<Self> {
        let pin = Self::new(self.key.clone(), self.title.as_deref().unwrap_or_default())?;
        Some(pin.with_picture(self.picture.as_deref()))
    }

    /// Legacy string entries are intentionally untouched on disk. Tagged public entries have
    /// no meaning to older versions: a downgrade ignores them and saving from that old app
    /// drops them, but preserves the legacy playlist IDs and their relative order.
    fn from_wire(value: &serde_json::Value) -> Option<Self> {
        if let Some(id) = value.as_str() {
            return Self::new(PinKey::playlist(id)?, "");
        }
        let id = value.get("id")?.as_str()?;
        let key = match value.get("kind")?.as_str()? {
            "album" => PinKey::album(id)?,
            "artist" => PinKey::artist(id)?,
            _ => return None,
        };
        let picture = value.get("picture").and_then(|url| url.as_str());
        Some(Self::new(key, value.get("title")?.as_str()?)?.with_picture(picture))
    }
}

impl Serialize for Pin {
    fn serialize<S: Serializer>(&self, writer: S) -> Result<S::Ok, S::Error> {
        let kind = match &self.key {
            PinKey::Playlist(_) => return writer.serialize_str(self.key.id()),
            PinKey::Album(_) => "album",
            PinKey::Artist(_) => "artist",
        };
        let fields = if self.picture.is_some() { 4 } else { 3 };
        let mut pin = writer.serialize_struct("PublicPin", fields)?;
        pin.serialize_field("kind", kind)?;
        pin.serialize_field("id", self.key.id())?;
        pin.serialize_field("title", &self.title)?;
        if let Some(picture) = &self.picture {
            pin.serialize_field("picture", picture)?;
        }
        pin.end()
    }
}

/// Memory-only authority for a live pin action. An opaque account identity and epoch fence stale
/// menus, editor rows and callbacks even if contradictory metadata reuses the same profile UUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinScope {
    pub profile: Uuid,
    pub epoch: u64,
    pub account_id: String,
}

impl PinScope {
    /// The profile must come from the shell's verified currently open WebView profile; never
    /// derive that side of the check from the saved preference or an account snapshot alone.
    pub fn confirmed(snapshot: &AccountsSnapshot, profile: Option<Uuid>) -> Option<Self> {
        let profile = profile.filter(|id| *id != GUEST_PROFILE_ID)?;
        let account_id = snapshot
            .active_account_id
            .as_ref()
            .filter(|id| !id.is_empty())?;
        let profile_id = profile.to_string();
        // A contradictory/duplicated active account or profile is not reliable authority.
        let mut matches = snapshot
            .accounts
            .iter()
            .filter(|account| account.id == *account_id || account.webkit_profile_id == profile_id);
        let account = matches.next()?;
        if matches.next().is_some()
            || account.id != *account_id
            || account.webkit_profile_id != profile_id
        {
            return None;
        }
        Some(Self {
            profile,
            epoch: snapshot.epoch,
            account_id: account_id.clone(),
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SidebarPins(BTreeMap<Uuid, Vec<Pin>>);

impl SidebarPins {
    pub fn list(&self, profile: Uuid) -> &[Pin] {
        self.0.get(&profile).map_or(&[], Vec::as_slice)
    }

    pub fn contains_key(&self, profile: Uuid, key: &PinKey) -> bool {
        key.checked()
            .is_some_and(|key| self.list(profile).iter().any(|pin| pin.key == key))
    }

    /// Refuse malformed direct callers, duplicates and guest pins at the persistence boundary.
    pub fn insert(&mut self, profile: Uuid, pin: Pin) -> bool {
        if profile == GUEST_PROFILE_ID {
            return false;
        }
        let Some(pin) = pin.checked() else {
            return false;
        };
        let current = self.list(profile);
        if current.iter().any(|one| one.key == pin.key) || current.len() >= LIMIT {
            return false;
        }
        self.0.entry(profile).or_default().push(pin);
        true
    }

    /// A saved shortcut is removable by exact identity even when its live page or playlist
    /// is unavailable. Calling code still has to verify the current account at the action.
    pub fn remove(&mut self, profile: Uuid, key: &PinKey) -> bool {
        let Some(key) = key.checked() else {
            return false;
        };
        let Some(items) = self.0.get_mut(&profile) else {
            return false;
        };
        let before = items.len();
        items.retain(|pin| pin.key != key);
        let changed = items.len() != before;
        if items.is_empty() {
            self.0.remove(&profile);
        }
        changed
    }

    /// Swap two visible rows by identity, not by an index from a prior account or library.
    /// Saved but currently unavailable items are not moved.
    pub fn swap_keys(&mut self, profile: Uuid, first: &PinKey, second: &PinKey) -> bool {
        let (Some(first), Some(second)) = (first.checked(), second.checked()) else {
            return false;
        };
        let Some(list) = self.0.get_mut(&profile) else {
            return false;
        };
        let (Some(a), Some(b)) = (
            list.iter().position(|x| x.key == first),
            list.iter().position(|x| x.key == second),
        ) else {
            return false;
        };
        if a == b {
            return false;
        }
        list.swap(a, b);
        true
    }

    /// Puts a pin in the place of `target`, adding it if it is new. Without a target a new pin goes
    /// last, and one that is there already stays where it is.
    pub fn place(&mut self, profile: Uuid, pin: Pin, target: Option<&PinKey>) -> bool {
        let position =
            |pins: &Self, key: &PinKey| pins.list(profile).iter().position(|one| &one.key == key);
        let to = target.and_then(|key| position(self, key));
        let (from, added) = match position(self, &pin.key) {
            Some(from) => (from, false),
            None if self.insert(profile, pin) => (self.list(profile).len() - 1, true),
            None => return false,
        };
        let (Some(to), Some(list)) = (to, self.0.get_mut(&profile)) else {
            return added;
        };
        if from == to {
            return added;
        }
        let pin = list.remove(from);
        list.insert(to, pin);
        true
    }

    // Keep the legacy playlist-only convenience API for existing callers.
    pub fn contains(&self, profile: Uuid, id: &str) -> bool {
        PinKey::playlist(id).is_some_and(|key| self.contains_key(profile, &key))
    }

    pub fn set(&mut self, profile: Uuid, id: &str, pinned: bool) -> bool {
        let Some(key) = PinKey::playlist(id) else {
            return false;
        };
        if pinned {
            Pin::new(key, "").is_some_and(|pin| self.insert(profile, pin))
        } else {
            self.remove(profile, &key)
        }
    }

    pub fn swap(&mut self, profile: Uuid, first: &str, second: &str) -> bool {
        let (Some(first), Some(second)) = (PinKey::playlist(first), PinKey::playlist(second))
        else {
            return false;
        };
        self.swap_keys(profile, &first, &second)
    }

    pub fn clear(&mut self, profile: Uuid) {
        self.0.remove(&profile);
    }
}

impl Serialize for SidebarPins {
    fn serialize<S: Serializer>(&self, writer: S) -> Result<S::Ok, S::Error> {
        writer.collect_map(
            self.0
                .iter()
                .map(|(profile, list)| (profile.to_string(), list)),
        )
    }
}

impl<'de> Deserialize<'de> for SidebarPins {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = serde_json::Value::deserialize(d)?;
        let mut pins = Self::default();
        if let Some(profiles) = raw.as_object() {
            for (key, list) in profiles {
                let Ok(profile) = key.parse::<Uuid>() else {
                    continue;
                };
                if profile.to_string() != *key || profile == GUEST_PROFILE_ID {
                    continue;
                }
                if let Some(list) = list.as_array() {
                    for pin in list.iter().filter_map(Pin::from_wire) {
                        if pins.list(profile).len() == LIMIT {
                            break;
                        }
                        pins.insert(profile, pin);
                    }
                }
            }
        }
        Ok(pins)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_protocol::AccountSummary;
    use serde_json::json;

    const ARTIST: &str = "UC0000000000000000000001";

    fn keys(pins: &SidebarPins, owner: Uuid) -> Vec<PinKey> {
        pins.list(owner).iter().map(|pin| pin.key.clone()).collect()
    }
    fn album(id: &str) -> PinKey {
        PinKey::album(id).unwrap()
    }
    fn artist() -> PinKey {
        PinKey::artist(ARTIST).unwrap()
    }
    fn playlist(id: &str) -> PinKey {
        PinKey::playlist(id).unwrap()
    }

    #[test]
    fn a_playlist_pin_preserves_legacy_order_and_is_scoped() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let mut pins = SidebarPins::default();
        assert!(pins.set(a, "VLPL_first", true));
        assert!(!pins.set(a, "PL_first", true));
        assert!(!pins.set(a, "VLLM", true));
        assert!(!pins.set(a, "https://example.invalid/private", true));
        assert!(pins.set(a, "second", true));
        assert!(pins.set(b, "second", true));
        assert!(!pins.contains(b, "PL_first"));
        assert!(pins.swap(a, "second", "VLPL_first"));
        assert_eq!(keys(&pins, a), [playlist("second"), playlist("PL_first")]);
        assert!(!pins.swap(b, "second", "PL_first"));
        assert!(pins.set(a, "VLPL_first", false));
        assert_eq!(
            serde_json::to_value(&pins).unwrap(),
            json!({a.to_string():["second"],b.to_string():["second"]})
        );
        pins.clear(a);
        assert!(pins.list(a).is_empty());
        assert_eq!(keys(&pins, b), [playlist("second")]);
        assert_eq!(
            serde_json::from_value::<SidebarPins>(serde_json::to_value(&pins).unwrap()).unwrap(),
            pins
        );
    }

    #[test]
    fn a_dropped_pin_takes_the_place_it_was_dropped_on() {
        let a = Uuid::from_u128(9);
        let mut pins = SidebarPins::default();
        for id in ["one", "two", "three"] {
            assert!(pins.set(a, id, true));
        }
        let pin = |key: PinKey| Pin::new(key, "Title").unwrap();
        let [one, two, three] = ["one", "two", "three"].map(playlist);
        assert!(pins.place(a, pin(one.clone()), Some(&three)));
        assert_eq!(keys(&pins, a), [two.clone(), three.clone(), one.clone()]);
        assert!(pins.place(a, pin(one.clone()), Some(&two)));
        assert_eq!(keys(&pins, a), [one.clone(), two.clone(), three.clone()]);
        assert!(pins.place(a, pin(album("MPREnew")), Some(&two)));
        assert!(pins.place(a, pin(artist()), None));
        let order = [one.clone(), album("MPREnew"), two, three, artist()];
        assert_eq!(keys(&pins, a), order);
        // Neither onto itself nor onto nothing does one that is there move.
        assert!(!pins.place(a, pin(one.clone()), Some(&one)));
        assert!(!pins.place(a, pin(one), None));
        assert!(!pins.place(a, pin(artist()), None));
        assert_eq!(keys(&pins, a), order);
        assert!(!pins.place(GUEST_PROFILE_ID, pin(artist()), None));
    }

    #[test]
    fn a_public_pin_keeps_a_cover_that_may_be_shown() {
        const COVER: &str = "https://lh3.googleusercontent.com/cover=w60-h60";
        let pin = |url| {
            Pin::new(album("MPREcover"), "Title")
                .unwrap()
                .with_picture(Some(url))
        };
        let kept = pin(COVER);
        assert_eq!(kept.picture.as_deref(), Some(COVER));
        assert_eq!(pin("https://example.invalid/cover").picture, None);
        let own = Pin::new(playlist("mine"), "").unwrap();
        assert_eq!(own.with_picture(Some(COVER)).picture, None);
        let mut pins = SidebarPins::default();
        assert!(pins.insert(Uuid::from_u128(9), kept));
        let saved = serde_json::to_value(&pins).unwrap();
        assert_eq!(serde_json::from_value::<SidebarPins>(saved).unwrap(), pins);
    }

    #[test]
    fn mixed_pins_keep_typed_identity_not_title_or_another_profiles_order() {
        let (a, b) = (Uuid::from_u128(3), Uuid::from_u128(4));
        let mut pins = SidebarPins::default();
        let album = album("MPREb_fixture");
        let artist = artist();
        // The historical playlist syntax accepts overlapping raw opaque IDs; the type matters.
        let playlist = playlist("MPREb_fixture");
        assert!(pins.insert(a, Pin::new(playlist.clone(), "Never saved").unwrap()));
        assert!(pins.insert(a, Pin::new(album.clone(), "Shared title").unwrap()));
        assert!(pins.insert(a, Pin::new(artist.clone(), "Shared title").unwrap()));
        assert!(!pins.insert(a, Pin::new(album.clone(), "Changed title").unwrap()));
        assert!(pins.insert(b, Pin::new(artist.clone(), "Other title").unwrap()));
        assert!(!pins.contains_key(b, &album));
        assert!(pins.swap_keys(a, &playlist, &artist));
        assert_eq!(
            keys(&pins, a),
            [artist.clone(), album.clone(), playlist.clone()]
        );
        assert_eq!(keys(&pins, b), [artist.clone()]);
        assert!(pins.remove(a, &album));
        assert!(!pins.remove(b, &album));
        assert_eq!(keys(&pins, a), [artist.clone(), playlist]);
        assert_eq!(artist.to_entity(), EntityReference::Artist(ARTIST.into()));
        let saved = serde_json::to_value(&pins).unwrap();
        assert_eq!(
            saved,
            json!({
                a.to_string():[{"kind":"artist","id":ARTIST,"title":"Shared title"},"MPREb_fixture"],
                b.to_string():[{"kind":"artist","id":ARTIST,"title":"Other title"}]
            })
        );
        assert_eq!(serde_json::from_value::<SidebarPins>(saved).unwrap(), pins);
        pins.clear(a);
        assert!(pins.list(a).is_empty());
        assert_eq!(keys(&pins, b), [artist]);
    }

    #[test]
    fn migration_preserves_legacy_strings_and_skips_malformed_mixed_entries() {
        let a = Uuid::from_u128(5);
        let mut raw = vec![
            json!(null),
            json!("../bad"),
            json!("VLPL_first"),
            json!({"kind":"album","id":"MPREb_one","title":"One"}),
            json!("PL_first"),
            json!({"kind":"unknown","id":ARTIST,"title":"Not recognized"}),
            json!({"kind":"album","id":"https://example.invalid/private","title":"Wrong"}),
            json!({"kind":"artist","id":"MPLAUC0000000000000000000001","title":"Saved tracks"}),
            json!({"kind":"album","id":"MPREb_two","title":"Bad\nTitle"}),
            json!({"kind":"artist","id":ARTIST,"title":" Artist "}),
        ];
        raw.extend(
            (0..50)
                .map(|i| json!({"kind":"album","id":format!("MPREb_{i}"),"title":i.to_string()})),
        );
        let pins: SidebarPins = serde_json::from_value(json!({
            a.to_string():raw,
            "bad-owner":["PL_wrong"],
            GUEST_PROFILE_ID.to_string():["PL_guest"]
        }))
        .unwrap();
        assert_eq!(pins.list(a).len(), LIMIT);
        assert_eq!(
            &keys(&pins, a)[..3],
            [playlist("PL_first"), album("MPREb_one"), artist()]
        );
        assert_eq!(pins.list(a)[2].title.as_deref(), Some("Artist"));
        assert!(!pins.contains_key(a, &album("MPREb_49")));
        assert!(pins.list(GUEST_PROFILE_ID).is_empty());
        assert_eq!(
            serde_json::from_str::<SidebarPins>("null").unwrap(),
            SidebarPins::default()
        );
    }

    #[test]
    fn public_pin_titles_and_browse_ids_must_be_valid_at_insert() {
        assert!(PinKey::artist("UCfixture").is_none());
        assert!(PinKey::artist(&format!("MPLA{ARTIST}")).is_none());
        assert!(PinKey::album("OLAKPL_not_an_album_browse_id").is_none());
        assert!(PinKey::album("MPRE").is_none());
        assert!(PinKey::album("MPREb_x\u{1f}escaped").is_none());
        assert!(PinKey::album(&format!("MPRE{}", "a".repeat(125))).is_none());
        assert!(PinKey::entity(&EntityReference::Category("MPREb_x".into())).is_none());
        let key = album("MPREb_fixture");
        assert!(Pin::new(key.clone(), "").is_none());
        assert!(Pin::new(key.clone(), "bad\nlabel").is_none());
        assert!(Pin::new(key.clone(), &"a".repeat(MAX_TITLE_CHARS + 1)).is_none());
        assert!(Pin::new(key.clone(), &"🎵".repeat(129)).is_none());
        assert!(Pin::new(key.clone(), "A public album").is_some());
        let mut pins = SidebarPins::default();
        assert!(!pins.insert(GUEST_PROFILE_ID, Pin::new(key.clone(), "Title").unwrap()));
        assert!(!pins.insert(
            Uuid::from_u128(6),
            Pin {
                key: PinKey::Album("bogus".into()),
                title: Some("Fake".into()),
                picture: None,
            }
        ));
        assert!(!pins.insert(
            Uuid::from_u128(6),
            Pin {
                key,
                title: None,
                picture: None
            }
        ));
    }

    fn account(id: &str, profile: Uuid) -> AccountSummary {
        AccountSummary {
            id: id.into(),
            webkit_profile_id: profile.to_string(),
            display_name: "Fixture".into(),
            email: None,
            channel: None,
            avatar_url: None,
        }
    }

    #[test]
    fn scope_fails_closed_and_fences_same_profile_contradictory_accounts() {
        let a = Uuid::from_u128(7);
        let b = Uuid::from_u128(8);
        let mut snapshot = AccountsSnapshot::default();
        assert!(PinScope::confirmed(&snapshot, Some(GUEST_PROFILE_ID)).is_none());
        snapshot.epoch = 1;
        snapshot.active_account_id = Some("alpha".into());
        snapshot.accounts = vec![account("alpha", a), account("beta", b)];
        assert!(PinScope::confirmed(&snapshot, None).is_none());
        assert!(PinScope::confirmed(&snapshot, Some(b)).is_none());
        assert!(PinScope::confirmed(&snapshot, Some(GUEST_PROFILE_ID)).is_none());
        let before = PinScope::confirmed(&snapshot, Some(a)).unwrap();
        assert_eq!(before.profile, a);
        assert_eq!(before.epoch, 1);
        snapshot.accounts.push(account("duplicate", a));
        assert!(PinScope::confirmed(&snapshot, Some(a)).is_none());
        snapshot.accounts.pop();
        snapshot.accounts.push(account("alpha", b));
        assert!(PinScope::confirmed(&snapshot, Some(a)).is_none());
        snapshot.accounts.pop();
        snapshot.epoch += 1;
        assert_ne!(PinScope::confirmed(&snapshot, Some(a)).unwrap(), before);
        snapshot.epoch = 1;
        snapshot.accounts[0] = account("new", a);
        snapshot.active_account_id = Some("new".into());
        assert_ne!(PinScope::confirmed(&snapshot, Some(a)).unwrap(), before);
    }
}
