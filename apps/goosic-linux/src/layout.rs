//! Window geometry, independent of GTK. Proportions follow the macOS reference in `UI_DESIGN.md`:
//! a 212-224px docked sidebar, 320px inspector, and a centered 740px maximum floating player capsule.

/// The width of the sidebar's icon rail, as Windows' `WindowLayout.SidebarRailWidth`.
pub const RAIL_WIDTH: i32 = 64;
/// The gap around the floating rail and its overlay panel.
pub const PANEL_GAP: i32 = 8;
/// The window width from which the sidebar docks as a column beside the page, as Windows'
/// `WindowLayout.DockedSidebarFrom` (WinUI's `NavigationView` Auto breakpoint).
pub const DOCKED_SIDEBAR_FROM: i32 = 1008;
/// The narrowest a page can be beside a docked sidebar before the sidebar folds to its rail.
const PLAYER_TWO_ROW_MINIMUM: i32 = 420;
/// The narrowest layout that still fits: a 480px page beside the rail.
pub const MIN_WIDTH: i32 = 480 + RAIL_WIDTH + PANEL_GAP;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub narrow: bool,
    /// Whether the sidebar is a column beside the page at this width; below it, the sidebar is
    /// the icon rail, and opening it lays the full panel over the page.
    pub docked: bool,
    /// Whether the sidebar shows as the icon rail.
    pub rail: bool,
    pub sidebar: i32,
    pub panel: i32,
    pub left: i32,
    pub right: i32,
    pub player_left: i32,
    pub player_width: i32,
    pub stacked_player: bool,
}

/// Whether the sidebar docks beside the page, as Windows' `WindowLayout.SidebarDocks`: from the
/// docking width, and only while the page beside it keeps room for the player's two rows.
pub fn docks(width: i32, sidebar: i32, right: i32) -> bool {
    width >= DOCKED_SIDEBAR_FROM && width - sidebar - right - 40 >= PLAYER_TWO_ROW_MINIMUM
}

/// Whether the sidebar is open after a resize, as Windows' `SidebarExpandedAfterResize`: the
/// listener's choice holds on either side of the breakpoint, and crossing it restores that side's
/// default, docked open and the rail closed.
pub fn expanded_after_resize(was_docked: bool, now_docked: bool, expanded: bool) -> bool {
    if was_docked == now_docked {
        expanded
    } else {
        now_docked
    }
}

pub fn window(width: i32, sidebar: bool, panel: bool) -> Layout {
    let width = width.max(MIN_WIDTH);
    let narrow = width < 820;
    let sidebar_width = if width >= 1200 { 220 } else { 212 };
    let panel_width = if width >= 1200 { 320 } else { 300 };
    let right = if panel && !narrow { panel_width } else { 0 };
    let docked = docks(width, sidebar_width, right);
    let rail = !sidebar;
    // The sidebar floats in from the window's edge. Docked and open, the page starts beside it;
    // otherwise the page starts beside the rail, and an open sidebar below the breakpoint floats
    // over the page instead of pushing it.
    let left = PANEL_GAP
        + if docked && sidebar {
            sidebar_width
        } else {
            RAIL_WIDTH
        };
    // When both panels leave too little room, the right inspector floats over the page.
    let right = if width - left - right < 440 { 0 } else { right };
    let available = width - left - right - 40;
    let player_width = available.min(740);
    // Center the floating capsule within the visible content region (between sidebar and inspector).
    let content_center = left + (width - left - right) / 2;
    let player_left = (content_center - player_width / 2)
        .min(width - right - 20 - player_width)
        .max(left + 20);
    Layout {
        narrow,
        docked,
        rail,
        sidebar: sidebar_width,
        panel: panel_width,
        left,
        right,
        player_left,
        player_width,
        stacked_player: player_width < 600,
    }
}

pub fn cover_size(width: i32, height: i32) -> i32 {
    (height - 300).min(width - 80).clamp(0, 440)
}

/// The narrowest the controls under the full player's cover stay usable at.
const PLAYER_COLUMN_MIN: i32 = 300;
/// Beyond this a line of lyrics is too long to read at a glance.
const LYRICS_MAX_WIDTH: i32 = 768;

/// The full player's side-by-side widths: the margin at either side, the gap between the
/// columns, and the cover's and the lyrics' columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FullSplit {
    pub inset: i32,
    pub gutter: i32,
    pub player: i32,
    pub lyrics: i32,
}

/// The Mac's proportions, as Windows' `FullPlayerLayout.Split` states them. The two columns are
/// sized for what they hold and centred as one group, so a wide window gains margin on both sides
/// and the lyrics get room for whole phrases instead of two or three words a line. Lives here
/// until the next shared change carries it to `goosic-shell-support`.
pub fn full_split(width: i32, cover: i32) -> FullSplit {
    let gutter = (width * 7 / 100).clamp(32, 128);
    let inset = (width * 9 / 100).clamp(40, 176);
    let room = (width - 2 * inset - gutter).max(0);
    // The cover's column never takes more than its share from the lyrics on a narrow window.
    let player = cover
        .max(PLAYER_COLUMN_MIN)
        .min(PLAYER_COLUMN_MIN.max(room * 44 / 100))
        .min(room);
    FullSplit {
        inset,
        gutter,
        player,
        lyrics: (room - player).min(LYRICS_MAX_WIDTH),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_overlay_at_narrow_width_and_the_transport_stays_inside() {
        for width in [552, 600, 819, 820, 1007, 1008, 1100, 1200, 1600] {
            for sidebar in [false, true] {
                for panel in [false, true] {
                    let layout = window(width, sidebar, panel);
                    assert!(layout.player_left >= 20);
                    assert!(layout.player_left + layout.player_width <= width - 20);
                    assert!(layout.player_width >= 384);
                    if layout.narrow {
                        assert_eq!(layout.right, 0);
                    }
                    if !(layout.docked && sidebar) {
                        assert_eq!(
                            layout.left,
                            PANEL_GAP + RAIL_WIDTH,
                            "the page starts beside the rail"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_sidebar_folds_to_its_rail_below_the_docking_width() {
        // As Windows: docked from 1008, the rail below it.
        assert!(!window(1007, true, false).docked);
        assert!(window(1008, true, false).docked);
        assert_eq!(
            window(1008, true, false).left,
            220,
            "a floating 212 sidebar and its gap"
        );
        // Open below the breakpoint, the panel floats over the page, which stays beside the rail.
        let overlay = window(900, true, false);
        assert!(!overlay.rail && !overlay.docked);
        assert_eq!(overlay.left, 72);
        let rail = window(1400, false, false);
        assert!(rail.rail);
        assert_eq!(rail.left, 72);
        // An open side panel can leave too little room beside a docked sidebar.
        assert!(docks(1100, 212, 0));
        assert!(!docks(1100, 212, 440));
    }

    #[test]
    fn the_listeners_choice_holds_until_the_window_crosses_the_breakpoint() {
        assert!(!expanded_after_resize(true, true, false));
        assert!(expanded_after_resize(false, false, true));
        assert!(
            expanded_after_resize(false, true, false),
            "growing past it docks the sidebar open"
        );
        assert!(
            !expanded_after_resize(true, false, true),
            "shrinking past it folds it to the rail"
        );
    }

    #[test]
    fn wide_windows_limit_the_pill_and_short_windows_shrink_the_cover() {
        assert_eq!(window(1800, true, true).player_width, 740);
        assert!(window(480, false, false).stacked_player);
        assert_eq!(cover_size(1100, 560), 260);
        assert_eq!(cover_size(1100, 900), 440);
    }

    #[test]
    fn the_full_player_gives_the_lyrics_the_room_the_cover_leaves() {
        // As Windows' FullPlayerLayout.Split: at 1180 wide the lyrics get 497px of 886.
        let split = full_split(1180, 440);
        assert_eq!((split.inset, split.gutter), (106, 82));
        assert_eq!(split.player, 389);
        assert_eq!(split.lyrics, 497);
        // A very wide window caps the line length and keeps the cover's column at its size.
        let wide = full_split(2400, 440);
        assert_eq!(wide.lyrics, 768);
        assert_eq!(wide.player, 440);
        for width in [880, 1000, 1400, 1920] {
            let split = full_split(width, cover_size(width, 900));
            assert!(split.player >= 300);
            assert!(
                2 * split.inset + split.gutter + split.player + split.lyrics <= width,
                "the group fits at {width}"
            );
        }
    }
}
