//! Local reading sizes for the existing lyric column. Playback and source timing never change.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LyricTextSize {
    #[default]
    Standard,
    Large,
    ExtraLarge,
}

impl LyricTextSize {
    pub const CHOICES: [Self; 3] = [Self::Standard, Self::Large, Self::ExtraLarge];

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Large => "Large",
            Self::ExtraLarge => "Extra Large",
        }
    }

    /// The one the button in the lyrics changes to, round again after the largest.
    pub fn next(self) -> Self {
        match self {
            Self::Standard => Self::Large,
            Self::Large => Self::ExtraLarge,
            Self::ExtraLarge => Self::Standard,
        }
    }

    /// Sidebar and mini-player share the compact column; the full player adapts to height.
    /// Standard is the original typography, down to the rounding on shorter windows.
    pub fn points(self, immersive: bool, height: f32) -> f32 {
        let standard = if immersive {
            (height * 0.048).round().clamp(36., 48.)
        } else {
            25.
        };
        let scale = match self {
            Self::Standard => 1.,
            Self::Large => 1.2,
            Self::ExtraLarge => 1.4,
        };
        (standard * scale).round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyric_text_size_preserves_the_default_and_scales_every_presentation() {
        for (immersive, height, expected) in [
            (false, 280., [25., 30., 35.]),
            (false, 154., [25., 30., 35.]),
            (true, 640., [36., 43., 50.]),
            (true, 830., [40., 48., 56.]),
            (true, 1440., [48., 58., 67.]),
        ] {
            assert_eq!(
                LyricTextSize::CHOICES.map(|p| p.points(immersive, height)),
                expected
            );
        }
    }
}
