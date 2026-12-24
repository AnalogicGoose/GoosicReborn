//! Bundled UI fonts for platforms where GPUI's `.SystemUIFont` (`IBM Plex Sans` on Linux) is not
//! installed by default. macOS keeps San Francisco (`.AppleSystemUIFont`) and Windows keeps its
//! DirectWrite system font.

use std::borrow::Cow;

use gpui::App;

const BUNDLED_FONTS: [&[u8]; 5] = [
    include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Bold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Italic.ttf"),
];

/// Registers bundled fonts with GPUI's text system before any window opens.
pub fn install(cx: &App) {
    if let Err(error) = cx.text_system().add_fonts(bundled()) {
        log::warn!("failed to load bundled fonts: {error:#}");
    }
}

fn bundled() -> Vec<Cow<'static, [u8]>> {
    BUNDLED_FONTS
        .iter()
        .map(|bytes| Cow::Borrowed(*bytes))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_fonts_are_valid_truetype_files() {
        let fonts = bundled();
        assert_eq!(fonts.len(), 5);
        for bytes in fonts {
            assert!(bytes.len() > 100_000, "unexpectedly small font payload");
            assert_eq!(
                &bytes[..4],
                &[0x00, 0x01, 0x00, 0x00],
                "expected TrueType sfnt header"
            );
        }
    }

    #[gpui::test]
    fn install_registers_bundled_fonts_without_error(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| install(cx));
    }
}
