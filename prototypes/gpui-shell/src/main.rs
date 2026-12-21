//! Goosic GPUI shell spike. See FINDINGS.md.
//!
//! A Home screen laid out like the Mac app's: a glass sidebar, shelves of cards, and a floating
//! glass player pill. The glass is SparkGlass, drawn by the spike's patched GPUI wgpu renderer.

mod glass;
mod helper;
mod playback;

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, rgb, size, App, Bounds, Context,
    FontWeight, Hsla, Role, SharedString, Window, WindowBounds, WindowOptions,
};
use gpui_platform::application;
use spark_glass::GlassPreset;

use crate::glass::glass;

struct Card {
    title: &'static str,
    subtitle: &'static str,
    from: u32,
    to: u32,
    angle: f32,
}

const LISTEN_AGAIN: &[Card] = &[
    Card { title: "So High", subtitle: "Song • Doja Cat", from: 0x8e2de2, to: 0xf000ff, angle: 135. },
    Card { title: "夜に駆ける", subtitle: "Song • YOASOBI", from: 0xff0844, to: 0xffb199, angle: 200. },
    Card { title: "봄날", subtitle: "Song • BTS", from: 0x43e97b, to: 0x38f9d7, angle: 45. },
    Card { title: "تملي معاك", subtitle: "أغنية • عمرو دياب", from: 0xfa709a, to: 0xfee140, angle: 90. },
    Card { title: "🔥 Hot Hits 🎧", subtitle: "Playlist • 50 songs", from: 0x30cfd0, to: 0x330867, angle: 160. },
    Card { title: "Perfect Strangers", subtitle: "Song • Jonas Blue", from: 0x00c6fb, to: 0x005bea, angle: 300. },
];

const DAILY: &[Card] = &[
    Card { title: "Discover Mix", subtitle: "RAAHIIM, Jackson 5", from: 0x2b5876, to: 0x4e4376, angle: 120. },
    Card { title: "Purpose Is Glorious", subtitle: "Natalie Holt • 8.8M plays", from: 0xf6d365, to: 0xfda085, angle: 30. },
    Card { title: "SI NO ES CONTIGO", subtitle: "Cris Mj, Kali Uchis", from: 0x0f2027, to: 0x2c5364, angle: 180. },
    Card { title: "아무노래", subtitle: "Zico • 120M plays", from: 0xa18cd1, to: 0xfbc2eb, angle: 250. },
    Card { title: "GIRLS", subtitle: "The Kid LAROI • 69M plays", from: 0xff9a9e, to: 0xfecfef, angle: 10. },
    Card { title: "Mind Over Matter", subtitle: "Young the Giant", from: 0x13547a, to: 0x80d0c7, angle: 330. },
];

/// A public song; any YouTube Music video id works.
const VIDEO_ID: &str = "dQw4w9WgXcQ";

struct Shell {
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
                if this.update(cx, |shell, cx| shell.apply(update, cx)).is_err() {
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
                    if this.update(cx, |shell, cx| shell.bridge(message, cx)).is_err() {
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
                    if this.update(cx, |shell, cx| shell.helper_event(event, cx)).is_err() {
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
            HelperEvent::Sample { generation, sequence, state, position, duration, advertisement } => {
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
                    if advertisement { "Advertisement" } else { "Official player" },
                );
                self.apply(
                    playback::Update::Accepted { state, position, duration, advertisement },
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
            Update::Accepted { state, position, duration, advertisement } => {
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
                    if event.is_advertisement { "Advertisement" } else { "Official player" },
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

fn card(card: &Card) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(180.))
        .flex_none()
        .child(
            div()
                .size(px(180.))
                .rounded(px(8.))
                .bg(linear_gradient(
                    card.angle,
                    linear_color_stop(rgb(card.from), 0.),
                    linear_color_stop(rgb(card.to), 1.),
                )),
        )
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .truncate()
                .child(card.title),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(rgb(0x6b6b70))
                .truncate()
                .child(card.subtitle),
        )
}

fn shelf(title: &'static str, cards: &'static [Card]) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(title))
        .child(div().flex().gap_4().children(cards.iter().map(card)))
}

fn nav_item(label: &'static str, selected: bool) -> impl IntoElement {
    div()
        .id(label)
        .role(Role::Button)
        .aria_label(label)
        .px_3()
        .py(px(7.))
        .rounded(px(8.))
        .text_size(px(15.))
        .when(selected, |item| {
            item.bg(Hsla::from(rgb(0x000000)).opacity(0.07))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .child(label)
}

fn section(label: &'static str) -> impl IntoElement {
    div()
        .px_3()
        .pt_4()
        .pb_1()
        .text_size(px(12.))
        .text_color(rgb(0x7a7a80))
        .child(label)
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.dark;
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
        let sidebar = div()
            .absolute()
            .top(px(8.))
            .left(px(8.))
            .bottom(px(8.))
            .w(px(220.))
            .child(glass(GlassPreset::Card, dark))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .p_2()
                    .pt(px(44.))
                    .child(nav_item("Search", false))
                    .child(nav_item("Home", true))
                    .child(section("Discover"))
                    .child(nav_item("Explore", false))
                    .child(nav_item("Charts", false))
                    .child(nav_item("Moods & genres", false))
                    .child(nav_item("New releases", false))
                    .child(section("Library"))
                    .child(nav_item("Liked Music", false))
                    .child(nav_item("Artists", false))
                    .child(nav_item("Albums", false))
                    .child(nav_item("History", false))
                    .child(section("Playlists"))
                    .child(nav_item("chill", false))
                    .child(nav_item("日本のポップ", false))
                    .child(nav_item("케이팝", false))
                    .child(nav_item("أغاني عربية", false)),
            );

        let content = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(236.))
            .right_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap_6()
            .pt(px(40.))
            .pl(px(28.))
            .child(
                div()
                    .id("home-heading")
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label("Home")
                    .text_size(px(30.))
                    .font_weight(FontWeight::BOLD)
                    .child("Home"),
            )
            .child(shelf("Listen again", LISTEN_AGAIN))
            .child(shelf("Your daily discover", DAILY));

        let player = div()
            .absolute()
            // Over the second shelf, as when the page scrolls beneath the player.
            .bottom(px(110.))
            .left(px(360.))
            .w(px(620.))
            .h(px(64.))
            .child(glass(GlassPreset::PlayerPill, dark))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap_4()
                    .px_5()
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .text_size(px(18.))
                            .child(div().id("previous").role(Role::Button).aria_label("Previous").child("⏮"))
                            .child(div().id("pause").role(Role::Button).aria_label("Pause").child("⏸"))
                            .child(div().id("next").role(Role::Button).aria_label("Next").child("⏭")),
                    )
                    .child(
                        div()
                            .size(px(40.))
                            .rounded(px(6.))
                            .bg(linear_gradient(
                                135.,
                                linear_color_stop(rgb(0x8e2de2), 0.),
                                linear_color_stop(rgb(0xf000ff), 1.),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .id("now-playing")
                                    .role(Role::Label)
                                    .aria_label(SharedString::from(now_playing.clone()))
                                    .child(SharedString::from(now_playing)),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(0x55555a))
                                    .truncate()
                                    .child(status_line),
                            ),
                    )
                    .child(div().text_size(px(16.)).child("•••   🔊")),
            );

        div()
            .size_full()
            .relative()
            .bg(rgb(if dark { 0x1c1c1e } else { 0xf3f3f5 }))
            .text_color(rgb(if dark { 0xf5f5f7 } else { 0x1d1d1f }))
            .font_family(".SystemUIFont")
            .child(content)
            .child(
                div()
                    .absolute()
                    .top(px(196.))
                    .left(px(402.))
                    .size(px(44.))
                    .child(glass(GlassPreset::Circle, dark))
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(18.))
                            .child("♥"),
                    ),
            )
            .child(sidebar)
            .child(player)
    }
}

fn main() {
    env_logger::init();
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1200.), px(760.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Shell::new(window, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
