//! GPUI's foreground follows the space actually occupied by the secondary pane.
//! Keep the shared split layout unchanged for other shells.

use goosic_shell_support::immersive::{self, Cover, Layout};

pub(super) struct Placement {
    pub cover: Cover,
    pub controls_x: f64,
    pub controls_y: f64,
    pub controls_width: f64,
    pub split: Layout,
}

/// `opened` is the progress of a real side-by-side pane. It is zero when there is
/// no pane or when the lyrics/queue take the cover's place above the transport.
pub(super) fn arrange(
    width: f64,
    height: f64,
    aspect: f64,
    controls: f64,
    opened: f64,
) -> Placement {
    let split = immersive::layout(width, height, aspect, controls, 1.);
    // One centered layout for every window width. In particular an artwork-only
    // view must not reserve the lyrics column as it crosses the wide breakpoint.
    let center_width = (width - 64.).min(420.);
    let center_x = (width - center_width) / 2.;
    let center_y = height - controls - 76.;
    let opened = opened.clamp(0., 1.);
    let follows = |center: f64, side: f64| {
        if opened == 0. {
            center
        } else if opened == 1. {
            side
        } else {
            center + (side - center) * opened
        }
    };
    let controls_x = follows(center_x, split.controls_x);
    let controls_y = follows(center_y, split.controls_y);
    let controls_width = follows(center_width, split.controls_width);
    let cover = immersive::fitted_cover(
        controls_x + controls_width / 2.,
        follows(width, split.cover_width),
        controls_y,
        aspect,
    );
    Placement {
        cover,
        controls_x,
        controls_y,
        controls_width,
        split,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTROLS: f64 = 222.;

    #[test]
    fn artwork_only_does_not_shrink_at_the_split_breakpoint() {
        for aspect in [1., 16. / 9., 2. / 3.] {
            for height in [560., 800., 1200.] {
                let narrow = arrange(859., height, aspect, CONTROLS, 0.);
                let wide = arrange(860., height, aspect, CONTROLS, 0.);
                assert!((wide.cover.width - narrow.cover.width).abs() <= 1.);
                assert!((wide.cover.height - narrow.cover.height).abs() <= 1.);
                assert_eq!(wide.controls_y, narrow.controls_y);
                assert_eq!(wide.controls_width, narrow.controls_width);
            }
        }
    }

    #[test]
    fn picture_and_controls_share_the_same_center_throughout_opening() {
        for (width, height) in [(860., 560.), (860., 1200.), (1280., 800.), (1920., 1080.)] {
            for aspect in [1., 16. / 9., 2. / 3.] {
                for progress in [0., 0.25, 0.5, 0.75, 1.] {
                    let p = arrange(width, height, aspect, CONTROLS, progress);
                    assert!((p.cover.width / p.cover.height - aspect).abs() < 1e-9);
                    assert!(
                        (p.cover.x + p.cover.width / 2. - (p.controls_x + p.controls_width / 2.))
                            .abs()
                            < 1e-9
                    );
                    assert!(p.cover.y >= 36.);
                    assert!(p.cover.x >= -1e-9 && p.cover.x + p.cover.width <= width + 1e-9);
                    assert!(p.cover.y + p.cover.height <= p.controls_y + 20. + 1e-9);
                    assert!(p.controls_y + CONTROLS <= height - 28. + 1e-9);
                    // The full transport needs four 48-point buttons and a 60-point play.
                    assert!(p.controls_width >= 4. * 48. + 60.);
                    if progress == 1. {
                        assert_eq!(p.controls_x, p.split.controls_x);
                        assert!((p.controls_y - p.split.controls_y).abs() < 1e-9);
                        assert!(p.cover.x + p.cover.width < p.split.pane_x);
                    }
                }
            }
        }
    }
}
