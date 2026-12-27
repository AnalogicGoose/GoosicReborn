//! Stable sidebar destination identity and device-local visibility rules.
//! Presentation owns labels, icons and navigation; hiding a row never changes the current route.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// Fixed destinations may be projected, but can never be put in the hidden set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarDestination {
    Search,
    Home,
    Settings,
    Explore,
    Charts,
    MoodsAndGenres,
    NewReleases,
    LikedMusic,
    Artists,
    Albums,
    History,
    ListenLater,
    AllPlaylists,
}

impl SidebarDestination {
    /// The edit controls follow the same order as the default sidebar.
    pub const HIDEABLE: [Self; 10] = [
        Self::Explore,
        Self::Charts,
        Self::MoodsAndGenres,
        Self::NewReleases,
        Self::LikedMusic,
        Self::Artists,
        Self::Albums,
        Self::History,
        Self::ListenLater,
        Self::AllPlaylists,
    ];

    /// Stable persisted keys, matching WinUI's existing destination tags rather than labels.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::Home => "home",
            Self::Settings => "settings",
            Self::Explore => "explore",
            Self::Charts => "charts",
            Self::MoodsAndGenres => "moodsAndGenres",
            Self::NewReleases => "newReleases",
            Self::LikedMusic => "liked",
            Self::Artists => "library:FEmusic_library_corpus_track_artists",
            Self::Albums => "library:FEmusic_liked_albums",
            Self::History => "history",
            Self::ListenLater => "listenLater",
            Self::AllPlaylists => "library:FEmusic_liked_playlists",
        }
    }

    pub fn hideable(self) -> bool {
        Self::HIDEABLE.contains(&self)
    }
}

/// A bounded hidden set, in canonical sidebar order when serialized.
/// Empty (the default) preserves the existing layout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SidebarVisibility(u16);

impl SidebarVisibility {
    fn bit(destination: SidebarDestination) -> u16 {
        SidebarDestination::HIDEABLE
            .iter()
            .position(|&item| item == destination)
            .map_or(0, |index| 1 << index)
    }

    pub fn shown(self, destination: SidebarDestination) -> bool {
        self.0 & Self::bit(destination) == 0
    }

    pub fn set_shown(&mut self, destination: SidebarDestination, shown: bool) {
        let bit = Self::bit(destination);
        if shown {
            self.0 &= !bit;
        } else {
            self.0 |= bit;
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The same ordered projection is used for every form of the sidebar.
    /// Entries not represented by a fixed destination (e.g. an account's own playlist) remain
    /// visible; visibility preferences store no account or playlist identifiers.
    pub fn visible_group<'a, T: 'a>(
        self,
        entries: &'a [T],
        destination: impl Fn(&T) -> Option<SidebarDestination>,
    ) -> impl Iterator<Item = &'a T> {
        entries
            .iter()
            .filter(move |entry| destination(entry).is_none_or(|key| self.shown(key)))
    }
}

impl Serialize for SidebarVisibility {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            SidebarDestination::HIDEABLE
                .iter()
                .filter(|&&item| !self.shown(item))
                .map(|item| item.key()),
        )
    }
}

impl<'de> Deserialize<'de> for SidebarVisibility {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let mut hidden = Self::default();
        // A malformed field restores just this preference. Mixed arrays keep the known keys.
        if let Value::Array(items) = value {
            for item in items.iter().filter_map(Value::as_str) {
                if let Some(key) = SidebarDestination::HIDEABLE
                    .into_iter()
                    .find(|key| key.key() == item)
                {
                    hidden.set_shown(key, false);
                }
            }
        }
        Ok(hidden)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SidebarDestination::*;

    #[test]
    fn default_reset_and_fixed_destinations_are_safe() {
        let mut visibility = SidebarVisibility::default();
        for key in SidebarDestination::HIDEABLE {
            assert!(visibility.shown(key));
            visibility.set_shown(key, false);
            assert!(!visibility.shown(key));
        }
        for key in [Search, Home, Settings] {
            visibility.set_shown(key, false);
            assert!(visibility.shown(key));
        }
        visibility.reset();
        assert_eq!(visibility, SidebarVisibility::default());
    }

    #[test]
    fn persisted_keys_are_normalized_without_discarding_other_preferences() {
        #[derive(Deserialize, Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Preferences {
            debug_mode: bool,
            #[serde(default)]
            hidden_sidebar_items: SidebarVisibility,
        }

        let parse = |raw| serde_json::from_str::<Preferences>(raw).unwrap();
        let prefs = parse(
            r#"{"debugMode":true,"hiddenSidebarItems":["history","charts","charts","home","settings","Explore",4,{},null,"future"]}"#,
        );
        assert!(prefs.debug_mode);
        assert!(!prefs.hidden_sidebar_items.shown(Charts));
        assert!(!prefs.hidden_sidebar_items.shown(History));
        assert!(prefs.hidden_sidebar_items.shown(Explore));
        assert_eq!(
            serde_json::to_value(&prefs).unwrap()["hiddenSidebarItems"],
            serde_json::json!(["charts", "history"])
        );
        let saved = serde_json::to_string(&prefs).unwrap();
        assert_eq!(
            parse(&saved).hidden_sidebar_items,
            prefs.hidden_sidebar_items
        );
        for raw in [
            r#"{"debugMode":true}"#,
            r#"{"debugMode":true,"hiddenSidebarItems":null}"#,
            r#"{"debugMode":true,"hiddenSidebarItems":{"charts":true}}"#,
            r#"{"debugMode":true,"hiddenSidebarItems":"charts"}"#,
        ] {
            let prefs = parse(raw);
            assert!(prefs.debug_mode);
            assert_eq!(prefs.hidden_sidebar_items, SidebarVisibility::default());
        }
    }

    #[test]
    fn projection_keeps_order_and_omits_empty_headings_in_every_form() {
        let groups: &[&[Option<SidebarDestination>]] = &[
            &[Some(Search), Some(Home)],
            &[
                Some(Explore),
                Some(Charts),
                Some(MoodsAndGenres),
                Some(NewReleases),
            ],
            &[Some(LikedMusic), Some(Artists), Some(Albums), Some(History)],
            &[Some(AllPlaylists), None], // an account playlist remains visible
        ];
        let mut visibility = SidebarVisibility::default();
        for key in SidebarDestination::HIDEABLE {
            visibility.set_shown(key, false);
        }
        visibility.set_shown(Albums, true);
        let expanded: Vec<Vec<_>> = groups
            .iter()
            .map(|group| {
                visibility
                    .visible_group(group, |key| *key)
                    .copied()
                    .collect::<Vec<_>>()
            })
            .filter(|group| !group.is_empty())
            .collect();
        assert_eq!(
            expanded,
            vec![
                vec![Some(Search), Some(Home)],
                vec![Some(Albums)],
                vec![None]
            ]
        );
        assert_eq!(
            expanded.into_iter().flatten().collect::<Vec<_>>(),
            [Some(Search), Some(Home), Some(Albums), None]
        );
    }
}
