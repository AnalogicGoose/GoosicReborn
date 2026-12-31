//! A window that shows every kit component, so a reviewer can judge them in screenshots.
//! Opened instead of the shell when `GOOSIC_KIT_GALLERY` is set; `GOOSIC_KIT_DARK=1` starts dark.

use goosic_gpui_kit::{
    glass_surface, icon, Artwork, Button, ButtonStyle, Card, Glass, Heading, Icon, IconButton,
    Lead, ListRow, Menu, MenuItem, Popover, ScrollView, Segmented, Shelf, Slider, Switch,
    TextField, Theme, Toast, TrackRow,
};
use gpui::{
    div, img, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, size, App, Bounds,
    Context, Entity, SharedString, Window, WindowBounds, WindowOptions,
};

pub struct Gallery {
    dark: bool,
    segment: usize,
    switch_on: bool,
    volume: f32,
    seek: f32,
    search: Entity<TextField>,
    japanese: Entity<TextField>,
}

impl Gallery {
    pub fn new(dark: bool, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            TextField::new(cx, "Search", "Search songs, albums, artists").leading_icon("⌕")
        });
        let japanese = cx.new(|cx| {
            let mut field = TextField::new(cx, "Prefilled", "Type here");
            field.set_text("日本語の入力 🎧", cx);
            field
        });
        Self {
            dark,
            segment: 0,
            switch_on: true,
            volume: 0.3,
            seek: 0.45,
            search,
            japanese,
        }
    }
}

fn art(from: u32, to: u32, angle: f32) -> Artwork {
    Artwork::Gradient {
        from: rgb(from).into(),
        to: rgb(to).into(),
        angle,
    }
}

fn section(id: &'static str, title: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(Heading::new(id, title, 2))
}

fn backdrop() -> gpui::Div {
    div()
        .relative()
        .w(px(520.))
        .h(px(260.))
        .rounded(px(12.))
        .overflow_hidden()
        .bg(linear_gradient(
            135.,
            linear_color_stop(rgb(0xff0844), 0.),
            linear_color_stop(rgb(0x2b5cff), 1.),
        ))
}

impl Render for Gallery {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let this = cx.entity();

        let buttons = section("h-buttons", "Buttons")
            .child(
                div()
                    .flex()
                    .gap_3()
                    .items_center()
                    .child(
                        Button::new("b-primary", "Play")
                            .style(ButtonStyle::Primary)
                            .icon("▶")
                            .on_click(|_, _, _| {}),
                    )
                    .child(
                        Button::new("b-secondary", "Shuffle")
                            .style(ButtonStyle::Secondary)
                            .on_click(|_, _, _| {}),
                    )
                    .child(
                        div()
                            .relative()
                            .p_2()
                            .bg(rgb(0x2b5cff))
                            .rounded(px(10.))
                            .child(
                                Button::new("b-glass", "Glass")
                                    .style(ButtonStyle::Glass)
                                    .on_click(|_, _, _| {}),
                            ),
                    )
                    .child(
                        Button::new("b-plain", "Plain")
                            .style(ButtonStyle::Plain)
                            .on_click(|_, _, _| {}),
                    )
                    .child(
                        Button::new("b-disabled", "Disabled")
                            .disabled(true)
                            .on_click(|_, _, _| {}),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .items_center()
                    .child(IconButton::new("i-1", "⏮", "Previous").on_click(|_, _, _| {}))
                    .child(
                        IconButton::new("i-2", "♥", "Like")
                            .selected(true)
                            .on_click(|_, _, _| {}),
                    )
                    .child(
                        IconButton::new("i-3", "⏭", "Next")
                            .disabled(true)
                            .on_click(|_, _, _| {}),
                    )
                    .child(
                        IconButton::new("i-4", "⋯", "More")
                            .style(ButtonStyle::Plain)
                            .on_click(|_, _, _| {}),
                    ),
            );

        let controls = section("h-controls", "Switch and slider")
            .child(
                div()
                    .flex()
                    .gap_6()
                    .items_center()
                    .child({
                        let this = this.clone();
                        Switch::new("sw-1", "Gapless", self.switch_on).on_change(
                            move |on, _, cx| {
                                this.update(cx, |g, cx| {
                                    g.switch_on = on;
                                    cx.notify();
                                })
                            },
                        )
                    })
                    .child(Switch::new("sw-2", "Off", false).on_change(|_, _, _| {}))
                    .child({
                        let this = this.clone();
                        Switch::new("sw-dark", "Dark appearance", self.dark).on_change(
                            move |dark, _, cx| {
                                let tint = cx.global::<Theme>().glass_tint;
                                let generation = cx.global::<Theme>().glass_generation;
                                let theme = Theme::new(dark).with_glass_tint(tint);
                                cx.set_global(theme.with_glass_generation(generation));
                                this.update(cx, |g, cx| {
                                    g.dark = dark;
                                    cx.notify();
                                });
                                cx.refresh_windows();
                            },
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap_6()
                    .items_center()
                    .child({
                        let this = this.clone();
                        div().w(px(200.)).child(
                            Slider::new("sl-1", "Volume", self.volume).on_change(
                                move |v, _, cx| {
                                    this.update(cx, |g, cx| {
                                        g.volume = v;
                                        cx.notify();
                                    })
                                },
                            ),
                        )
                    })
                    .child({
                        let this = this.clone();
                        div().w(px(300.)).child(
                            Slider::new("sl-seek", "Seek", self.seek)
                                .seek()
                                .value_text("1:12 of 3:20")
                                .on_change(move |v, _, cx| {
                                    this.update(cx, |g, cx| {
                                        g.seek = v;
                                        cx.notify();
                                    })
                                }),
                        )
                    }),
            );

        let fields = section("h-fields", "Text fields").child(
            div()
                .flex()
                .gap_4()
                .child(div().w(px(320.)).child(self.search.clone()))
                .child(div().w(px(260.)).child(self.japanese.clone())),
        );

        let segmented = section("h-segmented", "Segmented").child({
            let this = this.clone();
            Segmented::new(
                "seg",
                "Category",
                ["Songs", "Videos", "Albums", "Artists", "Playlists"]
                    .into_iter()
                    .map(SharedString::from)
                    .collect(),
                self.segment,
            )
            .on_select(move |i, _, cx| {
                this.update(cx, |g, cx| {
                    g.segment = i;
                    cx.notify();
                })
            })
        });

        let gradients = [
            (0x8e2de2, 0xf000ff, 135.),
            (0xff0844, 0xffb199, 200.),
            (0x43e97b, 0x38f9d7, 45.),
            (0xfa709a, 0xfee140, 90.),
            (0x30cfd0, 0x330867, 160.),
            (0x00c6fb, 0x005bea, 300.),
        ];
        let shelf = Shelf::new("shelf", "Listen again").items(gradients.iter().enumerate().map(
            |(i, (a, b, angle))| {
                // The first card is a real public cover, fetched through the anonymous client.
                let artwork = if i == 0 {
                    Artwork::Image("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg".into())
                } else {
                    art(*a, *b, *angle)
                };
                Card::new(
                    SharedString::from(format!("card-{i}")),
                    format!("Album {}", i + 1),
                    artwork,
                )
                .subtitle("Artist • 2026")
                .size(px(120.))
                .position(i + 1, 6)
                .on_click(|_, _, _| {})
            },
        ));
        let rows = div()
            .flex()
            .flex_col()
            .w(px(520.))
            .children((0..4).map(|i| {
                ListRow::new(
                    SharedString::from(format!("row-{i}")),
                    format!("Song title {}", i + 1),
                )
                .subtitle("Artist name")
                .artwork(art(gradients[i].0, gradients[i].1, gradients[i].2), false)
                .trailing("3:2".to_string() + &i.to_string())
                .selected(i == 1)
                .position(i + 1, 4)
                .on_click(|_, _, _| {})
            }));
        // The middle song is one YouTube Music lists and will not play.
        let songs = div()
            .flex()
            .flex_col()
            .w(px(520.))
            .children((0..3).map(|i| {
                let cover = art(gradients[i].0, gradients[i].1, gradients[i].2);
                TrackRow::new(
                    SharedString::from(format!("track-{i}")),
                    format!("Song title {}", i + 1),
                    Lead::Cover(cover),
                    |_, _, _| {},
                )
                .detail("Artist name")
                .album("Album")
                .duration("3:21")
                .unavailable(i == 1)
                .position(i + 1, 3)
            }));
        let content = section("h-content", "Shelf and rows")
            .child(shelf)
            .child(rows)
            .child(songs);

        let glass = section("h-glass", "Glass")
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child("Clear")
                    .child(
                        div().w(px(240.)).child(
                            Slider::new("sl-tint", "Liquid Glass tint", theme.glass_tint)
                                .value_text(format!("{:.0}% tinted", theme.glass_tint * 100.))
                                .on_change(|tint, _, cx| {
                                    let theme = cx.global::<Theme>().clone();
                                    cx.set_global(theme.with_glass_tint(tint));
                                    cx.refresh_windows();
                                }),
                        ),
                    )
                    .child("Tinted"),
            )
            .child(
                backdrop()
                    .child(
                        div()
                            .absolute()
                            .left(px(20.))
                            .top(px(20.))
                            .w(px(220.))
                            .h(px(48.))
                            .relative()
                            .child(glass_surface(Glass::Capsule, &theme))
                            .child(
                                div()
                                    .relative()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(theme.colors.text_primary)
                                    .child("Capsule"),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(280.))
                            .top(px(16.))
                            .size(px(56.))
                            .child(glass_surface(Glass::Control, &theme)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(20.))
                            .top(px(90.))
                            .w(px(200.))
                            .h(px(100.))
                            .child(glass_surface(Glass::Card, &theme))
                            .child(
                                div()
                                    .absolute()
                                    .p_3()
                                    .text_color(theme.colors.text_primary)
                                    .child("Card"),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(20.))
                            .top(px(200.))
                            .w(px(480.))
                            .h(px(48.))
                            .child(glass_surface(Glass::PlayerPill, &theme))
                            .child(
                                div()
                                    .absolute()
                                    .p_3()
                                    .text_color(theme.colors.text_primary)
                                    .child("Player pill"),
                            ),
                    ),
            );

        let left = div()
            .flex()
            .flex_col()
            .gap_6()
            .p_6()
            .w(px(720.))
            .child(Heading::new("h-title", "Goosic kit gallery", 1))
            .child(
                div().flex().flex_wrap().gap_3().w(px(680.)).children(
                    Icon::ALL
                        .iter()
                        .map(|i| icon(*i).size(px(20.)).text_color(theme.colors.text_primary)),
                ),
            )
            .child(buttons)
            .child(controls)
            .child(fields)
            .child(segmented)
            .child(content);
        let hero = {
            use goosic_gpui_kit::decor::HeroHeader;
            let size = (px(512.), px(300.));
            div()
                .relative()
                .w(size.0)
                .h(size.1)
                .bg(rgb(0x3a2a24))
                .child(
                    div().absolute().top_0().left_0().size_full().child(
                        HeroHeader::new("hero", "Rick Astley", size.1)
                            .subtitle("4.2M monthly audience")
                            .child(
                                Button::new("hero-play", "Play")
                                    .style(ButtonStyle::Primary)
                                    .on_click(|_, _, _| {}),
                            ),
                    ),
                )
        };
        let skeletons = div()
            .flex()
            .gap_4()
            .child(goosic_gpui_kit::decor::Skeleton::card().id("sk-card"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w(px(320.))
                    .child(goosic_gpui_kit::decor::Skeleton::row().id("sk-row-1"))
                    .child(goosic_gpui_kit::decor::Skeleton::row().id("sk-row-2")),
            );
        let right = div()
            .flex()
            .flex_col()
            .gap_6()
            .p_6()
            .w(px(560.))
            .child(glass)
            .child(div().w_full().rounded_lg().overflow_hidden().child(hero))
            .child(skeletons);

        goosic_gpui_kit::focus_navigation(div())
            .size_full()
            .relative()
            .bg(theme.colors.background)
            .text_color(theme.colors.text_primary)
            .font_family(goosic_gpui_kit::ui_font())
            .child(
                ScrollView::new("gallery-scroll", "Gallery")
                    .child(div().flex().child(left).child(right)),
            )
            .child(
                Menu::new("menu", "Sample menu")
                    .anchor(point(px(760.), px(420.)))
                    .item(
                        MenuItem::new("m1", "Play next")
                            .shortcut("Ctrl+L")
                            .on_click(|_, _| {}),
                    )
                    .item(MenuItem::new("m2", "Add to queue").disabled(true))
                    .item(MenuItem::separator())
                    .item(
                        MenuItem::new("m3", "Remove from library")
                            .destructive(true)
                            .on_click(|_, _| {}),
                    ),
            )
            .child(
                Popover::new("pop", "Sample popover")
                    .anchor(point(px(980.), px(440.)))
                    .child(
                        div()
                            .p_3()
                            .w(px(180.))
                            .child("A popover with some text in it."),
                    ),
            )
            .child(Toast::new("toast", "Added to your library").action("Undo", |_, _, _| {}))
    }
}

/// One piece of glass over a picture and nothing else, for comparing with the Mac's own over the
/// same picture. `GOOSIC_GLASS_BACKDROP=<png>` draws the player over an 840 by 168 one, and with
/// `GOOSIC_GLASS_SIDEBAR=1` the docked sidebar over an 800 by 612 one.
struct GlassReference {
    picture: std::path::PathBuf,
    sidebar: bool,
}

impl GlassReference {
    fn size(&self) -> gpui::Size<gpui::Pixels> {
        if self.sidebar {
            size(px(800.), px(612.))
        } else {
            size(px(840.), px(168.))
        }
    }
}

impl Render for GlassReference {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let picture = self.size();
        let surface = if self.sidebar {
            div()
                .top_0()
                .left_0()
                .w(px(210.))
                .h_full()
                .child(glass_surface(Glass::Sidebar, &theme))
        } else {
            div()
                .left(px(50.))
                .top(px(50.))
                .w(px(740.))
                .h(px(68.))
                .child(glass_surface(Glass::PlayerPill, &theme))
        };
        div()
            .relative()
            .size_full()
            .child(img(self.picture.clone()).w(picture.width).h(picture.height))
            .child(surface.absolute())
    }
}

fn open_reference(picture: std::path::PathBuf, cx: &mut App) {
    let reference = GlassReference {
        picture,
        sidebar: std::env::var_os("GOOSIC_GLASS_SIDEBAR").is_some(),
    };
    let bounds = Bounds::centered(None, reference.size(), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            ..Default::default()
        },
        move |_, cx| cx.new(|_| reference),
    )
    .detach_and_log_err(cx);
}

pub fn open(cx: &mut App) {
    let dark = std::env::var_os("GOOSIC_KIT_DARK").is_some_and(|v| v == "1");
    let tint = crate::appearance::glass_tint(cx);
    let style = crate::preferences::Preferences::get(cx).glass_style;
    let theme = Theme::new(dark).with_glass_tint(tint);
    cx.set_global(theme.with_glass_generation(style.generation()));
    if let Some(picture) = std::env::var_os("GOOSIC_GLASS_BACKDROP") {
        return open_reference(picture.into(), cx);
    }
    let bounds = Bounds::centered(None, size(px(1400.), px(1000.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        },
        move |_, cx| cx.new(|cx| Gallery::new(dark, cx)),
    )
    .detach_and_log_err(cx);
    cx.activate(true);
}
