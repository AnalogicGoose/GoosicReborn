//! Window geometry, independent of GTK. Proportions follow the macOS reference in `UI_DESIGN.md`:
//! a 212-224px docked sidebar, 320px inspector, and a centered 740px maximum floating player capsule.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub narrow: bool,
    pub sidebar: i32,
    pub panel: i32,
    pub left: i32,
    pub right: i32,
    pub player_left: i32,
    pub player_width: i32,
    pub stacked_player: bool,
}

pub fn window(width: i32, sidebar: bool, panel: bool) -> Layout {
    let width = width.max(480);
    let narrow = width < 820;
    let sidebar_width = if width >= 1200 { 220 } else { 212 };
    let panel_width = if width >= 1200 { 320 } else { 300 };
    let left = if sidebar && !narrow { sidebar_width } else { 0 };
    let right = if panel && !narrow { panel_width } else { 0 };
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
        for width in [480, 600, 819, 820, 1100, 1200, 1600] {
            for sidebar in [false, true] {
                for panel in [false, true] {
                    let layout = window(width, sidebar, panel);
                    assert!(layout.player_left >= 20);
                    assert!(layout.player_left + layout.player_width <= width - 20);
                    assert!(layout.player_width >= 384);
                    if layout.narrow {
                        assert_eq!((layout.left, layout.right), (0, 0));
                    }
                }
            }
        }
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
