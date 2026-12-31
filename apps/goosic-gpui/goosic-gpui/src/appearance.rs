//! The theme a window is drawn with: the system's light or dark unless the listener chose one, how
//! tinted glass is, and the motion and transparency they asked for.

use goosic_gpui_kit::tokens::Generation;
use goosic_gpui_kit::Theme;
use goosic_protocol::SettingsSnapshot;
use gpui::{App, Window, WindowAppearance};

use crate::accessibility::System;
use crate::power::Power;
use crate::preferences::Preferences;

/// Whether the system shows this window dark.
pub fn system_dark(window: &Window) -> bool {
    matches!(
        window.appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

pub fn theme(system_dark: bool, settings: Option<&SettingsSnapshot>, cx: &App) -> Theme {
    // GOOSIC_KIT_DARK=0 or 1 holds one appearance for development.
    let held = std::env::var("GOOSIC_KIT_DARK").ok();
    let dark = is_dark(
        held.as_deref(),
        settings.map_or("system", |settings| settings.theme.as_str()),
        system_dark,
    );
    let preferences = Preferences::get(cx);
    let mut theme = Theme::new(dark)
        .with_glass_tint(glass_tint(cx))
        .with_glass_generation(preferences.glass_style.generation());
    // The system and the listener's own switches each only ask for more.
    let system = System::get(cx);
    theme.reduce_motion =
        system.reduce_motion || settings.is_some_and(|settings| settings.reduce_motion);
    theme.reduce_transparency = system.reduce_transparency || preferences.reduce_transparency;
    theme.increase_contrast = system.increase_contrast;
    theme.performance = preferences
        .performance_mode
        .is_active(Power::get(cx).source);
    theme
}

/// Has the system draw its own parts of the windows as the listener chose: the window buttons, and
/// the panels it opens. Without this a light window has the buttons of a dark one while the system is
/// dark. It follows the system again when that is what was chosen.
pub fn dress_windows(settings: Option<&SettingsSnapshot>, cx: &App) {
    let held = std::env::var("GOOSIC_KIT_DARK").ok();
    let chosen = settings.map_or("system", |settings| settings.theme.as_str());
    cx.set_window_appearance(forced(held.as_deref(), chosen));
}

/// The appearance that is not the system's to decide.
fn forced(held: Option<&str>, chosen: &str) -> Option<WindowAppearance> {
    let (if_dark, if_light) = (is_dark(held, chosen, true), is_dark(held, chosen, false));
    (if_dark == if_light).then_some(if if_dark {
        WindowAppearance::Dark
    } else {
        WindowAppearance::Light
    })
}

fn is_dark(held: Option<&str>, chosen: &str, system: bool) -> bool {
    match (held, chosen) {
        (Some(held), _) => held == "1",
        (_, "dark") => true,
        (_, "light") => false,
        _ => system,
    }
}

/// Settles who draws the glass, and shows the Windows shell on a Mac while a developer asks for it.
/// Leaving debug mode ends that.
pub fn preview_windows(cx: &App) {
    let kept = Preferences::get(cx);
    let on = kept.debug_mode && kept.windows_preview;
    if on && cfg!(target_os = "macos") {
        crate::fonts::add_for_preview(cx);
    }
    goosic_gpui_kit::system::preview_windows(on);
    // AppKit has only the glass of the system it comes with.
    let own = kept.glass_style.generation() != Generation::Os27;
    goosic_gpui_kit::system::draw_own_glass(own);
}

/// The theme again, after a preference it is made of has changed.
pub fn changed(cx: &mut App) {
    preview_windows(cx);
    let old = cx.global::<Theme>();
    let mut theme = Theme::new(old.dark)
        .with_glass_tint(glass_tint(cx))
        .with_glass_generation(Preferences::get(cx).glass_style.generation());
    theme.reduce_motion = old.reduce_motion;
    theme.increase_contrast = old.increase_contrast;
    theme.reduce_transparency =
        System::get(cx).reduce_transparency || Preferences::get(cx).reduce_transparency;
    theme.performance = Preferences::get(cx)
        .performance_mode
        .is_active(Power::get(cx).source);
    cx.set_global(theme);
    cx.refresh_windows();
}

/// The Liquid Glass slider's position. Windows and Linux have no system slider, so Goosic's own
/// Settings page holds it. `GOOSIC_GLASS_TINT=0.5` sets it for development.
pub fn glass_tint(cx: &App) -> f32 {
    let held = std::env::var("GOOSIC_GLASS_TINT").ok();
    held.and_then(|text| parse_tint(&text))
        .or(Preferences::get(cx).glass_tint)
        .or_else(|| system_glass_tint().and_then(|text| parse_tint(&text)))
        .unwrap_or(0.5)
}

fn parse_tint(text: &str) -> Option<f32> {
    let tint: f32 = text.trim().parse().ok()?;
    tint.is_finite().then(|| tint.clamp(0., 1.))
}

/// macOS keeps its slider in the global preferences. The GPUI shell runs on a Mac only for
/// development, where following it makes the two shells comparable.
#[cfg(target_os = "macos")]
fn system_glass_tint() -> Option<String> {
    static READ: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    READ.get_or_init(|| {
        let output = std::process::Command::new("/usr/bin/defaults")
            .args(["read", "-g", "NSGlassTintAmount"])
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    })
    .clone()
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

    #[test]
    fn a_chosen_theme_is_the_windows_too_and_the_system_has_the_rest() {
        assert_eq!(forced(None, "light"), Some(WindowAppearance::Light));
        assert_eq!(forced(None, "dark"), Some(WindowAppearance::Dark));
        assert_eq!(forced(None, "system"), None);
        assert_eq!(forced(Some("0"), "dark"), Some(WindowAppearance::Light));
    }

    #[gpui::test]
    fn the_system_can_only_ask_for_more(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            Preferences::hold(cx);
            let plain = theme(true, None, cx);
            assert!(!plain.reduce_motion && !plain.reduce_transparency);
            cx.set_global(System {
                reduce_motion: true,
                reduce_transparency: true,
                increase_contrast: true,
            });
            let asked = theme(true, None, cx);
            assert!(asked.reduce_motion && asked.reduce_transparency && asked.increase_contrast);
            // Moving the glass slider makes the theme again, and loses none of it.
            cx.set_global(asked);
            changed(cx);
            let again = cx.global::<Theme>();
            assert!(again.reduce_motion && again.reduce_transparency && again.increase_contrast);
        });
    }

    #[gpui::test]
    fn performance_mode_follows_auto_off_and_on_with_power_source(cx: &mut gpui::TestAppContext) {
        use crate::power::PowerSource;
        use crate::preferences::PerformanceMode;

        cx.update(|cx| {
            Preferences::hold(cx);
            cx.set_global(Power {
                source: PowerSource::Ac,
            });
            let plain = theme(true, None, cx);
            assert!(!plain.performance);
            cx.set_global(plain);

            // Auto activates on battery and turns back off on AC.
            cx.set_global(Power {
                source: PowerSource::Battery,
            });
            changed(cx);
            assert!(cx.global::<Theme>().performance);
            assert!(theme(false, None, cx).performance);

            // Off stays off even on battery.
            Preferences::change(cx, |kept| kept.performance_mode = PerformanceMode::Off);
            changed(cx);
            assert!(!cx.global::<Theme>().performance);

            // On stays on even on AC.
            cx.set_global(Power {
                source: PowerSource::Ac,
            });
            Preferences::change(cx, |kept| kept.performance_mode = PerformanceMode::On);
            changed(cx);
            assert!(cx.global::<Theme>().performance);
            assert!(theme(false, None, cx).performance);
        });
    }

    #[gpui::test]
    fn native_low_power_auto_preserves_accessibility_and_manual_overrides(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::power::PowerSource;
        use crate::preferences::PerformanceMode;
        cx.update(|cx| {
            Preferences::hold(cx);
            cx.set_global(System {
                reduce_motion: true,
                reduce_transparency: true,
                increase_contrast: true,
            });
            cx.set_global(theme(true, None, cx));
            for (mode, source, active) in [
                (PerformanceMode::Auto, PowerSource::SystemLowPower, true),
                (PerformanceMode::Auto, PowerSource::SystemNormal, false),
                (PerformanceMode::On, PowerSource::SystemNormal, true),
                (PerformanceMode::Off, PowerSource::SystemLowPower, false),
            ] {
                Preferences::change(cx, |p| p.performance_mode = mode);
                cx.set_global(Power { source });
                changed(cx);
                let theme = cx.global::<Theme>();
                assert_eq!(theme.performance, active);
                assert!(
                    theme.reduce_motion && theme.reduce_transparency && theme.increase_contrast
                );
            }
        });
    }

    #[test]
    fn a_chosen_appearance_wins_over_the_systems() {
        assert!(is_dark(None, "dark", false));
        assert!(!is_dark(None, "light", true));
        assert!(is_dark(None, "system", true) && !is_dark(None, "system", false));
        assert!(!is_dark(Some("0"), "dark", true));
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn the_windows_preview_lasts_while_debug_mode_does(cx: &mut gpui::TestAppContext) {
        use crate::shortcuts::hint;
        let set = |cx: &mut App, debug: bool, preview: bool| {
            Preferences::change(cx, |kept| {
                kept.debug_mode = debug;
                kept.windows_preview = preview;
            });
            preview_windows(cx);
            hint("K")
        };
        cx.update(|cx| {
            Preferences::hold(cx);
            assert_eq!(set(cx, false, true), "\u{2318}K");
            assert_eq!(set(cx, true, true), "Ctrl+K");
            assert_eq!(goosic_gpui_kit::ui_font(), "AG Pro");
            assert_eq!(set(cx, true, false), "\u{2318}K");
        });
    }

    #[gpui::test]
    fn the_glass_of_ios_26_is_sparkglass_and_keeps_the_macs_ways(cx: &mut gpui::TestAppContext) {
        use crate::preferences::GlassStyle;
        cx.update(|cx| {
            Preferences::hold(cx);
            cx.set_global(theme(false, None, cx));
            for style in [GlassStyle::Os26Clear, GlassStyle::Os26Tinted] {
                Preferences::change(cx, |kept| kept.glass_style = style);
                changed(cx);
                assert_eq!(cx.global::<Theme>().glass_generation, style.generation());
                assert_eq!(theme(true, None, cx).glass_generation, style.generation());
                assert!(!gpui::native_glass());
                assert_eq!(goosic_gpui_kit::system::mac(), cfg!(target_os = "macos"));
            }
            Preferences::change(cx, |kept| kept.glass_style = GlassStyle::Os27);
            changed(cx);
            assert_eq!(cx.global::<Theme>().glass_generation, Generation::Os27);
        });
    }
}
