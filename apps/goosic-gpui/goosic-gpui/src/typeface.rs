//! The family Goosic writes its words in: the platform's UI font (docs/UI_DESIGN.md).
//!
//! GPUI's `.SystemUIFont` is San Francisco on the Mac and the system's message font on Windows. On
//! Linux it names IBM Plex Sans, a font Zed ships and Goosic does not, so every window fell through
//! GPUI's fallback list (Helvetica, Segoe UI, Ubuntu and so on) to whichever of those happened to be
//! installed, never the desktop's own. There the family comes from fontconfig's sans-serif, which
//! is what the desktop and its other apps are set to.

use gpui::SharedString;

/// GPUI's name for the system's UI font.
const SYSTEM: &str = ".SystemUIFont";

/// The UI font's family, looked up once.
pub fn ui() -> SharedString {
    static FAMILY: std::sync::OnceLock<SharedString> = std::sync::OnceLock::new();
    FAMILY.get_or_init(|| chosen(desktop())).clone()
}

/// The desktop's family where one was found, and GPUI's system font otherwise.
fn chosen(found: Option<String>) -> SharedString {
    found
        .map(|family| family.trim().to_owned())
        .filter(|family| !family.is_empty() && !family.starts_with('.'))
        .map_or_else(|| SYSTEM.into(), SharedString::from)
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn desktop() -> Option<String> {
    use font_kit::family_name::FamilyName;
    use font_kit::properties::Properties;
    use font_kit::source::SystemSource;

    let found = SystemSource::new()
        .select_best_match(&[FamilyName::SansSerif], &Properties::new())
        .ok()?
        .load()
        .ok()?
        .family_name();
    log::info!("UI font: {found}");
    Some(found)
}

/// GPUI already knows the system's UI font here.
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
fn desktop() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_family_the_desktop_names_is_used() {
        assert_eq!(chosen(Some("Inter".into())), "Inter");
        assert_eq!(chosen(Some(" Adwaita Sans ".into())), "Adwaita Sans");
    }

    #[test]
    fn with_nothing_found_the_system_font_stays() {
        assert_eq!(chosen(None), SYSTEM);
        assert_eq!(chosen(Some("  ".into())), SYSTEM);
        assert_eq!(chosen(Some(".Hidden".into())), SYSTEM);
    }

    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    #[test]
    fn the_mac_and_windows_keep_gpuis_own_system_font() {
        assert_eq!(ui(), SYSTEM);
    }
}
