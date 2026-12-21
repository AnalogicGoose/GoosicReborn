//! Adaptive desktop geometry in logical pixels, from WinUI Presentation/WindowLayout.cs.
//! The GPUI kit owns the appearance of the controls placed in these bounds.

pub const MINIMUM_WIDTH: f32 = 552.;
pub const MINIMUM_HEIGHT: f32 = 560.;
pub const RAIL_WIDTH: f32 = 64.;
pub const PANEL_GAP: f32 = 8.;
pub const PLAYER_CLEARANCE: f32 = 20.;
pub const PLAYER_MAX_WIDTH: f32 = 740.;
pub const PLAYER_MIN_WIDTH: f32 = 420.;
pub const SINGLE_ROW_MIN_WIDTH: f32 = 540.;
pub const DOCKED_FROM: f32 = 1008.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidthClass {
    Narrow,
    Medium,
    Wide,
}

pub fn classify(width: f32) -> WidthClass {
    if width < 820. {
        WidthClass::Narrow
    } else if width < 1200. {
        WidthClass::Medium
    } else {
        WidthClass::Wide
    }
}

pub fn sidebar_width(width: f32) -> f32 {
    match classify(width) {
        WidthClass::Narrow => (width - 32.).clamp(220., 280.),
        WidthClass::Medium => 236.,
        WidthClass::Wide => 280.,
    }
}

pub fn side_panel_width(width: f32) -> f32 {
    match classify(width) {
        WidthClass::Narrow => (width - 24.).clamp(280., 340.),
        WidthClass::Wide => 360.,
        WidthClass::Medium => {
            // From 820 to 880, a full 340-point panel would clip the transport.
            let reserved = RAIL_WIDTH + 2. * PANEL_GAP + 2. * PLAYER_CLEARANCE + PLAYER_MIN_WIDTH;
            (width - reserved).clamp(280., 340.)
        }
    }
}

pub fn side_panel_inset(width: f32, visible: bool) -> f32 {
    if visible && classify(width) != WidthClass::Narrow {
        side_panel_width(width) + PANEL_GAP
    } else {
        0.
    }
}

pub fn sidebar_docks(width: f32, right_inset: f32) -> bool {
    width >= DOCKED_FROM
        && width - sidebar_width(width) - right_inset - 2. * PLAYER_CLEARANCE >= PLAYER_MIN_WIDTH
}

pub fn sidebar_expanded_after_resize(was_docked: bool, now_docked: bool, expanded: bool) -> bool {
    if was_docked == now_docked {
        expanded
    } else {
        now_docked
    }
}

pub fn navigation_inset(docked: bool, expanded: bool, expanded_width: f32) -> f32 {
    if docked && expanded {
        expanded_width
    } else {
        RAIL_WIDTH + PANEL_GAP
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerPlacement {
    pub left: f32,
    pub width: f32,
    pub two_rows: bool,
}

/// Centre on the page without the right panel. Shift left only as far as necessary.
pub fn player_placement(width: f32, left_inset: f32, right_inset: f32) -> PlayerPlacement {
    let nearest = left_inset + PLAYER_CLEARANCE;
    let farthest = width - right_inset - PLAYER_CLEARANCE;
    let available = (farthest - nearest).clamp(0., PLAYER_MAX_WIDTH);
    let home = (left_inset + width - available) / 2.;
    PlayerPlacement {
        left: nearest.max(home.min(farthest - available)),
        width: available,
        two_rows: available < SINGLE_ROW_MIN_WIDTH,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breakpoints_and_resize_preserve_manual_choices() {
        for (width, class, sidebar) in [
            (819.9, WidthClass::Narrow, 280.),
            (820., WidthClass::Medium, 236.),
            (1199.9, WidthClass::Medium, 236.),
            (1200., WidthClass::Wide, 280.),
        ] {
            assert_eq!(classify(width), class);
            assert_eq!(sidebar_width(width), sidebar);
        }
        assert!(!sidebar_docks(1007.9, 0.));
        assert!(sidebar_docks(1008., 0.));
        assert!(!sidebar_docks(1008., side_panel_inset(1008., true)));
        for choice in [false, true] {
            for docked in [false, true] {
                assert_eq!(
                    sidebar_expanded_after_resize(docked, docked, choice),
                    choice
                );
                assert_eq!(
                    sidebar_expanded_after_resize(!docked, docked, choice),
                    docked
                );
            }
        }
    }

    #[test]
    fn step_aside_before_shrinking() {
        assert_eq!(
            player_placement(2000., 288., 368.),
            player_placement(2000., 288., 0.)
        );
        assert_eq!(
            player_placement(1500., 288., 368.),
            PlayerPlacement {
                left: 372.,
                width: 740.,
                two_rows: false
            }
        );
        assert_eq!(
            player_placement(1250., 244., 348.),
            PlayerPlacement {
                left: 264.,
                width: 618.,
                two_rows: false
            }
        );
        assert!(player_placement(579.9, 0., 0.).two_rows);
        assert!(!player_placement(580., 0., 0.).two_rows);
        assert_eq!(player_placement(100., 72., 348.).width, 0.);
    }

    #[test]
    fn every_supported_width_keeps_the_transport_inside_both_edges() {
        assert_eq!(side_panel_inset(819.9, true), 0.);
        assert_eq!(side_panel_inset(820., true), 288.);
        assert_eq!(side_panel_inset(850., true), 318.);
        assert_eq!(side_panel_inset(880., true), 348.);
        for width in MINIMUM_WIDTH as u32..=2400 {
            let width = width as f32;
            for visible in [false, true] {
                let right = side_panel_inset(width, visible);
                let docked = sidebar_docks(width, right);
                for expanded in [false, true] {
                    let left = navigation_inset(docked, expanded, sidebar_width(width));
                    let pill = player_placement(width, left, right);
                    assert!(pill.width >= PLAYER_MIN_WIDTH, "width {width}");
                    assert!(pill.left >= left + PLAYER_CLEARANCE);
                    assert!(pill.left + pill.width <= width - right - PLAYER_CLEARANCE);
                }
            }
        }
    }
}
