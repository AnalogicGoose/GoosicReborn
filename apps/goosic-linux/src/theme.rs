//! Light, dark, or whatever the desktop says.
//!
//! The shell uses GTK without libadwaita so that it takes each desktop's own theme, which means the
//! choice goes through GTK's own setting rather than a style manager. Since GTK 4.20 that setting
//! is `gtk-interface-color-scheme`. Goosic decides light or dark once, from the desktop's
//! settings portal, and hands GTK that answer rather than its "default": GTK can read the desktop
//! differently (a theme without a dark variant, no portal in a sandbox), and then its menus and
//! dialogs came out light on a dark Goosic. The older `gtk-application-prefer-dark-theme` is
//! deprecated as of 4.20 and is only read, as a last hint.

use goosic_shell_support::navigation::Theme;
use gtk::glib::variant::ToVariant;
use gtk::prelude::WidgetExt;
use gtk::{gio, glib, InterfaceColorScheme};
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    static SYSTEM_DARK: Cell<Option<bool>> = const { Cell::new(None) };
    static SYSTEM_CONTRAST: Cell<bool> = const { Cell::new(false) };
}

type AppearanceUpdate = Rc<dyn Fn(&str, glib::Variant)>;

/// Watch the desktop preference rather than guessing from the GTK theme's name.
pub fn watch_system(changed: impl Fn() + 'static) -> Option<gio::SignalSubscription> {
    let connection = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).ok()?;
    let changed: Rc<dyn Fn()> = Rc::new(changed);
    let update: AppearanceUpdate = Rc::new(move |key, value| {
        if let Some(scheme) = value.get::<u32>() {
            match key {
                "color-scheme" => SYSTEM_DARK.set(match scheme {
                    1 => Some(true),
                    2 => Some(false),
                    _ => None,
                }),
                "contrast" => SYSTEM_CONTRAST.set(scheme == 1),
                _ => return,
            }
            changed();
        }
    });
    let on_signal = update.clone();
    let subscription = connection.subscribe_to_signal(
        Some("org.freedesktop.portal.Desktop"),
        Some("org.freedesktop.portal.Settings"),
        Some("SettingChanged"),
        Some("/org/freedesktop/portal/desktop"),
        Some("org.freedesktop.appearance"),
        gio::DBusSignalFlags::NONE,
        move |signal| {
            if let Some((namespace, key, value)) =
                signal.parameters.get::<(String, String, glib::Variant)>()
            {
                if namespace == "org.freedesktop.appearance" {
                    on_signal(&key, value);
                }
            }
        },
    );
    for key in ["color-scheme", "contrast"] {
        let update = update.clone();
        connection.call(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
            "ReadOne",
            Some(&("org.freedesktop.appearance", key).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            None::<&gio::Cancellable>,
            move |answer| {
                if let Ok(answer) = answer {
                    if let Some((value,)) = answer.get::<(glib::Variant,)>() {
                        update(key, value);
                    }
                }
            },
        );
    }
    Some(subscription)
}

/// Install the shell's surface styles once for the active GTK display.
pub fn install() {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let icons = gtk::IconTheme::for_display(&display);
    if [
        "emote-love-symbolic",
        "chat-message-new-symbolic",
        "web-browser-symbolic",
    ]
    .iter()
    .any(|name| !icons.has_icon(name))
    {
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_icon_theme_name(Some("Adwaita"));
        }
    }
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&format!("{}\n{}", include_str!("ui.css"), glass_menu_css()));
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// The scheme GTK is told to use, so its own menus, popovers and dialogs match Goosic.
pub fn color_scheme(light: bool) -> InterfaceColorScheme {
    if light {
        InterfaceColorScheme::Light
    } else {
        InterfaceColorScheme::Dark
    }
}

/// Whether `theme` comes out light: the choice itself, or for Auto what the desktop says.
pub fn is_light(theme: Theme) -> bool {
    match theme {
        Theme::Light => true,
        Theme::Dark => false,
        Theme::System => system_light(SYSTEM_DARK.get(), gtk::Settings::default().as_ref()),
    }
}

/// The desktop's answer for Auto: the settings portal, else the GTK theme's name, else GTK's
/// own dark preference. Without any of them, light, as GTK's default is.
#[allow(deprecated)]
fn system_light(portal_dark: Option<bool>, settings: Option<&gtk::Settings>) -> bool {
    if let Some(dark) = portal_dark {
        return !dark;
    }
    let Some(settings) = settings else {
        return true;
    };
    let named_dark = settings
        .gtk_theme_name()
        .is_some_and(|name| name.to_ascii_lowercase().contains("dark"));
    !(named_dark || settings.is_gtk_application_prefer_dark_theme())
}

pub fn apply(theme: Theme) {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_interface_color_scheme(color_scheme(is_light(theme)));
    }
}

/// Lets a test stand in for the desktop's settings portal.
/// The glass menu rules (shadow, text, the blue selection highlight, row and separator spacing),
/// built from SparkGlass's menu tokens so every app on SparkGlass draws the same menu. Appended
/// after `ui.css`, with the same selectors it used to hard-code.
fn glass_menu_css() -> String {
    use spark_glass::{css_rgba, MenuShadow, MenuStyle};

    fn shadows(list: &[MenuShadow]) -> String {
        list.iter()
            .map(|s| {
                format!(
                    "{}px {}px {}px {}px {}",
                    s.offset_x,
                    s.offset_y,
                    s.blur,
                    s.spread,
                    css_rgba(s.color)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    let dark = MenuStyle::new(true);
    let light = MenuStyle::new(false);
    let m = dark.metrics;
    format!(
        "popover.goosic-glass-menu > contents {{ border-radius: {radius}px; box-shadow: {dark_shadow}; }}
.goosic-light popover.goosic-glass-menu > contents {{ box-shadow: {light_shadow}; }}
popover.goosic-glass-menu goosic-glass label {{ color: {dark_text}; }}
.goosic-light popover.goosic-glass-menu goosic-glass label {{ color: {light_text}; }}
popover.goosic-glass-menu button.goosic-menu-item:hover {{ background: {dark_fill}; }}
.goosic-light popover.goosic-glass-menu button.goosic-menu-item:hover {{ background: {light_fill}; }}
popover.goosic-glass-menu button.goosic-menu-item:hover label,
popover.goosic-glass-menu button.goosic-menu-item:hover image {{ color: {dark_on_fill}; }}
.goosic-light popover.goosic-glass-menu button.goosic-menu-item:hover label,
.goosic-light popover.goosic-glass-menu button.goosic-menu-item:hover image {{ color: {light_on_fill}; }}
popover.goosic-popover button.goosic-menu-item {{ padding: {pad_y}px {pad_x}px; min-height: {row_min}px; border-radius: {hl_radius}px; font-weight: normal; }}
popover.goosic-popover button.goosic-menu-item image {{ opacity: {glyph}; }}
popover.goosic-popover button.goosic-menu-item:disabled {{ opacity: {disabled}; }}
popover.goosic-popover separator.goosic-menu-separator {{ margin: {sep_y}px {sep_x}px; min-height: {sep_h}px; background: {dark_sep}; }}
.goosic-light popover.goosic-popover separator.goosic-menu-separator {{ background: {light_sep}; }}
",
        radius = m.panel_radius,
        dark_shadow = shadows(&dark.shadows),
        light_shadow = shadows(&light.shadows),
        dark_text = css_rgba(dark.text),
        light_text = css_rgba(light.text),
        dark_fill = css_rgba(dark.highlight.fill),
        light_fill = css_rgba(light.highlight.fill),
        dark_on_fill = css_rgba(dark.highlight.text),
        light_on_fill = css_rgba(light.highlight.text),
        pad_y = m.row_padding_y,
        pad_x = m.row_padding_x,
        row_min = m.row_min_height,
        hl_radius = dark.highlight.radius,
        glyph = dark.glyph_opacity,
        disabled = dark.disabled_opacity,
        sep_y = m.separator_inset_y,
        sep_x = m.separator_inset_x,
        sep_h = m.separator_thickness,
        dark_sep = css_rgba(dark.separator),
        light_sep = css_rgba(light.separator),
    )
}

#[cfg(test)]
pub fn set_system_dark(dark: Option<bool>) {
    SYSTEM_DARK.set(dark);
}

/// Gives a dialog the main window's light and contrast classes, so Goosic's own styles in it
/// follow the same appearance.
pub fn match_window(
    window: &impl gtk::prelude::IsA<gtk::Widget>,
    main: &impl gtk::prelude::IsA<gtk::Widget>,
) {
    for class in ["goosic-light", "goosic-high-contrast"] {
        if main.has_css_class(class) {
            window.add_css_class(class);
        } else {
            window.remove_css_class(class);
        }
    }
}

pub fn apply_window(window: &gtk::ApplicationWindow, theme: Theme) {
    let high_contrast = SYSTEM_CONTRAST.get()
        || gtk::Settings::default()
            .and_then(|s| s.gtk_theme_name())
            .is_some_and(|name| name.to_ascii_lowercase().contains("highcontrast"));
    if high_contrast {
        window.add_css_class("goosic-high-contrast");
    } else {
        window.remove_css_class("goosic-high-contrast");
    }
    if is_light(theme) {
        window.add_css_class("goosic-light");
    } else {
        window.remove_css_class("goosic-light");
    }
}

pub fn label(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "System",
        Theme::Light => "Light",
        Theme::Dark => "Dark",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gtk_is_always_told_light_or_dark() {
        assert_eq!(color_scheme(true), InterfaceColorScheme::Light);
        assert_eq!(color_scheme(false), InterfaceColorScheme::Dark);
    }

    #[test]
    fn auto_follows_the_portal_first() {
        assert!(!system_light(Some(true), None));
        assert!(system_light(Some(false), None));
        assert!(system_light(None, None));
    }
}
