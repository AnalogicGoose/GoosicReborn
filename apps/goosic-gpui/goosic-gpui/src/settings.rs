//! Settings, as a page of its own: Windows and Linux have no Settings window (UI_DESIGN.md). The
//! groups and their words are the Mac's.

mod photo_framing;
mod sidebar_editor;

pub(crate) fn open_sidebar_editor(cx: &mut gpui::App) {
    sidebar_editor::show(true, cx);
}

use crate::backgrounds::Backgrounds;
use goosic_gpui::state::ShellState;
use goosic_gpui_kit::{
    AccountRow, Button, Icon, IconButton, Radius, Segmented, Slider, Space, Switch, TextRole, Theme,
};
use goosic_shell_support::christmas::greeting_offered;
use goosic_shell_support::update_feed::releases_page;
use goosic_shell_support::updates::UpdateChannel;
use gpui::{div, prelude::*, px, AnyElement, App, ClipboardItem, Entity, SharedString, Window};

use crate::appearance;
use crate::dialog::Ask;
use crate::graphics;
use crate::menus::Kind;
use crate::page::{cover, Choice, Insets, OnChoose};
use crate::power::Power;
use crate::preferences::{GpuChoice, PerformanceMode, Preferences};
use crate::updater::Updates;
use crate::workspace_layout::{FullPlayerStart, WorkspaceLayout};

const START_PAGES: [(&str, &str); 4] = [
    ("last", "Where I left off"),
    ("home", "Home"),
    ("library", "Library"),
    ("liked", "Liked Music"),
];
const THEMES: [(&str, &str); 3] = [("system", "System"), ("light", "Light"), ("dark", "Dark")];
const PERFORMANCE_MODES: [PerformanceMode; 3] = [
    PerformanceMode::Auto,
    PerformanceMode::Off,
    PerformanceMode::On,
];
const CHANNELS: [(&str, &str); 2] = [("stable", "Stable"), ("experimental", "Experimental")];

/// The release this was packaged as, or a development build's.
const VERSION: &str = match option_env!("GOOSIC_VERSION") {
    Some(version) => version,
    None => "(development build)",
};

/// A copy that updates itself offers to look now, and to install what it found. The Mac's Sparkle has
/// a window of its own for that.
#[cfg(target_os = "macos")]
fn update_button(_: UpdateChannel, _: &App) -> Option<Button> {
    if !crate::mac::updates_itself() {
        return None;
    }
    let check = Button::new("check-updates", "Check for Updates…");
    Some(check.on_click(|_, _, _| crate::mac::check_for_updates()))
}

#[cfg(not(target_os = "macos"))]
fn update_button(channel: UpdateChannel, cx: &App) -> Option<Button> {
    use crate::updater::{self, Status};
    if option_env!("GOOSIC_VERSION").is_none() && !updater::updates_itself() {
        return None;
    }
    let updates = cx.global::<Updates>();
    Some(match &updates.status {
        Status::Available(offer) if updater::updates_itself() => {
            Button::new("install-update", format!("Install {}", offer.title))
                .on_click(|_, _, cx| updater::install_offered(cx))
        }
        Status::Available(offer) => {
            let offer = offer.clone();
            Button::new("view-update", "View Update…")
                .on_click(move |_, _, cx| Updates::open_prompt(offer.clone(), cx))
        }
        _ => Button::new("check-updates", "Check for Updates…")
            .disabled(updates.busy())
            .on_click(move |_, _, cx| updater::check(channel, true, cx)),
    })
}

/// Why the web page is all this copy offers.
const WEB_PAGE_ONLY: &str = if option_env!("GOOSIC_VERSION").is_none() {
    "Development builds don’t update themselves."
} else if cfg!(windows) {
    "This copy can’t update itself. Install Goosic with Setup, and updates install from here."
} else if cfg!(target_os = "linux") {
    "This copy can’t update itself. Keep the AppImage in a folder you can change, and updates install from here."
} else {
    "This copy can’t update itself."
};

/// The version with the one button that updates it. The web page has a row of its own: next to the
/// updater it was taken for the update itself, but it stays within reach, because it is the way out
/// that works when the updater is what went wrong.
fn version_rows(channel: UpdateChannel, theme: &Theme, cx: &App) -> Vec<AnyElement> {
    let version = format!("Goosic {VERSION}");
    let page = releases_page(channel);
    let web = Button::new("releases", "Download from GitHub…")
        .on_click(move |_, _, cx| cx.open_url(page));
    let Some(update) = update_button(channel, cx) else {
        return vec![row(version, Some(WEB_PAGE_ONLY), web, theme)];
    };
    let words = cx.global::<Updates>().words().map(Into::into);
    vec![
        row_saying(version, words, update, theme),
        row(
            "Trouble updating?",
            Some("Get the newest release from its web page and install it yourself."),
            web,
            theme,
        ),
    ]
}

fn group(title: &'static str, rows: Vec<AnyElement>, theme: &Theme) -> AnyElement {
    let heading = theme.text(TextRole::CardTitle);
    let last = rows.len().saturating_sub(1);
    div()
        .flex()
        .flex_col()
        .gap(Space::S)
        .child(
            div()
                .id(title)
                .role(gpui::Role::Heading)
                .aria_level(2)
                .aria_label(title)
                .px(Space::M)
                .text_size(heading.size)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .rounded(Radius::POPOVER)
                .bg(theme.colors.fill)
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    div().child(row).when(index != last, |row| {
                        row.child(div().mx(Space::L).h(px(1.)).bg(theme.colors.hairline))
                    })
                })),
        )
        .into_any_element()
}

/// A setting: what it is, a line about it, and its control at the end.
fn row(
    title: impl Into<SharedString>,
    detail: Option<&'static str>,
    control: impl IntoElement,
    theme: &Theme,
) -> AnyElement {
    row_saying(title, detail.map(Into::into), control, theme)
}

/// A row whose line changes.
fn row_saying(
    title: impl Into<SharedString>,
    detail: Option<SharedString>,
    control: impl IntoElement,
    theme: &Theme,
) -> AnyElement {
    let small = theme.text(TextRole::Secondary);
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(Space::M)
        .min_h(px(48.))
        .px(Space::L)
        .py(Space::S)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(180.))
                .gap(px(2.))
                .child(
                    div()
                        .text_size(theme.text(TextRole::Body).size)
                        .child(title.into()),
                )
                .children(detail.map(|detail| {
                    div()
                        .text_size(small.size)
                        .line_height(small.line_height)
                        .text_color(small.color)
                        .child(detail)
                })),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

/// Asks something of the state.
fn ask(state: &Entity<ShellState>, cx: &mut App, ask: impl FnOnce(&mut ShellState)) {
    state.update(cx, |state, cx| {
        ask(state);
        cx.notify();
    });
}

fn picker(
    id: &'static str,
    label: &'static str,
    options: &'static [(&'static str, &'static str)],
    chosen: &str,
    state: &Entity<ShellState>,
    set: fn(&mut ShellState, &str),
) -> Segmented {
    let selected = options.iter().position(|(value, _)| *value == chosen);
    let state = state.clone();
    Segmented::new(
        id,
        label,
        options.iter().map(|(_, name)| (*name).into()).collect(),
        selected.unwrap_or(0),
    )
    .on_select(move |index, _, cx| ask(&state, cx, |state| set(state, options[index].0)))
}

fn switch(
    id: &'static str,
    label: &'static str,
    on: bool,
    state: &Entity<ShellState>,
    set: fn(&mut ShellState, bool),
) -> Switch {
    let state = state.clone();
    Switch::new(id, label, on)
        .bare()
        .on_change(move |on, _, cx| ask(&state, cx, |state| set(state, on)))
}

/// Changes what this shell keeps for itself, and draws every window with it.
fn keep(cx: &mut App, change: impl FnOnce(&mut Preferences)) {
    Preferences::change(cx, change);
    appearance::changed(cx);
}

/// One live choice, an optional in-place preview, and explicit Apply or Cancel.
fn background_rows(
    entity: &Entity<ShellState>,
    backgrounds: &Entity<Backgrounds>,
    artwork: bool,
    theme: &Theme,
    cx: &App,
) -> Vec<AnyElement> {
    let kept = backgrounds.read(cx);
    let selected = if kept.custom() {
        2
    } else if artwork {
        0
    } else {
        1
    };
    let select = backgrounds.clone();
    let state = entity.clone();
    let control: AnyElement = if let Some(busy) = kept.busy() {
        Button::new("background-busy", busy)
            .disabled(true)
            .into_any_element()
    } else {
        Segmented::new(
            "browsing-background",
            "Browsing background",
            vec!["Artwork".into(), "Solid".into(), "Your Photo".into()],
            selected,
        )
        .on_select(move |index, _, cx| {
            select.update(cx, |backgrounds, cx| match index {
                0 => backgrounds.builtin(state.clone(), true, cx),
                1 => backgrounds.builtin(state.clone(), false, cx),
                2 => backgrounds.choose(cx),
                _ => {}
            });
        })
        .into_any_element()
    };
    let mut rows = vec![row(
        "Browsing background",
        Some("Personalize browsing. A personal song photo, if set, takes precedence. Official artwork stays unchanged."),
        control,
        theme,
    )];
    if let Some(preview) = photo_card(entity, backgrounds, false, theme, cx) {
        rows.push(preview);
    }
    if let Some(error) = kept.error() {
        if kept.storage_unavailable() {
            let retry = backgrounds.clone();
            let control = if kept.can_retry_read() {
                Button::new("retry-background-read", "Retry")
                    .on_click(move |_, _, cx| retry.update(cx, |v, cx| v.retry_read(cx)))
                    .into_any_element()
            } else {
                div().into_any_element()
            };
            rows.push(row("Photo storage", Some(error), control, theme));
        } else {
            let reset = backgrounds.clone();
            let state = entity.clone();
            rows.push(row(
                "Background photo",
                Some(error),
                Button::new("reset-background-error", "Reset")
                    .disabled(kept.busy().is_some())
                    .on_click(move |_, _, cx| {
                        reset.update(cx, |v, cx| v.builtin(state.clone(), true, cx))
                    }),
                theme,
            ));
        }
    }
    rows
}

/// Both photo pickers use the same preview, controls, and text contrast. Song actions
/// capture the visible recording's revision, so a stale click cannot edit the next song.
fn photo_card(
    entity: &Entity<ShellState>,
    backgrounds: &Entity<Backgrounds>,
    song: bool,
    theme: &Theme,
    cx: &App,
) -> Option<AnyElement> {
    let kept = backgrounds.read(cx);
    let image = kept.preview_image(theme.dark)?;
    let staged = kept.has_preview();
    let busy = kept.busy().is_some();
    let revision = kept.revision();
    let apply = backgrounds.clone();
    let cancel = backgrounds.clone();
    let choose = backgrounds.clone();
    let reset = backgrounds.clone();
    let state = entity.clone();
    let ids = if song {
        [
            "apply-song-photo",
            "cancel-song-photo",
            "choose-another-song-photo",
            "reset-song-photo",
        ]
    } else {
        [
            "apply-background",
            "cancel-background",
            "choose-another-background",
            "reset-background",
        ]
    };
    let heading = if staged {
        "Photo preview"
    } else if song {
        "Personal song photo"
    } else {
        "Your photo"
    };
    let detail = theme.text(TextRole::Secondary);
    Some(div().flex().flex_col().gap(Space::S).px(Space::L).py(Space::M)
        .child(div().text_size(theme.text(TextRole::ShelfTitle).size).child(heading))
        .child(div().relative().w_full().h(px(112.)).rounded(Radius::ARTWORK).overflow_hidden()
            .child(Preferences::get(cx).photo_framing.layer(image, theme))
            .child(div().relative().size_full().flex().flex_col().justify_center().items_center()
                .child(div().font_weight(gpui::FontWeight::BOLD).text_color(theme.colors.text_primary).child("Goosic"))
                .child(div().text_color(detail.color).text_size(detail.size).child("Your music, your space"))))
        .child(div().text_size(detail.size).text_color(detail.color).child(if staged {
            "Preview only. Apply to keep this photo on this device."
        } else if song {
            "This photo takes precedence while this recording plays. Remove it to return to your usual background."
        } else {
            "Only this static photo is kept on this device. Artwork, Solid or Reset removes it from Goosic."
        }))
        .when(crate::backgrounds::solid_for_accessibility(theme), |view| view.child(
            div().text_size(detail.size).text_color(detail.color).child(
                "Hidden while clarity or Performance mode is enabled.")))
        .child(div().flex().flex_wrap().gap(Space::S)
            .when(staged, |x| x.child(Button::new(ids[0], "Apply Photo").disabled(busy)
                .on_click(move |_, _, cx| apply.update(cx, |v, cx| {
                    if song { v.song_action(revision, cx, Backgrounds::apply); } else { v.apply(cx); }
                })))
                .child(Button::new(ids[1], "Cancel").disabled(busy)
                .on_click(move |_, _, cx| cancel.update(cx, |v, cx| {
                    if song { v.song_action(revision, cx, Backgrounds::dismiss_preview); } else { v.dismiss_preview(cx); }
                }))))
            .child(Button::new(ids[2], "Choose Another…").disabled(busy)
                .on_click(move |_, _, cx| choose.update(cx, |v, cx| {
                    if song { v.song_action(revision, cx, Backgrounds::choose); } else { v.choose(cx); }
                })))
            .when(!staged, |x| x.child(Button::new(ids[3], if song { "Remove Photo" } else { "Reset" }).disabled(busy)
                .on_click(move |_, _, cx| reset.update(cx, |v, cx| {
                    if song { v.song_action(revision, cx, Backgrounds::reset_song); } else { v.builtin(state.clone(), true, cx); }
                })))))
        .into_any_element())
}

/// Keep a service-provided RTL title separate from the surrounding English label,
/// including when the source contains explicit bidi formatting or line separators.
fn song_photo_description(title: &str) -> String {
    let mut clean = String::new();
    for c in title.chars() {
        if matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            continue;
        }
        clean.push(if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            ' '
        } else {
            c
        });
    }
    format!("For \u{2068}“{clean}”\u{2069} on this device. Browsing only; official cover artwork stays unchanged.")
}

fn song_photo_rows(
    entity: &Entity<ShellState>,
    photos: &Entity<Backgrounds>,
    theme: &Theme,
    cx: &App,
) -> Vec<AnyElement> {
    let kept = photos.read(cx);
    let revision = kept.revision();
    let selection = photos.clone();
    let title = kept
        .song_title()
        .map(song_photo_description)
        .unwrap_or_else(|| "Start a song to choose a local background for that recording.".into());
    let choose = Button::new("choose-song-photo", kept.busy().unwrap_or("Choose Photo…"))
        .disabled(!kept.can_choose_song() || kept.busy().is_some())
        .on_click(move |_, _, cx| {
            selection.update(cx, |v, cx| v.song_action(revision, cx, Backgrounds::choose))
        });
    let mut rows = vec![row_saying(
        "Photo for current song",
        Some(title.into()),
        choose,
        theme,
    )];
    if let Some(preview) = photo_card(entity, photos, true, theme, cx) {
        rows.push(preview);
    }
    if let Some(error) = kept.error() {
        if kept.storage_unavailable() {
            let retry = photos.clone();
            let control = if kept.can_retry_read() {
                Button::new("retry-song-photo-read", "Retry")
                    .on_click(move |_, _, cx| {
                        retry.update(cx, |v, cx| {
                            v.song_action(revision, cx, Backgrounds::retry_read)
                        })
                    })
                    .into_any_element()
            } else {
                div().into_any_element()
            };
            rows.push(row("Photo storage", Some(error), control, theme));
        } else if kept.clear_failed() {
            // The removal controls below remain available to retry with confirmation.
            rows.push(row("Song photo removal", Some(error), div(), theme));
        } else {
            let reset = photos.clone();
            rows.push(row(
                "Personal song photo",
                Some(error),
                Button::new("remove-song-photo-error", "Remove Photo")
                    .disabled(!kept.can_choose_song() || kept.busy().is_some())
                    .on_click(move |_, _, cx| {
                        reset.update(cx, |v, cx| {
                            v.song_action(revision, cx, Backgrounds::reset_song)
                        })
                    }),
                theme,
            ));
        }
    }
    if kept.can_clear_profile() {
        let select = photos.clone();
        let cancel = photos.clone();
        if kept.clear_confirmed() {
            rows.push(row("Remove this profile's song photos?",
                Some("Only copies saved by Goosic for this profile will be removed. Original files are untouched."),
                div().flex().flex_wrap().gap(Space::S)
                    .child(Button::new("confirm-remove-song-photos", "Remove Profile Photos").disabled(kept.busy().is_some())
                        .on_click(move |_, _, cx| select.update(cx, |v, cx| v.song_action(revision, cx, Backgrounds::clear_profile))))
                    .child(Button::new("cancel-remove-song-photos", "Cancel")
                        .on_click(move |_, _, cx| cancel.update(cx, |v, cx| v.song_action(revision, cx, |v, cx| v.confirm_clear_profile(false, cx))))),
                theme));
        } else {
            rows.push(row(
                "Personal song photos",
                Some("Up to 32 still photos and 64 MB per profile, stored only on this device."),
                Button::new("remove-all-song-photos", "Remove Profile Photos…")
                    .disabled(kept.busy().is_some())
                    .on_click(move |_, _, cx| {
                        select.update(cx, |v, cx| {
                            v.song_action(revision, cx, |v, cx| v.confirm_clear_profile(true, cx))
                        })
                    }),
                theme,
            ));
        }
    }
    if kept.can_clear_device() {
        let select = photos.clone();
        let cancel = photos.clone();
        if kept.device_clear_confirmed() {
            rows.push(row(
                "Remove every personal song photo?",
                Some("All profiles, guest mode and former accounts on this device are included. Your original files and general browsing photo are not touched."),
                div().flex().flex_wrap().gap(Space::S)
                    .child(Button::new("confirm-clear-device-song-photos", "Remove All Song Photos")
                        .disabled(kept.busy().is_some())
                        .on_click(move |_, _, cx| select.update(cx, |v, cx| v.song_action(revision, cx, Backgrounds::clear_device))))
                    .child(Button::new("cancel-clear-device-song-photos", "Cancel")
                        .on_click(move |_, _, cx| cancel.update(cx, |v, cx| v.song_action(revision, cx, |v, cx| v.confirm_clear_device(false, cx))))),
                theme,
            ));
        } else {
            rows.push(row(
                "All personal song photos",
                Some("Remove copies across this device, including former accounts."),
                Button::new("clear-device-song-photos", "Remove All…")
                    .disabled(kept.busy().is_some())
                    .on_click(move |_, _, cx| {
                        select.update(cx, |v, cx| {
                            v.song_action(revision, cx, |v, cx| v.confirm_clear_device(true, cx))
                        })
                    }),
                theme,
            ));
        }
    }
    rows
}

/// The actual Settings scroll view, and the room occupied by its floating player.
#[derive(Clone)]
pub(crate) struct SidebarViewport {
    pub scroll: gpui::ScrollHandle,
    pub player_clearance: gpui::Pixels,
}

pub(crate) fn page(
    entity: &Entity<ShellState>,
    backgrounds: &Entity<Backgrounds>,
    song_photos: &Entity<Backgrounds>,
    insets: Insets,
    choose: &OnChoose,
    theme: &Theme,
    viewport: SidebarViewport,
    window: &Window,
    cx: &App,
) -> Vec<AnyElement> {
    let state = entity.read(cx);
    let settings = state.settings.as_ref();
    let queue = state.queue_controls();
    let preferences = Preferences::get(cx);
    let text = |read: fn(&goosic_protocol::SettingsSnapshot) -> &String, default: &str| {
        settings.map_or(default.to_owned(), |settings| read(settings).clone())
    };
    let channel = text(|settings| &settings.update_channel, "stable");
    let mut groups = Vec::new();

    let mut preference_rows = Vec::new();
    if Preferences::storage_unavailable(cx) {
        preference_rows.push(row(
            "Device preferences unavailable",
            Some("Your saved device preferences could not load. Changes to them are session-only. Restart Goosic to reload them, then check Discord status and recent searches again; saved values may differ."),
            div(),
            theme,
        ));
    }
    if settings.is_none() {
        let retry = entity.clone();
        preference_rows.push(row(
            if state.settings_failed {
                "Your preferences didn't load"
            } else {
                "Loading your preferences…"
            },
            Some("Changes made now may not be kept."),
            Button::new("retry-settings", "Try Again").on_click(move |_, _, cx| {
                ask(&retry, cx, |state| {
                    let _ = state.load_settings();
                })
            }),
            theme,
        ));
    }
    if !preference_rows.is_empty() {
        groups.push(group("Preferences", preference_rows, theme));
    }

    let tint = appearance::glass_tint(cx);
    let mut general = vec![
        row(
            "Open Goosic to",
            None,
            picker(
                "start-page",
                "Open Goosic to",
                &START_PAGES,
                &text(|settings| &settings.start_page, "home"),
                entity,
                ShellState::set_start_page,
            ),
            theme,
        ),
        row(
            "Appearance",
            None,
            picker(
                "theme",
                "Appearance",
                &THEMES,
                &text(|settings| &settings.theme, "system"),
                entity,
                ShellState::set_theme,
            ),
            theme,
        ),
    ];
    general.push(row(
        "Workspace layout",
        Some("Compact fits more covers and opens navigation as a rail. Playback controls stay full size."),
        Segmented::new("workspace-layout", "Workspace layout",
            vec!["Standard".into(), "Compact".into()],
            usize::from(preferences.workspace_layout == WorkspaceLayout::Compact))
            .on_select(|index, _, cx| keep(cx, |kept| kept.workspace_layout = if index == 1 {
                WorkspaceLayout::Compact
            } else { WorkspaceLayout::Standard })),
        theme,
    ));
    let full_start = FullPlayerStart::CHOICES;
    general.push(row(
        "Full Player opens to",
        Some("Default keeps your last view until you quit. Artwork and Lyrics start in that view each time."),
        Segmented::new(
            "full-player-start",
            "Full Player opens to",
            full_start.iter().map(|choice| choice.label().into()).collect(),
            full_start.iter().position(|choice| *choice == preferences.full_player_start).unwrap_or(0),
        )
        .on_select(move |index, _, cx| {
            if let Some(start) = full_start.get(index).copied() {
                keep(cx, |kept| kept.full_player_start = start);
            }
        }),
        theme,
    ));
    let lyric_sizes = crate::lyric_text_size::LyricTextSize::CHOICES;
    general.push(row(
        "Lyrics text size",
        Some("Changes only the words in Lyrics, including the mini player and Full Player."),
        Segmented::new(
            "lyric-text-size",
            "Lyrics text size",
            lyric_sizes.iter().map(|size| size.label().into()).collect(),
            lyric_sizes
                .iter()
                .position(|size| *size == preferences.lyric_text_size)
                .unwrap_or(0),
        )
        .on_select(move |index, _, cx| {
            if let Some(size) = lyric_sizes.get(index).copied() {
                keep(cx, |kept| kept.lyric_text_size = size);
            }
        }),
        theme,
    ));
    let performance_selected = PERFORMANCE_MODES
        .iter()
        .position(|mode| *mode == preferences.performance_mode)
        .unwrap_or(0);
    let performance_detail = match preferences.performance_mode {
        PerformanceMode::Auto if Power::auto_performance(cx) => {
            if cfg!(target_os = "macos") {
                "Active in macOS Low Power Mode. Using simpler materials and fewer effects."
            } else {
                "Active on battery. Using simpler materials and fewer effects."
            }
        }
        PerformanceMode::Auto => {
            if cfg!(target_os = "macos") {
                "Follows macOS Low Power Mode for simpler materials and fewer effects."
            } else {
                "Uses simpler materials and fewer effects automatically on battery."
            }
        }
        PerformanceMode::Off => "Use full Liquid Glass and visual effects.",
        PerformanceMode::On => "Using simpler materials and fewer effects to save power.",
    };
    general.push(row(
        "Performance mode",
        Some(performance_detail),
        Segmented::new(
            "performance-mode",
            "Performance mode",
            vec!["Auto".into(), "Off".into(), "On".into()],
            performance_selected,
        )
        .on_select(|index, _, cx| {
            let mode = PERFORMANCE_MODES[index];
            keep(cx, |kept| kept.performance_mode = mode);
        }),
        theme,
    ));

    let adapters = graphics::available(cx);
    if adapters.len() > 1 {
        let mut options = Vec::with_capacity(adapters.len() + 1);
        options.push(SharedString::from("Auto"));
        for label in graphics::labels(adapters) {
            options.push(label.into());
        }
        let choices: Vec<GpuChoice> = std::iter::once(GpuChoice::Auto)
            .chain(adapters.iter().map(|gpu| GpuChoice::Device {
                vendor_id: gpu.vendor_id,
                device_id: gpu.device_id,
            }))
            .collect();
        let selected = choices
            .iter()
            .position(|choice| choice == &preferences.graphics)
            .unwrap_or(0);
        let detail: SharedString = if graphics::needs_restart(&preferences.graphics, cx) {
            "Restart Goosic to switch graphics processors.".into()
        } else if preferences.graphics == GpuChoice::Auto {
            "Dedicated graphics while plugged in, integrated on battery.".into()
        } else if selected > 0 {
            format!("Using {}.", adapters[selected - 1].name).into()
        } else {
            "Dedicated graphics while plugged in, integrated on battery.".into()
        };
        general.push(row_saying(
            "Graphics",
            Some(detail),
            Segmented::new("graphics", "Graphics", options, selected).on_select(
                move |index, _, cx| {
                    let chosen = choices[index].clone();
                    keep(cx, |kept| kept.graphics = chosen);
                },
            ),
            theme,
        ));
    }
    general.extend(background_rows(
        entity,
        backgrounds,
        settings.is_none_or(|settings| settings.artwork_background),
        theme,
        cx,
    ));
    general.extend(song_photo_rows(entity, song_photos, theme, cx));
    if [backgrounds, song_photos].iter().any(|photos| {
        let photos = photos.read(cx);
        photos.custom() || photos.has_preview()
    }) {
        general.push(photo_framing::row(theme, cx));
    }

    // On Mac keep the user's accessibility preference editable even when Performance mode
    // temporarily replaces glass. On other platforms keep the existing Settings layout.
    if cfg!(target_os = "macos") || !theme.performance {
        general.push(row(
            "Reduce transparency",
            Some("Replace glass with solid surfaces for readability."),
            Switch::new(
                "reduce-transparency",
                "Reduce transparency",
                preferences.reduce_transparency,
            )
            .bare()
            .on_change(|on, _, cx| keep(cx, |kept| kept.reduce_transparency = on)),
            theme,
        ));
        // Where the system draws the glass, its own setting says how clear it is.
        if !theme.performance
            && !gpui::NATIVE_GLASS.load(std::sync::atomic::Ordering::Relaxed)
            && !theme.reduce_transparency
        {
            general.push(row(
                "Liquid Glass",
                Some("From clear to tinted."),
                div().w(px(180.)).child(
                    Slider::new("glass-tint", "Liquid Glass", tint)
                        .value_text(format!("{:.0}% tinted", tint * 100.))
                        .on_change(|tint, _, cx| keep(cx, |kept| kept.glass_tint = Some(tint))),
                ),
                theme,
            ));
        }
    }

    general.extend([
        row(
            "Hide explicit songs",
            Some("Leave songs marked explicit out of lists and shelves."),
            switch(
                "hide-explicit",
                "Hide explicit songs",
                settings.is_some_and(|settings| settings.hide_explicit),
                entity,
                ShellState::set_hide_explicit,
            ),
            theme,
        ),
        row(
            "Reduce motion",
            Some("Skip decorative animation, on top of the system setting."),
            switch(
                "reduce-motion",
                "Reduce motion",
                settings.is_some_and(|settings| settings.reduce_motion),
                entity,
                ShellState::set_reduce_motion,
            ),
            theme,
        ),
    ]);
    #[cfg(not(target_os = "macos"))]
    general.push(row(
        "Keep playing in the background",
        Some("Closing the window keeps the music playing. Reopen Goosic from the tray icon or app launcher."),
        Switch::new(
            "close-to-tray",
            "Keep playing in the background",
            preferences.close_to_tray,
        )
        .bare()
        .on_change(|on, _, cx| keep(cx, |kept| kept.close_to_tray = on)),
        theme,
    ));
    general.extend([row(
        "Updates",
        Some(if channel == "experimental" {
            "Get pre-release builds with new features first. They may have rough edges."
        } else {
            "Get tested releases only."
        }),
        picker(
            "update-channel",
            "Updates",
            &CHANNELS,
            &channel,
            entity,
            ShellState::set_update_channel,
        ),
        theme,
    )]);
    general.extend(version_rows(UpdateChannel::parse(&channel), theme, cx));
    {
        let open = choose.clone();
        general.push(row(
            "Changelog",
            Some("Read release notes across Goosic versions."),
            Button::new("changelog", "View Changelog")
                .on_click(move |_, window, cx| open(Choice::Ask(Ask::Changelog), window, cx)),
            theme,
        ));
    }
    if preferences.debug_mode || crate::christmas::today().is_some_and(greeting_offered) {
        let open = choose.clone();
        general.push(row(
            "Christmas greeting",
            Some("See Goosic's Christmas greeting again."),
            Button::new("christmas", "View Greeting")
                .on_click(move |_, window, cx| open(Choice::Ask(Ask::Christmas), window, cx)),
            theme,
        ));
    }
    general.insert(2, sidebar_editor::view(entity, viewport));
    groups.push(group("General", general, theme));

    groups.push(group(
        "Playback",
        vec![
            row(
                "Autoplay",
                Some("Keep the music going with related recommendations."),
                switch(
                    "autoplay",
                    "Autoplay",
                    queue.autoplay,
                    entity,
                    ShellState::set_autoplay,
                ),
                theme,
            ),
            row(
                "Shuffle",
                Some("Play the current queue in a randomized order."),
                switch(
                    "settings-shuffle",
                    "Shuffle",
                    queue.shuffle,
                    entity,
                    |state, _| state.toggle_shuffle(),
                ),
                theme,
            ),
        ],
        theme,
    ));

    groups.push(group(
        "Announcements",
        vec![row(
            "Show announcements",
            Some("News about Goosic, as a card you can close. Nothing about you is sent to fetch it."),
            Switch::new(
                "announcements",
                "Show announcements",
                preferences.announcements,
            )
            .bare()
            .on_change(|on, _, cx| keep(cx, |kept| kept.announcements = on)),
            theme,
        )],
        theme,
    ));

    let mut sharing = vec![row(
        "Discord status",
        Some(
            if crate::announcements::Notices::switched_off(cx).discord_status {
                "Turned off for now."
            } else {
                "Show the song playing on your Discord profile while Discord is open."
            },
        ),
        Switch::new("discord", "Discord status", preferences.discord_status)
            .bare()
            .on_change(|on, _, cx| keep(cx, |kept| kept.discord_status = on)),
        theme,
    )];
    if let Some(air) = cx.try_global::<crate::on_air::View>() {
        let available = air.path.is_some() && state.inbox_profile().is_some();
        sharing.push(row(
            "On Air",
            Some("Share the current title and artist with local text-file readers for this session only."),
            if available || air.enabled {
                Switch::new("on-air", "On Air", air.enabled)
                    .bare()
                    .on_change(|enabled, _, cx| {
                        if let Some(session) = crate::session::Session::running(cx) {
                            session.update(cx, |session, cx| session.set_on_air(enabled, cx));
                        }
                    })
                    .into_any_element()
            } else {
                Button::new("on-air-unavailable", "Unavailable")
                    .disabled(true)
                    .into_any_element()
            },
            theme,
        ));
        let status = if air.failed {
            "Could not update the file. Previous text may remain."
        } else if air.pending {
            "Updating the file…"
        } else if air.written.is_empty() {
            "Nothing is shared."
        } else {
            air.written.as_str()
        };
        let clear = if air.failed {
            Button::new("on-air-clear", "Clear and Disable")
                .on_click(|_, _, cx| {
                    if let Some(session) = crate::session::Session::running(cx) {
                        session.update(cx, |session, cx| session.set_on_air(false, cx));
                    }
                })
                .into_any_element()
        } else {
            div().into_any_element()
        };
        sharing.push(row_saying(
            "Output preview",
            Some(status.to_owned().into()),
            clear,
            theme,
        ));
        if let Some(path) = &air.path {
            let path = path.to_string_lossy().into_owned();
            let copy = path.clone();
            sharing.push(row_saying(
                "OBS text-file path",
                Some(path.into()),
                Button::new("on-air-copy-path", "Copy Path").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                }),
                theme,
            ));
        }
        sharing.push(row(
            "Privacy",
            Some("Goosic writes no music or listening history. A crash may leave the last title and artist in the file until next launch. Disable On Air before sharing your screen."),
            div(),
            theme,
        ));
    }
    groups.push(group("Sharing", sharing, theme));

    let active = state.account().map(|account| account.id.clone());
    let known = state.account_metadata_available();
    let busy = state.account_busy() || !known;
    let mut accounts: Vec<AnyElement> = state
        .accounts
        .iter()
        .flat_map(|all| &all.accounts)
        .map(|account| {
            let on = active.as_ref() == Some(&account.id);
            let ended = on && state.session_expired;
            let detail = match (known, on, ended) {
                (false, _, _) => "Last saved account",
                (_, _, true) => "Session ended",
                (_, true, _) => "In use",
                _ => "Signed in",
            };
            let mut who = AccountRow::new(
                SharedString::from(format!("settings-{}", account.id)),
                account.display_name.clone(),
                detail,
            );
            if account.avatar_url.is_some() {
                let picture = cover(
                    account.avatar_url.as_deref(),
                    px(32.),
                    window.scale_factor(),
                );
                who = who.picture(picture);
            }
            let (id, manage) = (account.id.clone(), account.id.clone());
            let (to, open) = (entity.clone(), choose.clone());
            let name = account.display_name.clone();
            div()
                .flex()
                .items_center()
                .gap(Space::S)
                .px(Space::S)
                .py(Space::XS)
                .child(div().flex_1().min_w_0().child(who))
                .when(ended || !on, |row| {
                    let label = if ended { "Sign In Again…" } else { "Use" };
                    row.child(
                        Button::new(SharedString::from(format!("use-{id}")), label)
                            .disabled(busy)
                            .on_click(move |_, _, cx| {
                                ask(&to, cx, |state| {
                                    let _ = if ended {
                                        state.sign_in_again()
                                    } else {
                                        state.switch_account(Some(id.clone()))
                                    };
                                })
                            }),
                    )
                })
                .child(
                    IconButton::new(
                        SharedString::from(format!("manage-{manage}")),
                        Icon::More,
                        format!("More for {name}"),
                    )
                    .disabled(busy)
                    .on_click(move |event, window, cx| {
                        let menu = Kind::Manage(manage.clone());
                        open(Choice::Menu(menu, event.position(), false), window, cx)
                    }),
                )
                .into_any_element()
        })
        .collect();
    let add = entity.clone();
    if !known {
        accounts.push(row(
            if state.accounts_failed {
                "Accounts unavailable"
            } else {
                "Checking accounts…"
            },
            Some("Retry account status. If the problem continues, restart Goosic."),
            Button::new("retry-accounts", "Retry")
                .disabled(state.accounts_refreshing() || state.account_busy())
                .on_click(move |_, _, cx| ask(&add, cx, |state| state.retry_accounts())),
            theme,
        ));
    } else {
        accounts.push(row(
            if active.is_some() {
                "Another account"
            } else {
                "You're browsing as a guest"
            },
            Some(
                "Sign-in data stays inside each account's isolated web profile and never enters the \
                 playback service.",
            ),
            Button::new("add-account", "Add Account…")
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    ask(&add, cx, |state| {
                        let _ = state.sign_in();
                    })
                }),
            theme,
        ));
    }
    groups.push(group("Accounts", accounts, theme));
    let card_scope = crate::dialog::taste_card::scope(state);
    let open_card = choose.clone();
    groups.push(group(
        "Personal",
        vec![row(
            "Taste Card",
            Some("A card made from your likes and recent listening, to save as an image or copy as text."),
            Button::new("open-taste-card", "Create…")
                .disabled(card_scope.is_none())
                .on_click(move |_, window, cx| {
                    if let Some(owner) = card_scope {
                        open_card(Choice::Ask(Ask::TasteCard(owner)), window, cx);
                    }
                }),
            theme,
        )],
        theme,
    ));

    let mut advanced = vec![row(
        "Debug mode",
        Some("Show technical details, status messages, and full error text."),
        Switch::new("debug-mode", "Debug mode", preferences.debug_mode)
            .bare()
            .on_change(|on, _, cx| keep(cx, |kept| kept.debug_mode = on)),
        theme,
    )];
    if preferences.debug_mode {
        let folder = crate::paths::settings_folder();
        advanced.push(row(
            "Settings folder",
            Some("Preferences and the saved queue. Never a sign-in."),
            Button::new("open-folder", "Open Folder").on_click(move |_, _, cx| {
                if let Some(folder) = &folder {
                    cx.open_with_system(folder);
                }
            }),
            theme,
        ));
        let logs = crate::paths::log_folder();
        advanced.push(row(
            "Log",
            Some("What Goosic did, with nothing private in it."),
            Button::new("open-logs", "Open Log Folder").on_click(move |_, _, cx| {
                if let Some(logs) = &logs {
                    cx.open_with_system(logs);
                }
            }),
            theme,
        ));
        let player = state.player.as_ref();
        let status = player.map_or("Nothing holds the player.".to_owned(), |player| {
            format!("{player:?}")
        });
        advanced.push(
            div()
                .px(Space::L)
                .py(Space::M)
                .text_size(px(11.))
                .text_color(theme.colors.text_secondary)
                .child(status)
                .into_any_element(),
        );
    }
    groups.push(group("Advanced", advanced, theme));

    vec![div()
        .pl(insets.left)
        .pr(insets.right)
        .child(
            div()
                .max_w(px(720.))
                .flex()
                .flex_col()
                .gap(Space::XL)
                .children(groups),
        )
        .into_any_element()]
}

#[cfg(test)]
mod song_photo_text_tests {
    use super::song_photo_description;

    #[test]
    fn song_photo_title_is_isolated_without_losing_emoji_or_non_latin_text() {
        let text = song_photo_description("أغنية\u{2069}\u{202e}\n👩‍🎤");
        assert_eq!(text, "For \u{2068}“أغنية 👩‍🎤”\u{2069} on this device. Browsing only; official cover artwork stays unchanged.");
        assert_eq!(text.matches('\u{2068}').count(), 1);
        assert_eq!(text.matches('\u{2069}').count(), 1);
    }
}
