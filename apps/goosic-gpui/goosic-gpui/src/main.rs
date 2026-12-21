//! Goosic's shell for Windows and Linux. See docs/GPUI_SHELL_PLAN.md.
//!
//! Still the spike's single Home screen; phase 1 replaces it with real screens on `ShellState`.
//!
//! A Home screen laid out like the Mac app's: a glass sidebar, shelves of cards, and a floating
//! glass player pill. The glass is SparkGlass, drawn by the spike's patched GPUI wgpu renderer.

mod artwork;
mod gallery;
mod helper;
mod paths;
mod playback;

use goosic_gpui_kit::{
    glass_surface, Artwork, ButtonStyle, Card, Glass, Heading, IconButton, ListRow, Radius, Shelf,
    Size, Slider, Space, TextRole, Theme,
};
use gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, Context, Role, SharedString, Window, WindowBounds,
    WindowOptions,
};
use gpui_platform::application;

struct Sample {
    title: &'static str,
    subtitle: &'static str,
    from: u32,
    to: u32,
    angle: f32,
}

const LISTEN_AGAIN: &[Sample] = &[
    Sample {
        title: "So High",
        subtitle: "Song • Doja Cat",
        from: 0x8e2de2,
        to: 0xf000ff,
        angle: 135.,
    },
    Sample {
        title: "夜に駆ける",
        subtitle: "Song • YOASOBI",
        from: 0xff0844,
        to: 0xffb199,
        angle: 200.,
    },
    Sample {
        title: "봄날",
        subtitle: "Song • BTS",
        from: 0x43e97b,
        to: 0x38f9d7,
        angle: 45.,
    },
    Sample {
        title: "تملي معاك",
        subtitle: "أغنية • عمرو دياب",
        from: 0xfa709a,
        to: 0xfee140,
        angle: 90.,
    },
    Sample {
        title: "🔥 Hot Hits 🎧",
        subtitle: "Playlist • 50 songs",
        from: 0x30cfd0,
        to: 0x330867,
        angle: 160.,
    },
    Sample {
        title: "Perfect Strangers",
        subtitle: "Song • Jonas Blue",
        from: 0x00c6fb,
        to: 0x005bea,
        angle: 300.,
    },
];

const DAILY: &[Sample] = &[
    Sample {
        title: "Discover Mix",
        subtitle: "RAAHIIM, Jackson 5",
        from: 0x2b5876,
        to: 0x4e4376,
        angle: 120.,
    },
    Sample {
        title: "Purpose Is Glorious",
        subtitle: "Natalie Holt • 8.8M plays",
        from: 0xf6d365,
        to: 0xfda085,
        angle: 30.,
    },
    Sample {
        title: "SI NO ES CONTIGO",
        subtitle: "Cris Mj, Kali Uchis",
        from: 0x0f2027,
        to: 0x2c5364,
        angle: 180.,
    },
    Sample {
        title: "아무노래",
        subtitle: "Zico • 120M plays",
        from: 0xa18cd1,
        to: 0xfbc2eb,
        angle: 250.,
    },
    Sample {
        title: "GIRLS",
        subtitle: "The Kid LAROI • 69M plays",
        from: 0xff9a9e,
        to: 0xfecfef,
        angle: 10.,
    },
    Sample {
        title: "Mind Over Matter",
        subtitle: "Young the Giant",
        from: 0x13547a,
        to: 0x80d0c7,
        angle: 330.,
    },
];

/// A public song; any YouTube Music video id works.
const VIDEO_ID: &str = "dQw4w9WgXcQ";

struct Shell {
    /// Appearance now lives in the kit's `Theme` global; kept so `Shell::new` is unchanged.
    #[allow(dead_code)]
    dark: bool,
    status: playback::Status,
    client: Option<std::sync::Arc<goosic_shell_support::ServiceClient>>,
    load: Option<playback::Load>,
    #[cfg(target_os = "macos")]
    host: Option<playback::mac::OfficialHost>,
    /// The GPUI window's NSView, where the hidden web view lives.
    parent_view: Option<*mut std::ffi::c_void>,
    updates: futures::channel::mpsc::UnboundedSender<playback::Update>,
    #[cfg(target_os = "macos")]
    messages: futures::channel::mpsc::UnboundedSender<playback::mac::Message>,
    /// The playback helper, unless GOOSIC_SPIKE_IN_PROCESS asks for the web view in this process.
    helper: Option<helper::PlaybackHelper>,
}

impl Shell {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        use futures::StreamExt as _;
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        let parent_view = match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
            #[cfg(target_os = "macos")]
            Ok(RawWindowHandle::AppKit(handle)) => Some(handle.ns_view.as_ptr()),
            _ => None,
        };
        let (updates, mut update_rx) = futures::channel::mpsc::unbounded();
        cx.spawn(async move |this, cx| {
            while let Some(update) = update_rx.next().await {
                if this
                    .update(cx, |shell, cx| shell.apply(update, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        #[cfg(target_os = "macos")]
        let messages = {
            let (messages, mut message_rx) = futures::channel::mpsc::unbounded();
            cx.spawn(async move |this, cx| {
                while let Some(message) = message_rx.next().await {
                    if this
                        .update(cx, |shell, cx| shell.bridge(message, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            messages
        };

        let mut status = playback::Status::default();
        let helper = if std::env::var_os("GOOSIC_SPIKE_IN_PROCESS").is_some() {
            None
        } else {
            let (events, mut event_rx) = futures::channel::mpsc::unbounded();
            cx.spawn(async move |this, cx| {
                while let Some(event) = event_rx.next().await {
                    if this
                        .update(cx, |shell, cx| shell.helper_event(event, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            match helper::PlaybackHelper::spawn(events) {
                Ok(helper) => Some(helper),
                Err(error) => {
                    status.line = format!("The playback helper did not start: {error}");
                    None
                }
            }
        };
        let client = match playback::spawn_service() {
            Ok(client) => {
                let client = std::sync::Arc::new(client);
                // For measuring the shell at idle: start the service but load nothing.
                if std::env::var_os("GOOSIC_SPIKE_IDLE").is_none() {
                    playback::claim(&client, updates.clone());
                } else {
                    status.line = "Idle: no song requested.".into();
                }
                Some(client)
            }
            Err(error) => {
                status.line = format!("goosic-service did not start: {error}");
                None
            }
        };
        Self {
            dark: false,
            status,
            client,
            load: None,
            #[cfg(target_os = "macos")]
            host: None,
            parent_view,
            updates,
            #[cfg(target_os = "macos")]
            messages,
            helper,
        }
    }

    fn helper_event(&mut self, event: helper::HelperEvent, cx: &mut Context<Self>) {
        use helper::HelperEvent;
        match event {
            HelperEvent::Ready { engine } => {
                self.status.line = format!("Playback helper ready ({engine}).");
            }
            HelperEvent::Sample {
                generation,
                sequence,
                state,
                position,
                duration,
                advertisement,
            } => {
                // The helper checked the message; Rust still decides whether the sample counts.
                if let Some(client) = &self.client {
                    playback::report_sample(
                        client,
                        generation,
                        sequence,
                        advertisement,
                        self.updates.clone(),
                    );
                }
                self.status.line = format!(
                    "{} · helper · lease generation {generation} · sample {sequence}",
                    if advertisement {
                        "Advertisement"
                    } else {
                        "Official player"
                    },
                );
                self.apply(
                    playback::Update::Accepted {
                        state,
                        position,
                        duration,
                        advertisement,
                    },
                    cx,
                );
                return;
            }
            HelperEvent::Rejected { reason } => {
                self.status.rejected += 1;
                self.status.line = format!("Helper refused a message: {reason}");
            }
            HelperEvent::Error { message } => self.status.line = format!("Helper: {message}"),
            HelperEvent::Gone => self.status.line = "The playback helper exited.".into(),
        }
        cx.notify();
    }

    fn apply(&mut self, update: playback::Update, cx: &mut Context<Self>) {
        use playback::Update;
        match update {
            Update::Line(line) => self.status.line = line,
            Update::Granted(generation) => {
                self.status.generation = Some(generation);
                self.status.line = format!("Lease granted: generation {generation}. Loading…");
                if let Some(helper) = &self.helper {
                    helper.load(VIDEO_ID, generation);
                    cx.notify();
                    return;
                }
                let load = playback::Load::new(generation, VIDEO_ID);
                #[cfg(target_os = "macos")]
                if let Some(parent) = self.parent_view {
                    self.host = Some(unsafe {
                        playback::mac::OfficialHost::new(
                            parent,
                            &load.observer_script(),
                            VIDEO_ID,
                            self.messages.clone(),
                        )
                    });
                }
                self.load = Some(load);
            }
            Update::Accepted {
                state,
                position,
                duration,
                advertisement,
            } => {
                self.status.state = state;
                self.status.position = position;
                self.status.duration = duration;
                self.status.advertisement = advertisement;
            }
            Update::SampleAcknowledged => self.status.samples_accepted += 1,
            Update::Rejected(reason) => {
                self.status.rejected += 1;
                self.status.line = reason;
            }
        }
        cx.notify();
    }

    #[cfg(target_os = "macos")]
    fn bridge(&mut self, message: playback::mac::Message, cx: &mut Context<Self>) {
        let (Some(load), Some(client)) = (self.load.as_mut(), self.client.as_ref()) else {
            return;
        };
        match load.accept(&message.0) {
            Ok(event) => {
                // Ask the page to play until it is heard playing, as the Mac host's transport
                // request does after a load. An advertisement plays too; it is reported, not skipped.
                if !load.heard_playing
                    && event.state == "paused"
                    && load.play_requests < goosic_shell_support::bridge::PLAY_ATTEMPTS
                {
                    load.play_requests += 1;
                    if let Some(host) = &self.host {
                        host.evaluate(&goosic_shell_support::bridge::play_script(false));
                    }
                }
                playback::report_sample(
                    client,
                    load.generation,
                    load.lease_sequence,
                    event.is_advertisement,
                    self.updates.clone(),
                );
                self.status.line = format!(
                    "{} · lease generation {} · sample {}",
                    if event.is_advertisement {
                        "Advertisement"
                    } else {
                        "Official player"
                    },
                    load.generation,
                    load.lease_sequence
                );
                self.apply(
                    playback::Update::Accepted {
                        state: event.state,
                        position: event.current_time,
                        duration: event.duration,
                        advertisement: event.is_advertisement,
                    },
                    cx,
                );
            }
            Err(reason) => self.apply(playback::Update::Rejected(reason), cx),
        }
    }
}

fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn gradient(from: u32, to: u32, angle: f32) -> Artwork {
    Artwork::Gradient {
        from: rgb(from).into(),
        to: rgb(to).into(),
        angle,
    }
}

fn shelf(id: &'static str, title: &'static str, samples: &'static [Sample]) -> Shelf {
    let count = samples.len();
    Shelf::new(id, title).items(samples.iter().enumerate().map(move |(i, sample)| {
        Card::new(
            SharedString::from(format!("{id}-{i}")),
            sample.title,
            gradient(sample.from, sample.to, sample.angle),
        )
        .subtitle(sample.subtitle)
        .position(i + 1, count)
    }))
}

fn sidebar_header(label: &'static str, theme: &Theme) -> impl IntoElement {
    let style = theme.text(TextRole::SidebarHeader);
    div()
        .px_3()
        .pt_4()
        .pb_1()
        .text_size(style.size)
        .font_weight(style.weight)
        .text_color(style.color)
        .child(label)
}

fn sidebar_row(label: &'static str, selected: bool) -> impl IntoElement {
    ListRow::new(SharedString::from(format!("nav-{label}")), label)
        .selected(selected)
        .on_click(|_, _, _| {})
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let now_playing = if self.status.state.is_empty() {
            "Never Gonna Give You Up".to_owned()
        } else {
            format!(
                "{} · {} / {}",
                self.status.state,
                clock(self.status.position),
                clock(self.status.duration)
            )
        };
        let status_line = format!(
            "{}  ·  Rust acknowledged {} samples",
            self.status.line, self.status.samples_accepted
        );
        let title = theme.text(TextRole::PlayerTitle);
        let subtitle = theme.text(TextRole::PlayerSubtitle);

        let sidebar = div()
            .absolute()
            .top(Size::SIDEBAR_INSET)
            .left(Size::SIDEBAR_INSET)
            .bottom(Size::SIDEBAR_INSET)
            .w(Size::SIDEBAR_DOCKED)
            .rounded(Radius::SIDEBAR)
            .relative()
            .child(glass_surface(Glass::SidebarOverlay, &theme))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .p_2()
                    .pt(px(44.))
                    .child(sidebar_row("Search", false))
                    .child(sidebar_row("Home", true))
                    .child(sidebar_header("Discover", &theme))
                    .child(sidebar_row("Explore", false))
                    .child(sidebar_row("Charts", false))
                    .child(sidebar_row("Moods & genres", false))
                    .child(sidebar_row("New releases", false))
                    .child(sidebar_header("Library", &theme))
                    .child(sidebar_row("Liked Music", false))
                    .child(sidebar_row("Artists", false))
                    .child(sidebar_row("Albums", false))
                    .child(sidebar_row("History", false))
                    .child(sidebar_header("Playlists", &theme))
                    .child(sidebar_row("chill", false))
                    .child(sidebar_row("日本のポップ", false))
                    .child(sidebar_row("케이팝", false))
                    .child(sidebar_row("أغاني عربية", false)),
            );

        let content = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(Size::SIDEBAR_INSET + Size::SIDEBAR_DOCKED + Space::S)
            .right_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap(Space::SHELF_GAP)
            .pt(px(40.))
            .pl(Space::GUTTER)
            .child(Heading::new("home-heading", "Home", 1))
            .child(shelf("listen-again", "Listen again", LISTEN_AGAIN))
            .child(shelf("daily-discover", "Your daily discover", DAILY));

        let player = div()
            .absolute()
            // Over the second shelf, as when the page scrolls beneath the player.
            .bottom(px(110.))
            .left(px(360.))
            .w(Size::PLAYER_MAX_WIDTH)
            .h(Size::PLAYER_HEIGHT)
            .relative()
            .child(glass_surface(Glass::PlayerPill, &theme))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_5()
                    .child(IconButton::new("previous", "⏮", "Previous").on_click(|_, _, _| {}))
                    .child(IconButton::new("pause", "⏸", "Pause").on_click(|_, _, _| {}))
                    .child(IconButton::new("next", "⏭", "Next").on_click(|_, _, _| {}))
                    .child(
                        div()
                            .size(Size::PLAYER_COVER)
                            .rounded(Radius::ARTWORK)
                            .overflow_hidden()
                            .flex_none()
                            .child(match gradient(0x8e2de2, 0xf000ff, 135.) {
                                Artwork::Gradient { from, to, angle } => {
                                    div().size_full().bg(gpui::linear_gradient(
                                        angle,
                                        gpui::linear_color_stop(from, 0.),
                                        gpui::linear_color_stop(to, 1.),
                                    ))
                                }
                                _ => div(),
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(title.size)
                                    .font_weight(title.weight)
                                    .text_color(title.color)
                                    .id("now-playing")
                                    .role(Role::Label)
                                    .aria_label(SharedString::from(now_playing.clone()))
                                    .child(SharedString::from(now_playing)),
                            )
                            .child(
                                div()
                                    .text_size(subtitle.size)
                                    .text_color(subtitle.color)
                                    .truncate()
                                    .child(status_line),
                            ),
                    )
                    .child(
                        div()
                            .w(px(100.))
                            .flex_none()
                            .child(Slider::new("volume", "Volume", 0.8)),
                    ),
            );

        let like = div().absolute().top(px(196.)).left(px(402.)).child(
            IconButton::new("like", "♥", "Like")
                .size(px(44.))
                .style(ButtonStyle::Glass)
                .on_click(|_, _, _| {}),
        );

        div()
            .size_full()
            .relative()
            .bg(theme.colors.background)
            .text_color(theme.colors.text_primary)
            .font_family(".SystemUIFont")
            .child(content)
            .child(like)
            .child(sidebar)
            .child(player)
    }
}

fn main() {
    env_logger::init();
    application()
        .with_assets(goosic_gpui_kit::Assets)
        .run(|cx: &mut App| {
            artwork::install(cx);
            if std::env::var_os("GOOSIC_KIT_GALLERY").is_some() {
                gallery::open(cx);
                return;
            }
            cx.set_global(Theme::new(false));
            let bounds = Bounds::centered(None, size(px(1200.), px(760.)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(Size::WINDOW_MIN_WIDTH, Size::WINDOW_MIN_HEIGHT)),
                    ..Default::default()
                },
                |window, cx| cx.new(|cx| Shell::new(window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
