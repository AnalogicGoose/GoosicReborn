//! Where the full player puts the cover, the controls and the lyrics or Up Next.
//!
//! The cover starts at the window's top leading corner and has no frame: past its middle it
//! dissolves into the artwork's colours, and the controls stand over its foot. With nothing beside
//! it the cover is in the middle. Drawing that is native work; these are numbers, and macOS asks for
//! them through `goosic-shell-support-ffi`. GPUI fits the artwork inside the same column with
//! [`fitted_cover`] so the window buttons and track name stay clear.

/// The part of the window's width the cover takes beside lyrics or Up Next.
const COVER_PART: f64 = 0.47;
/// How much of the cover's edge the controls stand over.
const OVERLAP: f64 = 0.07;

/// How far past the cover's edge its colours carry on, as a part of its width.
const CONTINUES: f64 = 0.6;

/// The places of the full player's parts, in the units of the window's size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Layout {
    pub cover_x: f64,
    pub cover_width: f64,
    pub cover_height: f64,
    pub controls_x: f64,
    pub controls_y: f64,
    pub controls_width: f64,
    pub pane_x: f64,
    pub pane_width: f64,
    /// How far past the cover its own colours carry on before the backdrop's take over.
    pub continues: f64,
}

/// `aspect` is the cover's width over its height, `controls` the height of the controls, and
/// `opened` how far the lyrics or Up Next have come in, from 0 to 1.
pub fn layout(width: f64, height: f64, aspect: f64, controls: f64, opened: f64) -> Layout {
    let foot = (height * 0.06).clamp(28., 72.);
    let lowest = height - foot - controls;
    let edge = (width * COVER_PART).min(lowest / (1. - OVERLAP)).max(240.);
    // A wide video is as wide and shorter. A tall picture is cropped to the square.
    let cover_height = edge / aspect.max(1.);
    let highest = cover_height - edge * OVERLAP;
    let margin = (edge * 0.085).clamp(28., 72.);
    let cover_x = (width - edge) / 2. * (1. - opened.clamp(0., 1.));
    let pane_x = edge + (width * 0.03).clamp(24., 96.);
    Layout {
        cover_x,
        cover_width: edge,
        cover_height,
        controls_x: cover_x + margin,
        // Between the cover and the window's foot when there is room to spare.
        controls_y: highest.min(lowest) + (lowest - highest).max(0.) / 2.,
        controls_width: edge - margin * 2.,
        pane_x,
        pane_width: (width - pane_x - (width * 0.03).clamp(24., 96.)).max(0.),
        continues: edge * CONTINUES,
    }
}

/// The visible artwork inside the player column, in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Centre the full picture above the transport, following the column as the pane opens.
/// Only the feathered foot may overlap the track name. Keep the top clear of the window
/// buttons even when the cover fills the width of its column.
pub fn fitted_cover(center_x: f64, column_width: f64, controls_y: f64, aspect: f64) -> Cover {
    const TOP: f64 = 36.;
    let aspect = if aspect.is_finite() && aspect > 0. {
        aspect
    } else {
        1.
    };
    let available = (controls_y - TOP).max(0.);
    let overlap = (available.min(column_width) * 0.04).min(20.);
    let height = (available + overlap).min(column_width / aspect);
    let width = height * aspect;
    Cover {
        x: center_x - width / 2.,
        y: TOP + (available - height).max(0.) / 2.,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_artwork_clears_the_window_buttons_and_controls_at_every_shape() {
        for (width, height) in [(1280., 800.), (860., 560.), (900., 1200.), (1920., 1080.)] {
            for aspect in [1., 16. / 9., 9. / 16., 3., 1. / 3.] {
                for opened in [0., 0.5, 1.] {
                    let at = layout(width, height, aspect, 222., opened);
                    let center = at.controls_x + at.controls_width / 2.;
                    let art = fitted_cover(center, at.cover_width, at.controls_y, aspect);
                    assert!((art.x + art.width / 2. - center).abs() < 1e-9);
                    assert!(art.x >= -1e-9 && art.y >= 36.);
                    assert!(art.y + art.height <= at.controls_y + 20. + 1e-9);
                    assert!((art.width / art.height - aspect).abs() < 1e-9);
                    assert!((art.width - at.cover_width).abs() < 1e-9 || art.y == 36.);
                    if opened == 1. {
                        assert!(art.x + art.width < at.pane_x);
                    }
                }
            }
        }
    }

    #[test]
    fn the_controls_stand_over_the_foot_of_the_cover_and_inside_the_window() {
        for (width, height) in [(1280., 800.), (1000., 750.), (1920., 1080.), (900., 560.)] {
            let at = layout(width, height, 1., 230., 1.);
            assert_eq!(at.cover_x, 0.);
            assert_eq!(at.cover_width, at.cover_height);
            assert!(at.controls_y + 230. <= height - 28. + 1e-9, "{width}");
            assert!(at.controls_x + at.controls_width <= at.cover_width);
            assert!(at.pane_x >= at.cover_width && at.pane_x + at.pane_width <= width);
        }
        let at = layout(1000., 750., 1., 230., 1.);
        assert_eq!((at.cover_width, at.controls_y), (470., 456.05));
    }

    #[test]
    fn a_cover_alone_is_in_the_middle() {
        let at = layout(1280., 800., 1., 230., 0.);
        assert!((at.cover_x * 2. + at.cover_width - 1280.).abs() < 1e-9);
        let half = layout(1280., 800., 1., 230., 0.5);
        assert!((half.cover_x * 2. - at.cover_x).abs() < 1e-9);
    }

    #[test]
    fn a_video_keeps_its_shape_and_the_controls_move_up_to_it() {
        let song = layout(1280., 800., 1., 230., 1.);
        let video = layout(1280., 800., 16. / 9., 230., 1.);
        assert_eq!(video.cover_width, song.cover_width);
        assert!((video.cover_height - video.cover_width * 9. / 16.).abs() < 1e-9);
        assert!(video.controls_y < song.controls_y);
        assert!(video.controls_y > video.cover_height * 0.8);
    }
}
