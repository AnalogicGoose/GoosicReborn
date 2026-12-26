//! Curated workspace presets for the *same* main window. No layout owns playback.
use goosic_gpui_kit::Size;
use gpui::Pixels;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceLayout {
    #[default]
    Standard,
    Compact,
}

impl WorkspaceLayout {
    pub fn sidebar_default(self, docked: bool) -> bool {
        self == Self::Standard && docked
    }

    /// Keep videos in their original 16:9 presentation, and never change an album,
    /// artist or playlist's own artwork composition. Compact changes browsing density,
    /// not type, track rows, focus rings or transport hit targets.
    pub fn card_size(self, detail: bool, has_video: bool) -> Pixels {
        if self == Self::Compact && !detail && !has_video {
            Size::COMPACT_CARD
        } else {
            Size::CARD
        }
    }
}

/// The initial presentation of the existing Full Player, independently of browsing density.
/// LastView preserves its in-session pane (including Up Next); it does not persist song state.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FullPlayerStart {
    #[default]
    LastView,
    Artwork,
    Lyrics,
}

impl FullPlayerStart {
    pub const CHOICES: [Self; 3] = [Self::LastView, Self::Artwork, Self::Lyrics];

    pub fn label(self) -> &'static str {
        match self {
            Self::LastView => "Default",
            Self::Artwork => "Artwork",
            Self::Lyrics => "Lyrics",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_gpui_kit::Space;
    use gpui::px;

    #[test]
    fn workspace_layout_is_a_browsing_density_not_a_second_player() {
        let standard = WorkspaceLayout::Standard;
        let compact = WorkspaceLayout::Compact;
        assert!(standard.sidebar_default(true));
        assert!(!compact.sidebar_default(true));
        assert!(!standard.sidebar_default(false) && !compact.sidebar_default(false));
        assert_eq!(standard.card_size(false, false), Size::CARD);
        assert_eq!(compact.card_size(false, false), Size::COMPACT_CARD);
        assert!(Size::COMPACT_CARD >= Size::MIN_HIT_TARGET);
        assert_eq!(compact.card_size(true, false), Size::CARD);
        assert_eq!(compact.card_size(false, true), Size::CARD);
        let across = |preset: WorkspaceLayout| {
            ((px(900.) + Space::CARD_GAP) / (preset.card_size(false, false) + Space::CARD_GAP))
                as usize
        };
        assert!(across(compact) > across(standard));
        assert_eq!(
            serde_json::from_str::<WorkspaceLayout>("\"compact\"").unwrap(),
            compact
        );
    }
}
