//! Ordered shortcuts to a listener's own playlists. The device stores only profile UUIDs and
//! playlist IDs: current library data supplies titles and pictures, never the saved preference.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Bound both the persisted list and the physical size of the navigation rail.
pub const LIMIT: usize = 30;

/// The library and playlist pages may name the same list with or without a browse prefix.
pub fn playlist_key(id: &str) -> Option<&str> {
    let id = id.strip_prefix("VL").unwrap_or(id);
    (!id.is_empty()
        && id.len() <= 128
        && id != "LM"
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'))
    .then_some(id)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SidebarPins(BTreeMap<Uuid, Vec<String>>);

impl SidebarPins {
    pub fn list(&self, profile: Uuid) -> &[String] {
        self.0.get(&profile).map_or(&[], Vec::as_slice)
    }

    pub fn contains(&self, profile: Uuid, id: &str) -> bool {
        playlist_key(id).is_some_and(|key| self.list(profile).iter().any(|one| one == key))
    }

    pub fn set(&mut self, profile: Uuid, id: &str, pinned: bool) -> bool {
        let Some(id) = playlist_key(id) else {
            return false;
        };
        let current = self.list(profile);
        if current.iter().any(|x| x == id) == pinned || (pinned && current.len() >= LIMIT) {
            return false;
        }
        if pinned {
            self.0.entry(profile).or_default().push(id.into());
        } else if let Some(items) = self.0.get_mut(&profile) {
            items.retain(|one| one != id);
            if items.is_empty() {
                self.0.remove(&profile);
            }
        }
        true
    }

    /// Swap two visible rows by identity, not by an index from a prior account or library.
    /// Saved but currently unavailable items are not moved.
    pub fn swap(&mut self, profile: Uuid, first: &str, second: &str) -> bool {
        let (Some(first), Some(second)) = (playlist_key(first), playlist_key(second)) else {
            return false;
        };
        let Some(list) = self.0.get_mut(&profile) else {
            return false;
        };
        let (Some(a), Some(b)) = (
            list.iter().position(|x| x == first),
            list.iter().position(|x| x == second),
        ) else {
            return false;
        };
        if a == b {
            return false;
        }
        list.swap(a, b);
        true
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
                if profile.to_string() != *key {
                    continue;
                }
                if let Some(list) = list.as_array() {
                    for id in list.iter().filter_map(|x| x.as_str()) {
                        if pins.list(profile).len() == LIMIT {
                            break;
                        }
                        pins.set(profile, id, true);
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

    #[test]
    fn a_pin_is_ordered_local_deduplicated_and_scoped() {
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
        assert_eq!(pins.list(a), ["second", "PL_first"]);
        assert!(!pins.swap(b, "second", "PL_first"));
        assert!(pins.set(a, "VLPL_first", false));
        pins.clear(a);
        assert!(pins.list(a).is_empty());
        assert_eq!(pins.list(b), ["second"]);
        assert_eq!(
            serde_json::from_value::<SidebarPins>(serde_json::to_value(&pins).unwrap()).unwrap(),
            pins
        );
    }

    #[test]
    fn malformed_and_excess_entries_do_not_poison_good_ones() {
        let a = Uuid::from_u128(3);
        let mut raw = vec![
            serde_json::json!(null),
            serde_json::json!("../bad"),
            serde_json::json!("VLPL_first"),
            serde_json::json!("PL_first"),
        ];
        raw.extend((0..50).map(|i| serde_json::json!(format!("PL{i}"))));
        let pins: SidebarPins =
            serde_json::from_value(serde_json::json!({a.to_string():raw,"bad-owner":["PL_wrong"]}))
                .unwrap();
        assert_eq!(pins.list(a).len(), LIMIT);
        assert_eq!(pins.list(a)[0], "PL_first");
        assert!(!pins.contains(a, "PL49"));
        assert_eq!(
            serde_json::from_str::<SidebarPins>("null").unwrap(),
            SidebarPins::default()
        );
    }
}
