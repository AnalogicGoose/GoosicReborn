//! The filtered version index for the Changelog. It borrows immutable, bundled notes; the
//! selected entry is the only one whose artwork or document needs to be laid out.

use crate::whats_new::{self, ChangelogFilter, ReleaseChannel, ReleaseNotes};

pub(super) struct Archive {
    pub filter: ChangelogFilter,
    pub visible: Vec<&'static ReleaseNotes>,
    pub selected: usize,
    user_selected: bool,
}

impl Archive {
    pub fn new(filter: ChangelogFilter, preferred: Option<&str>) -> Self {
        let visible = whats_new::filter(whats_new::all(), filter);
        let selected = first(&visible, preferred);
        Self {
            filter,
            visible,
            selected,
            user_selected: false,
        }
    }

    pub fn current(&self) -> Option<&'static ReleaseNotes> {
        self.visible.get(self.selected).copied()
    }

    /// Preserve the selected version if it is still in the new filter. Selecting All from
    /// an experimental release should not swap it out for a stable one.
    pub fn choose_filter(&mut self, filter: ChangelogFilter) -> bool {
        self.user_selected = true;
        if filter == self.filter {
            return false;
        }
        let preferred = self.current().map(|r| r.version.as_str());
        self.visible = whats_new::filter(whats_new::all(), filter);
        self.selected = first(&self.visible, preferred);
        self.filter = filter;
        true
    }

    pub fn choose(&mut self, index: usize) -> bool {
        if index >= self.visible.len() {
            return false;
        }
        self.user_selected = true;
        if self.selected == index {
            return false;
        }
        self.selected = index;
        true
    }

    pub fn channel_arrived(&mut self, filter: ChangelogFilter) -> bool {
        if self.user_selected || filter == self.filter {
            return false;
        }
        *self = Self::new(filter, self.current().map(|r| r.version.as_str()));
        true
    }
}

/// A direct visit opens the newest stable edition even when a newer beta is visible. An exact
/// version from What's New takes precedence. An archive without a stable release stays usable.
fn first(visible: &[&ReleaseNotes], preferred: Option<&str>) -> usize {
    preferred
        .and_then(|v| visible.iter().position(|r| r.version == v))
        .or_else(|| {
            visible
                .iter()
                .position(|r| r.channel == ReleaseChannel::Stable)
        })
        .unwrap_or(0)
}

pub(super) fn key_target(current: usize, count: usize, key: &str) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match key {
        "up" | "left" => current.saturating_sub(1),
        "down" | "right" => current.saturating_add(1).min(last),
        "home" => 0,
        "end" => last,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_visit_features_the_newest_stable_but_explicit_beta_is_preserved() {
        let all = whats_new::all();
        let latest_stable = all
            .iter()
            .find(|r| r.channel == ReleaseChannel::Stable)
            .unwrap();
        let beta = all
            .iter()
            .find(|r| r.channel == ReleaseChannel::Experimental)
            .unwrap();
        let mut a = Archive::new(ChangelogFilter::All, None);
        assert_eq!(a.current(), Some(latest_stable));
        assert!(a.choose_filter(ChangelogFilter::Experimental));
        assert_eq!(a.current(), Some(beta));
        assert!(a.choose_filter(ChangelogFilter::All));
        assert_eq!(a.current(), Some(beta));
        assert_eq!(
            Archive::new(ChangelogFilter::All, Some(&beta.version)).current(),
            Some(beta)
        );
        assert!(a.choose_filter(ChangelogFilter::Stable));
        assert_eq!(a.current(), Some(latest_stable));
        assert!(a
            .visible
            .iter()
            .all(|entry| entry.channel == ReleaseChannel::Stable));
    }

    #[test]
    fn a_late_channel_does_not_overwrite_a_manual_filter_or_release() {
        let mut archive = Archive::new(ChangelogFilter::Stable, None);
        assert!(archive.channel_arrived(ChangelogFilter::All));
        // Never the one already open: that is the newest stable, which may head the list.
        let other = archive.visible.len() - 1;
        assert!(archive.choose(other));
        let chosen = archive.current();
        assert!(!archive.channel_arrived(ChangelogFilter::Stable));
        assert_eq!(archive.current(), chosen);

        let mut same = Archive::new(ChangelogFilter::Stable, None);
        assert!(!same.choose_filter(ChangelogFilter::Stable));
        assert!(!same.channel_arrived(ChangelogFilter::All));
    }

    #[test]
    fn empty_filters_missing_versions_and_navigation_stay_in_bounds() {
        assert_eq!(first(&[], Some("not bundled")), 0);
        assert_eq!(key_target(0, 0, "end"), None);
        assert_eq!(key_target(0, 3, "up"), Some(0));
        assert_eq!(key_target(2, 3, "right"), Some(2));
        assert_eq!(key_target(0, 3, "end"), Some(2));
        assert_eq!(key_target(2, 3, "home"), Some(0));
        assert_eq!(key_target(2, 3, "escape"), None);
        let mut a = Archive::new(ChangelogFilter::All, Some("not bundled"));
        let selected = a.current();
        assert!(!a.choose(usize::MAX));
        assert_eq!(a.current(), selected);
    }
}
