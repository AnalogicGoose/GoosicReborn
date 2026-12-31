//! Where the full player puts the cover, the controls and the lyrics or Up Next.
//!
//! The cover starts at the window's top leading corner and has no frame: past its middle it
//! dissolves into the artwork's colours, and the controls stand over its foot. With nothing beside
//! it the cover is in the middle. Drawing that is native work; these are numbers, and macOS asks for
//! them through `goosic-shell-support-ffi`. GPUI has a layout of its own, [`stage`], in which the
//! cover and the controls are one group in the middle of their half of the window.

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

/// Where everything in GPUI's full player stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub cover: Cover,
    pub controls_x: f64,
    pub controls_y: f64,
    pub controls_width: f64,
    pub pane_x: f64,
    pub pane_width: f64,
}

/// The cover and the controls under it are one group, in the middle of the window's leading half
/// beside something and of the whole window alone, as in Music on the Mac. The controls are as wide
/// as the cover. A picture is always shown whole: a video is wider and shorter, a portrait narrower.
///
/// `aspect` is the cover's width over its height, `controls` the height of the controls, and
/// `opened` how far the lyrics or Up Next have come in, from 0 to 1.
pub fn stage(width: f64, height: f64, aspect: f64, controls: f64, opened: f64) -> Stage {
    /// A square cover's side, as a part of the window's width beside something and of its height.
    const PART: (f64, f64) = (0.31, 0.55);
    /// The most of the window's width a video takes, beside something and alone.
    const VIDEO: (f64, f64) = (0.42, 0.6);
    /// Between the cover and the controls.
    const GAP: f64 = 18.;
    /// Clear of the buttons in the window's corners.
    const MARGIN: f64 = 56.;
    /// Four 48-point buttons and one of 60.
    const NARROWEST: f64 = 252.;
    /// Where the words begin, as a part of the window's width, and what is left beside them.
    const WORDS: f64 = 0.515;
    const BESIDE_WORDS: f64 = 24.;
    let aspect = if aspect.is_finite() && aspect > 0. {
        aspect
    } else {
        1.
    };
    let room = height - 2. * MARGIN - GAP - controls;
    let group = |side: f64, widest: f64| {
        let side = side.min(room).max(NARROWEST.min(width));
        let wide = (side * aspect).min(if aspect > 1. { widest.max(side) } else { side });
        (wide, wide / aspect, wide.max(side))
    };
    let alone = group(
        (height * PART.1).min(width - 48.),
        (width * VIDEO.1).min(width - 48.),
    );
    let beside = group((width * PART.0).min(height * PART.1), width * VIDEO.0);
    let opened = opened.clamp(0., 1.);
    let between = |alone: f64, beside: f64| {
        if opened == 1. {
            beside
        } else {
            alone + (beside - alone) * opened
        }
    };
    let middle = between(width / 2., width / 4.);
    let (wide, tall) = (between(alone.0, beside.0), between(alone.1, beside.1));
    let controls_width = between(alone.2, beside.2);
    let top = ((height - tall - GAP - controls) / 2.).max(0.);
    let pane_x = width * WORDS;
    Stage {
        cover: Cover {
            x: middle - wide / 2.,
            y: top,
            width: wide,
            height: tall,
        },
        controls_x: middle - controls_width / 2.,
        controls_y: top + tall + GAP,
        controls_width,
        pane_x,
        pane_width: (width - pane_x - BESIDE_WORDS).max(0.),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cover_and_the_controls_are_one_group_in_the_middle_of_their_half() {
        const CONTROLS: f64 = 168.;
        for (width, height) in [
            (1280., 800.),
            (860., 560.),
            (900., 1200.),
            (552., 560.),
            (1920., 1080.),
        ] {
            for aspect in [1., 16. / 9., 9. / 16., 3., 1. / 3.] {
                for opened in [0., 0.25, 0.5, 1.] {
                    // Nothing opens beside the cover in a narrower window.
                    if opened > 0. && width < 860. {
                        continue;
                    }
                    let at = stage(width, height, aspect, CONTROLS, opened);
                    let case = format!("{width}x{height} {aspect} {opened}: {at:?}");
                    let middle = width / 2. - width / 4. * opened;
                    assert!((at.cover.x + at.cover.width / 2. - middle).abs() < 1e-9);
                    assert!((at.controls_x + at.controls_width / 2. - middle).abs() < 1e-9);
                    assert!(at.cover.x >= 0. && at.controls_x >= 0., "{case}");
                    // As much room above the cover as below the controls, and the buttons in the
                    // window's corners are clear of both.
                    let below = height - at.controls_y - CONTROLS;
                    assert!((at.cover.y - below).abs() < 1e-9, "{case}");
                    assert!(at.cover.y >= 55., "{case}");
                    assert!(at.controls_y > at.cover.y + at.cover.height, "{case}");
                    assert!(at.controls_width >= at.cover.width && at.controls_width >= 252.);
                    if opened == 0. || opened == 1. {
                        let shape = at.cover.width / at.cover.height;
                        assert!((shape - aspect).abs() < 1e-9, "{case}");
                    }
                    if opened == 1. {
                        assert!(at.controls_x + at.controls_width < at.pane_x, "{case}");
                        assert!(at.pane_x + at.pane_width < width, "{case}");
                    }
                }
            }
        }
        // With nothing beside it, it is no smaller for the width at which something could be.
        let of = |width| stage(width, 800., 1., CONTROLS, 0.).cover.width;
        assert_eq!(of(859.), of(860.));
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
