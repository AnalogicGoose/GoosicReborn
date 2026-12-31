//! The fonts the shell carries. Windows and Linux are set in AG Pro, Goosic's own cut of Inter
//! (assets/fonts/ag-pro, SIL OFL 1.1); the Mac keeps San Francisco. IBM Plex Sans stays for the
//! pictures made to be shared, and as what GPUI's `.SystemUIFont` means on Linux.

use std::borrow::Cow;

use gpui::{App, AssetSource, SharedString};

const BUNDLED_FONTS: [&[u8]; 5] = [
    include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Bold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSans-Italic.ttf"),
];

/// AG Pro's faces. The Mac registers them only to show what Windows would.
const AG_PRO: &[&[u8]] = &[
    include_bytes!("../assets/fonts/ag-pro/AGPro-Regular.ttf"),
    include_bytes!("../assets/fonts/ag-pro/AGPro-Italic.ttf"),
    include_bytes!("../assets/fonts/ag-pro/AGPro-Medium.ttf"),
    include_bytes!("../assets/fonts/ag-pro/AGPro-SemiBold.ttf"),
    include_bytes!("../assets/fonts/ag-pro/AGPro-Bold.ttf"),
    include_bytes!("../assets/fonts/ag-pro/AGProDisplay-SemiBold.ttf"),
    include_bytes!("../assets/fonts/ag-pro/AGProDisplay-Bold.ttf"),
];

/// Registers bundled fonts with GPUI's text system before any window opens.
pub fn install(cx: &App) {
    if let Err(error) = cx.text_system().add_fonts(bundled()) {
        log::warn!("failed to load bundled fonts: {error:#}");
    }
}

/// Registers what the Windows shell is set in, on a Mac that is about to show it.
pub fn add_for_preview(cx: &App) {
    static ADDED: std::sync::Once = std::sync::Once::new();
    ADDED.call_once(|| {
        let faces = AG_PRO.iter().map(|bytes| Cow::Borrowed(*bytes)).collect();
        if let Err(error) = cx.text_system().add_fonts(faces) {
            log::warn!("failed to load the Windows preview's fonts: {error:#}");
        }
    });
}

/// The faces a picture made to be shared is set in (dialog/taste_poster.rs), so that it looks the
/// same whichever system made it. GPUI's SVG renderer asks its assets for two faces by these fixed
/// names and tells them apart by what is inside, so it is given the two weights the card uses.
pub(crate) struct PosterFonts;

impl AssetSource for PosterFonts {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(match path {
            "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf" => Some(BUNDLED_FONTS[1].into()),
            "fonts/lilex/Lilex-Regular.ttf" => Some(BUNDLED_FONTS[3].into()),
            _ => None,
        })
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

fn bundled() -> Vec<Cow<'static, [u8]>> {
    BUNDLED_FONTS
        .iter()
        .chain(AG_PRO.iter().filter(|_| cfg!(not(target_os = "macos"))))
        .map(|bytes| Cow::Borrowed(*bytes))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_fonts_are_valid_truetype_files() {
        let fonts = bundled();
        let ours = if cfg!(target_os = "macos") { 0 } else { 7 };
        assert_eq!(fonts.len(), 5 + ours);
        for bytes in fonts
            .iter()
            .map(|face| &face[..])
            .chain(AG_PRO.iter().copied())
        {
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
