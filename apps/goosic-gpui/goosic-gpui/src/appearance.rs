//! The theme a window starts with: light or dark from the window, and how tinted glass is.

use goosic_gpui_kit::Theme;
use gpui::{Window, WindowAppearance};

/// The theme for `window` as the system shows it now.
pub fn theme(window: &Window) -> Theme {
    // GOOSIC_KIT_DARK=0 or 1 holds one appearance for development.
    let dark = match std::env::var("GOOSIC_KIT_DARK").as_deref() {
        Ok(held) => held == "1",
        Err(_) => matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    };
    match glass_tint() {
        Some(tint) => Theme::new(dark).with_glass_tint(tint),
        None => Theme::new(dark),
    }
}

/// The Liquid Glass slider's position, or nothing when it was never moved.
///
/// TODO(contract C2): Windows and Linux have no system slider, so Goosic's own Settings page will
/// hold it, as the GTK shell's does; until settings are connected they keep the middle default.
/// `GOOSIC_GLASS_TINT=0.5` sets it for development.
pub fn glass_tint() -> Option<f32> {
    std::env::var("GOOSIC_GLASS_TINT")
        .ok()
        .or_else(system_glass_tint)
        .and_then(|text| parse_tint(&text))
}

fn parse_tint(text: &str) -> Option<f32> {
    let tint: f32 = text.trim().parse().ok()?;
    tint.is_finite().then(|| tint.clamp(0., 1.))
}

/// macOS keeps its slider in the global preferences. The GPUI shell runs on a Mac only for
/// development, where following it makes the two shells comparable.
#[cfg(target_os = "macos")]
fn system_glass_tint() -> Option<String> {
    let output = std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "NSGlassTintAmount"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(not(target_os = "macos"))]
fn system_glass_tint() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tint_is_a_number_in_range_or_nothing() {
        assert_eq!(parse_tint("0.471464\n"), Some(0.471464));
        assert_eq!(parse_tint("4"), Some(1.));
        assert_eq!(parse_tint("-1"), Some(0.));
        assert_eq!(parse_tint("NaN"), None);
        assert_eq!(parse_tint("junk"), None);
    }
}
