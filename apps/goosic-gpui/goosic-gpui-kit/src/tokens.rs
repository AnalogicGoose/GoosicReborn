//! Design tokens (contract C4): every colour, size, radius, glass surface and motion the GPUI
//! shell draws with.
//!
//! The values come from docs/UI_DESIGN.md first, then the Mac app, then the WinUI shell this one
//! replaces; each one names where it came from. Where the three disagree, UI_DESIGN.md wins,
//! and where it says nothing, the choice is recorded there in its GPUI section. Nothing here is
//! invented: a value with no source says so.
//!
//! Goosic has no colour accent (UI_DESIGN.md, Color). Icons, active states, the heart, slider
//! fills and selection markers are the neutral primary: white on dark, near-black on light. The
//! colours that remain are content: artwork, browse categories, Settings tiles, the artist tint.

use gpui::{px, rgb, rgba, FontWeight, Global, Hsla, Pixels};
pub use spark_glass::Generation;

/// The theme every component reads, set once with `cx.set_global` and replaced when the system
/// appearance or an accessibility setting changes.
#[derive(Clone, Debug)]
pub struct Theme {
    pub dark: bool,
    pub colors: Colors,
    /// The most restrictive of the system's Reduce Motion, the app's preference and Efficiency
    /// mode (UI_DESIGN.md, Motion).
    pub reduce_motion: bool,
    /// Glass becomes a solid, readable surface.
    pub reduce_transparency: bool,
    /// The listener chose Performance mode: glass is a plain tint, with no blur or lens, and
    /// decoration that only costs power is left out.
    pub performance: bool,
    /// The Liquid Glass slider, from 0 (clear) to 1 (tinted), as in macOS's Appearance settings
    /// and the GTK shell's. See [`Theme::with_glass_tint`].
    pub glass_tint: f32,
    /// Whose Liquid Glass is drawn. That of iOS 26 has no slider.
    pub glass_generation: Generation,
    /// Removes blur and edge fades; strengthens scrims and borders.
    pub increase_contrast: bool,
    /// What lies, softly, behind each line of words that stand on a picture and not on a colour.
    pub words_shade: Option<gpui::TextShade>,
}

impl Global for Theme {}

impl Theme {
    pub fn new(dark: bool) -> Self {
        Self {
            dark,
            colors: if dark {
                Colors::dark()
            } else {
                Colors::light()
            },
            reduce_motion: false,
            reduce_transparency: false,
            performance: false,
            glass_tint: 0.5,
            glass_generation: Generation::default(),
            increase_contrast: false,
            words_shade: None,
        }
    }

    /// Use a different local palette without losing the listener's accessibility or power choices.
    pub fn with_appearance(&self, dark: bool) -> Self {
        let mut themed = self.clone();
        themed.dark = dark;
        themed.colors = if dark {
            Colors::dark()
        } else {
            Colors::light()
        };
        themed
    }

    /// How tinted glass is: clear shows the most of what is behind it, tinted frosts and fills it.
    /// The middle, SparkGlass's regular glass, until the listener moves the slider; a value outside
    /// the range is brought into it.
    pub fn with_glass_tint(mut self, tint: f32) -> Self {
        self.glass_tint = if tint.is_finite() {
            tint.clamp(0., 1.)
        } else {
            0.5
        };
        self
    }

    pub fn with_glass_generation(mut self, generation: Generation) -> Self {
        self.glass_generation = generation;
        self
    }

    /// Whether a docked sidebar or side panel is a sheet of glass that floats in its column, as in
    /// iOS 26, rather than the column itself.
    pub fn columns_float(&self) -> bool {
        self.glass_generation != Generation::Os27 && !self.reduce_transparency && !self.performance
    }

    /// The size, weight, line height and colour of a role.
    pub fn text(&self, role: TextRole) -> TextStyle {
        let (size, weight, secondary) = role.spec();
        TextStyle {
            family: if size >= 24. {
                display_font()
            } else {
                ui_font()
            },
            size: px(size),
            // Apple's own: 13 on 16, 11 on 14, 15 on 18, 30 on 36.
            line_height: px((size * 1.2).ceil()),
            weight,
            color: if secondary {
                self.colors.text_secondary
            } else {
                self.colors.text_primary
            },
        }
    }
}

// ── Colour ──────────────────────────────────────────────────────────────────────────────────

/// Semantic colours for one appearance. Windows palette: apps/goosic-windows/Goosic.Windows/
/// Styles/Palette.xaml (lines cited per field).
#[derive(Clone, Debug)]
pub struct Colors {
    /// Text, icons and every active state: the neutral "accent". Palette.xaml:19,71.
    pub text_primary: Hsla,
    /// Palette.xaml:37,89.
    pub text_secondary: Hsla,
    /// Not specified anywhere: primary at 45 % until UI_DESIGN.md names one.
    pub text_tertiary: Hsla,
    /// The neutral fill for a primary button, slider fill and selection marker.
    pub accent: Hsla,
    /// What sits on `accent`. Palette.xaml:29-30,81-82.
    pub on_accent: Hsla,
    /// The window and page. Palette.xaml:32,84.
    pub background: Hsla,
    /// Raised content such as cards behind text. Palette.xaml:35,87.
    pub fill: Hsla,
    /// Palette.xaml:36,88.
    pub fill_strong: Hsla,
    /// Hover on a row or a plain button.
    pub fill_hover: Hsla,
    /// The current sidebar entry or selected row. Palette.xaml:51,98.
    pub selection: Hsla,
    /// Hairline separators. Palette.xaml:38,90.
    pub hairline: Hsla,
    /// The rim on glass, used when glass is drawn solid. Palette.xaml:50,97.
    pub glass_border: Hsla,
    /// The solid stand-in for glass under reduced transparency: the Windows acrylic fallbacks,
    /// Palette.xaml:44-49,91-96.
    pub glass_solid: Hsla,
}

impl Colors {
    pub fn dark() -> Self {
        Self {
            text_primary: rgb(0xFFFFFF).into(),
            text_secondary: rgb(0x9E9EA7).into(),
            text_tertiary: rgba(0xFFFFFF73).into(),
            accent: rgb(0xFFFFFF).into(),
            on_accent: rgb(0x000000).into(),
            background: rgb(0x1C1C1C).into(),
            fill: rgba(0xFFFFFF0E).into(),
            fill_strong: rgba(0xFFFFFF1A).into(),
            fill_hover: rgba(0xFFFFFF0E).into(),
            selection: rgba(0xFFFFFF1A).into(),
            hairline: rgba(0xFFFFFF17).into(),
            glass_border: rgba(0xFFFFFF24).into(),
            glass_solid: rgb(0x252525).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            text_primary: rgb(0x1C1C1C).into(),
            text_secondary: rgb(0x5C5C66).into(),
            text_tertiary: rgba(0x1C1C1C73).into(),
            accent: rgb(0x1C1C1C).into(),
            on_accent: rgb(0xFFFFFF).into(),
            background: rgb(0xFBFBFD).into(),
            fill: rgba(0x0000000D).into(),
            fill_strong: rgba(0x0000001A).into(),
            fill_hover: rgba(0x0000000D).into(),
            selection: rgba(0x00000014).into(),
            hairline: rgba(0x0000001F).into(),
            glass_border: rgba(0x0000001A).into(),
            glass_solid: rgb(0xF1F1F5).into(),
        }
    }
}

/// The browse categories keep their colour in both themes. Palette.xaml:8-12.
pub mod category {
    use gpui::{rgb, Rgba};
    pub const EXPLORE: (u32, u32) = (0x326CB3, 0x008FFF);
    pub const CHARTS: (u32, u32) = (0xBD722F, 0xFF922A);
    pub const MOODS: (u32, u32) = (0xA92FB3, 0xD929EE);
    pub const NEW_RELEASES: (u32, u32) = (0xB82E52, 0xFF2D61);
    pub fn colors((from, to): (u32, u32)) -> (Rgba, Rgba) {
        (rgb(from), rgb(to))
    }
}

// ── Type ────────────────────────────────────────────────────────────────────────────────────

/// The family the interface is set in: the system's own on the Mac, Goosic's AG Pro elsewhere.
pub fn ui_font() -> &'static str {
    if crate::system::mac() {
        ".SystemUIFont"
    } else {
        "AG Pro"
    }
}

/// The family for bold text of 24 points and up. AG Pro has a tighter cut for it; the Mac's
/// system font changes its own shapes with size. Only semibold and bold exist.
pub fn display_font() -> &'static str {
    if crate::system::mac() {
        ".SystemUIFont"
    } else {
        "AG Pro Display"
    }
}

/// The shell's text roles: San Francisco on the Mac, AG Pro on Windows and Linux ([`ui_font`]).
/// Times and durations use tabular digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRole {
    /// Home, Explore, Search: 30 bold (UI_DESIGN.md; the WinUI 36 is the recorded gap).
    PageTitle,
    /// Album and playlist titles: 32 bold (UI_DESIGN.md).
    CollectionTitle,
    /// The artist's name over the hero: 52 bold (MainWindow.xaml:92).
    ArtistName,
    /// A shelf or section title: 15 semibold, the Mac's `.title3`.
    ShelfTitle,
    /// Under a page title: 11, secondary, the Mac's `.subheadline`.
    PageSubtitle,
    /// 11, the Mac's `.subheadline`.
    CardTitle,
    /// 10, secondary, the Mac's `.caption`.
    CardSubtitle,
    /// Row titles and running text: 13, the Mac's `.body`.
    Body,
    /// Secondary row text, counts, durations: 12, secondary, the Mac's `.callout`.
    Secondary,
    /// Button labels: 13 medium.
    Control,
    /// Player bar title: 13 semibold.
    PlayerTitle,
    /// Player bar artist: 12, secondary.
    PlayerSubtitle,
    /// Elapsed and remaining time: 10, secondary, tabular.
    Time,
    /// The account's name at the foot of the sidebar: 11 semibold.
    SidebarAccount,
    /// A sidebar section header: 11 semibold, secondary.
    SidebarHeader,
    /// Full-player lyrics: 48 bold (UI_DESIGN.md).
    LyricsFull,
    /// Side-panel lyrics: 25 bold (UI_DESIGN.md).
    LyricsPanel,
}

impl TextRole {
    /// Size in points, weight, and whether it is secondary text.
    fn spec(self) -> (f32, FontWeight, bool) {
        use FontWeight as W;
        match self {
            Self::PageTitle => (30., W::BOLD, false),
            Self::CollectionTitle => (32., W::BOLD, false),
            Self::ArtistName => (52., W::BOLD, false),
            Self::ShelfTitle => (15., W::SEMIBOLD, false),
            Self::PageSubtitle => (11., W::NORMAL, true),
            Self::CardTitle => (11., W::NORMAL, false),
            Self::CardSubtitle => (10., W::NORMAL, true),
            Self::Body => (13., W::NORMAL, false),
            Self::Secondary => (12., W::NORMAL, true),
            Self::Control => (13., W::MEDIUM, false),
            Self::PlayerTitle => (13., W::SEMIBOLD, false),
            Self::PlayerSubtitle => (12., W::NORMAL, true),
            Self::Time => (10., W::NORMAL, true),
            Self::SidebarAccount => (11., W::SEMIBOLD, false),
            Self::SidebarHeader => (11., W::SEMIBOLD, true),
            Self::LyricsFull => (48., W::BOLD, false),
            Self::LyricsPanel => (25., W::BOLD, false),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TextStyle {
    pub family: &'static str,
    pub size: Pixels,
    pub line_height: Pixels,
    pub weight: FontWeight,
    pub color: Hsla,
}

// ── Space, size, radius ─────────────────────────────────────────────────────────────────────

/// Spacing. The named values are the layout's; the scale is for everything inside components.
pub struct Space;

impl Space {
    pub const XXS: Pixels = px(2.);
    pub const XS: Pixels = px(4.);
    pub const S: Pixels = px(8.);
    pub const M: Pixels = px(12.);
    pub const L: Pixels = px(16.);
    pub const XL: Pixels = px(24.);

    /// The page's side margin: 24 (UI_DESIGN.md; WinUI's 26 is the recorded gap).
    pub const GUTTER: Pixels = px(24.);
    /// Between shelves: 28 (UI_DESIGN.md).
    pub const SHELF_GAP: Pixels = px(28.);
    /// From a shelf's title to its cards: 10 (NativeMacCatalogSurface.swift).
    pub const SHELF_TITLE_GAP: Pixels = px(10.);
    /// Between cards in a carousel: 16 (UI_DESIGN.md gives 16-18; WinUI's 14 is the gap).
    pub const CARD_GAP: Pixels = px(16.);
    /// Between artwork and the title under it: 6.
    pub const CARD_STACK_GAP: Pixels = px(6.);
    /// A grid of cards: columns 18 apart, rows 22.
    pub const GRID_COLUMN_GAP: Pixels = px(18.);
    pub const GRID_ROW_GAP: Pixels = px(22.);
}

/// Sizes and the window's breakpoints. WinUI rules from Presentation/WindowLayout.cs.
pub struct Size;

impl Size {
    /// The smallest a pointer target may be: the Mac's control canvas is 30-34, and Play
    /// and the panel buttons take the larger of the two.
    pub const MIN_HIT_TARGET: Pixels = px(32.);
    pub const TRANSPORT: Pixels = px(34.);
    pub const CONTROL_HEIGHT: Pixels = px(32.);
    /// A sidebar entry or a list row: 44 high (Controls.xaml).
    pub const ROW_HEIGHT: Pixels = px(44.);
    /// The account's picture in the sidebar.
    pub const AVATAR: Pixels = px(34.);
    /// A track row's artwork: 40 (NativeMacCatalogSurface.swift).
    pub const ROW_ARTWORK: Pixels = px(40.);
    /// Quick picks: columns of up to four songs, each 300 by 56 with 48 artwork, 6 between rows
    /// and 18 between columns (NativeMacCatalogSurface.swift, NativeMacTrackColumns).
    pub const TRACK_COLUMN_ROWS: usize = 4;
    pub const TRACK_COLUMN_WIDTH: Pixels = px(300.);
    pub const TRACK_COLUMN_ROW: Pixels = px(56.);
    pub const TRACK_COLUMN_ARTWORK: Pixels = px(48.);
    /// A mood or genre: 48 high, 170 to 260 wide, with a 6 stripe (NativeMacCategoryGrid).
    pub const TILE_HEIGHT: Pixels = px(48.);
    pub const TILE_MIN_WIDTH: Pixels = px(170.);
    pub const TILE_MAX_WIDTH: Pixels = px(260.);
    pub const TILE_STRIPE: Pixels = px(6.);
    /// A card's square artwork: 158 (UI_DESIGN.md: align density to the Mac; WinUI's 196 is
    /// the recorded gap). Video cards are 280 by 158.
    pub const CARD: Pixels = px(158.);
    pub const VIDEO_CARD_WIDTH: Pixels = px(280.);
    /// The player pill: 64 high, at most 740 wide, 20 from the sides and 12 from the bottom.
    pub const PLAYER_HEIGHT: Pixels = px(64.);
    pub const PLAYER_MAX_WIDTH: Pixels = px(740.);
    pub const PLAYER_SIDE_CLEARANCE: Pixels = px(20.);
    pub const PLAYER_BOTTOM_CLEARANCE: Pixels = px(12.);
    pub const PLAYER_COVER: Pixels = px(34.);
    /// The song and its timeline, between the transport and the panel buttons.
    pub const PLAYER_SONG_MAX_WIDTH: Pixels = px(370.);
    pub const PLAYER_VOLUME_SLIDER: Pixels = px(110.);
    /// With less room than this the pill puts its buttons on a row under the song, and grows to
    /// the stacked height (WindowLayout.cs, MainWindow.Layout.cs:109).
    pub const PLAYER_SINGLE_ROW_MINIMUM: Pixels = px(540.);
    pub const PLAYER_STACKED_HEIGHT: Pixels = px(102.);
    /// The player, the page's scroll clearance and a floating inspector use the same breakpoint.
    pub fn player_stacks(available: Pixels) -> bool {
        available < Self::PLAYER_SINGLE_ROW_MINIMUM
    }

    pub fn player_height(available: Pixels) -> Pixels {
        if Self::player_stacks(available) {
            Self::PLAYER_STACKED_HEIGHT
        } else {
            Self::PLAYER_HEIGHT
        }
    }

    /// The sidebar: 212 expanded, as on the Mac, with entries 32 high. Below the docking width it
    /// is a rail: a capsule 52 wide holding round 36 entries, so that their curves share a centre.
    pub const SIDEBAR_RAIL: Pixels = px(52.);
    pub const RAIL_ENTRY: Pixels = px(36.);
    pub const SIDEBAR_WIDTH: Pixels = px(212.);
    pub const SIDEBAR_ROW: Pixels = px(32.);
    pub const SIDEBAR_INSET: Pixels = px(8.);
    /// The band along the window's top edge that moves the window. The page runs up under it and
    /// fades out, so there is no bar: the Mac's unified toolbar height.
    pub const TITLE_BAR: Pixels = px(52.);
    /// Minimise, maximise and close, where the shell draws them: Windows' own caption size.
    pub const CAPTION_WIDTH: Pixels = px(46.);
    pub const CAPTION_HEIGHT: Pixels = px(32.);
    /// The side panel (Up Next, lyrics): 360.
    pub const SIDE_PANEL: Pixels = px(320.);
    /// The search field: at most 620 wide, at least 40 high.
    pub const SEARCH_MAX_WIDTH: Pixels = px(620.);
    pub const SEARCH_HEIGHT: Pixels = px(40.);
    /// The window: at least 552 by 560 (WindowLayout.cs:21,41).
    pub const WINDOW_MIN_WIDTH: Pixels = px(552.);
    pub const WINDOW_MIN_HEIGHT: Pixels = px(560.);
    /// Below 820 the layout is narrow; from 1008 the sidebar docks.
    pub const NARROW_BELOW: Pixels = px(820.);
    pub const SIDEBAR_DOCKS_FROM: Pixels = px(1008.);
    /// The mini player at rest: 320 by 154.
    pub const MINI_PLAYER_WIDTH: Pixels = px(320.);
    pub const MINI_PLAYER_HEIGHT: Pixels = px(154.);
}

/// Corner radii.
pub struct Radius;

impl Radius {
    /// Card artwork: 8 (NativeMacCatalogSurface.swift; ShellViewModel.cs grid). Artists are
    /// circles.
    pub const ARTWORK: Pixels = px(8.);
    /// Row artwork: 5.
    pub const ROW_ARTWORK: Pixels = px(5.);
    /// Row hover and selection: 8.
    pub const ROW: Pixels = px(8.);
    /// The sidebar's selection: 6.
    pub const SIDEBAR_ROW: Pixels = px(6.);
    pub const CONTROL: Pixels = px(8.);
    /// The search field: 8 on Windows and Linux; the Mac keeps its capsule (UI_DESIGN.md).
    pub const SEARCH: Pixels = px(8.);
    pub const PLAYER: Pixels = px(28.);
    pub const SIDEBAR: Pixels = px(14.);
    pub const POPOVER: Pixels = px(12.);
    pub const VOLUME_FLYOUT: Pixels = px(26.);
    pub const SETTINGS_CARD: Pixels = px(6.);
    pub const COVER: Pixels = px(12.);
}

// ── Glass ───────────────────────────────────────────────────────────────────────────────────

/// The surfaces that are glass (UI_DESIGN.md), each with the SparkGlass preset that draws it.
/// Settings groups, cards and content are never glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glass {
    /// The docked sidebar: square, no shadow.
    Sidebar,
    /// The sidebar floating over content below the docking width.
    SidebarOverlay,
    /// The collapsed sidebar's icons: a capsule over the page.
    Rail,
    /// Up Next and lyrics.
    SidePanel,
    PlayerPill,
    /// The player in two rows, in a narrow window.
    PlayerStacked,
    Search,
    /// The category selector.
    Segmented,
    /// A floating capsule of controls, such as the volume flyout.
    Capsule,
    /// A round control over content.
    Control,
    /// The full player's clear glass, which stays light over artwork.
    ClearCapsule,
    ClearCircle,
    /// Notices, the find bar, popovers and menus.
    Card,
}

impl Glass {
    /// The SparkGlass surface this is.
    pub fn material(self) -> spark_glass::Glass {
        match self {
            Self::Sidebar => spark_glass::Glass::Sidebar,
            Self::SidebarOverlay => spark_glass::Glass::SidebarOverlay,
            Self::Rail => spark_glass::Glass::Capsule,
            Self::SidePanel => spark_glass::Glass::SidePanel,
            Self::PlayerPill => spark_glass::Glass::PlayerPill,
            Self::PlayerStacked => spark_glass::Glass::PlayerStacked,
            Self::Search => spark_glass::Glass::Search,
            Self::Segmented => spark_glass::Glass::Segmented,
            Self::Capsule => spark_glass::Glass::Capsule,
            Self::Control => spark_glass::Glass::Control,
            Self::ClearCapsule => spark_glass::Glass::ClearCapsule,
            Self::ClearCircle => spark_glass::Glass::ClearCircle,
            Self::Card => spark_glass::Glass::Card,
        }
    }

    /// How much a plain tint covers in Performance mode. Text has to stay readable over anything
    /// that passes beneath it unblurred; a control over artwork holds one glyph and stays light.
    pub fn plain_opacity(self) -> f32 {
        match self {
            Self::ClearCapsule | Self::ClearCircle | Self::Control => 0.6,
            _ => 0.97,
        }
    }

    /// The radius a stand-in uses under reduced transparency and in Performance mode.
    pub fn solid_radius(self) -> Option<Pixels> {
        match self {
            Self::Sidebar | Self::SidePanel => Some(px(0.)),
            Self::SidebarOverlay => Some(Radius::SIDEBAR),
            Self::PlayerPill => Some(Radius::PLAYER),
            Self::PlayerStacked | Self::Card => Some(Radius::POPOVER),
            Self::Search => Some(Radius::SEARCH),
            Self::Segmented
            | Self::Rail
            | Self::Capsule
            | Self::Control
            | Self::ClearCapsule
            | Self::ClearCircle => None,
        }
    }
}

// ── Motion ──────────────────────────────────────────────────────────────────────────────────

/// Named motions. Whatever moves or changes size is on a spring, which sets off and comes to rest
/// without a jerk and, interrupted, goes on at the speed it had. It bounces only where that says
/// something, and never by more than 0.3. Under reduced motion every one of them lands at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// The full player slides from the window's foot, and back, as one piece.
    FullPlayerSlide,
    /// Light under the pointer, and the volume capsule.
    Hover,
    /// Page arrival: headings rise 22 and items 44.
    PageArrival,
    /// A menu, a dialog, a popover or the sidebar over the page.
    Popup,
    /// The edge of a selection marker that moves first, and the one that catches up.
    MarkerLeads,
    MarkerFollows,
    /// A picker's lift sliding to the segment chosen: SwiftUI's snappy spring.
    Segment,
    /// What a picker chose between coming in under it.
    TabContent,
    /// The side panel, and the full player's own.
    PanelSwap,
    /// A lyric line lit or dimmed.
    LyricsLine,
    /// A button pressed and let go.
    Press,
    /// One symbol takes another's place.
    Symbol,
    /// A switch's knob, and the timeline as it thickens.
    Toggle,
    /// A notice rises from the player.
    Notice,
    /// The full player's cover steps back while paused, and springs forward.
    Cover,
    /// The player bar's cover under the pointer.
    Lift,
    /// One song's artwork behind the page gives way to the next's.
    Backdrop,
    /// The same in the full player, where that is the whole window.
    Song,
    /// A shelf's arrow.
    Shelf,
    /// The Taste Card's colours open over its empty sheet.
    Bloom,
    /// A pick rises into its place, on the card and in the list beside it, or moves to another.
    Settle,
    /// The circle beside the player comes out of it, and goes back in.
    Drop,
    /// That circle opens into its menu, and closes.
    Morph,
    /// The menu falls back into its place after it.
    MorphSettle,
    /// A light runs along the rim of its glass.
    Glint,
    /// A menu or a popover opens out of what was pressed, and folds back into it. Everything else
    /// that was over the page leaves as fast.
    Unfold,
    Fold,
    /// The sidebar's glass gathers into the rail's capsule or spreads out of it, and a floating
    /// panel comes over the page.
    Gather,
    /// A dialog comes up over the page.
    Rise,
    /// A row slides to its new place in a list.
    Reorder,
}

enum Curve {
    /// For light and colour that cross once, which nothing interrupts.
    EaseInOut,
    /// SwiftUI's spring: its duration is the period, and it bounces by this much.
    Spring(f32),
}

impl Motion {
    pub const ALL: [Motion; 30] = [
        Self::FullPlayerSlide,
        Self::Hover,
        Self::PageArrival,
        Self::Popup,
        Self::MarkerLeads,
        Self::MarkerFollows,
        Self::Segment,
        Self::TabContent,
        Self::PanelSwap,
        Self::LyricsLine,
        Self::Press,
        Self::Symbol,
        Self::Toggle,
        Self::Notice,
        Self::Cover,
        Self::Lift,
        Self::Backdrop,
        Self::Song,
        Self::Shelf,
        Self::Bloom,
        Self::Settle,
        Self::Drop,
        Self::Morph,
        Self::MorphSettle,
        Self::Unfold,
        Self::Glint,
        Self::Fold,
        Self::Gather,
        Self::Rise,
        Self::Reorder,
    ];

    fn shape(self) -> (u64, Curve) {
        match self {
            Self::FullPlayerSlide => (380, Curve::Spring(0.)),
            Self::Hover => (160, Curve::Spring(0.)),
            Self::PageArrival => (210, Curve::Spring(0.)),
            Self::Popup => (140, Curve::Spring(0.)),
            Self::MarkerLeads => (70, Curve::Spring(0.)),
            Self::MarkerFollows => (240, Curve::Spring(0.)),
            Self::Segment => (340, Curve::Spring(0.15)),
            Self::TabContent => (240, Curve::Spring(0.)),
            Self::PanelSwap => (320, Curve::Spring(0.)),
            Self::LyricsLine => (400, Curve::Spring(0.)),
            Self::Press => (220, Curve::Spring(0.25)),
            Self::Symbol => (280, Curve::Spring(0.)),
            Self::Toggle => (240, Curve::Spring(0.15)),
            Self::Notice => (360, Curve::Spring(0.3)),
            Self::Cover => (500, Curve::Spring(0.25)),
            Self::Lift => (240, Curve::Spring(0.3)),
            Self::Backdrop => (600, Curve::EaseInOut),
            Self::Song => (900, Curve::EaseInOut),
            Self::Shelf => (380, Curve::Spring(0.)),
            Self::Bloom => (1100, Curve::EaseInOut),
            Self::Settle => (520, Curve::Spring(0.)),
            Self::Drop => (880, Curve::Spring(0.3)),
            // Both fitted to iOS's own menu opening out of its button, frame by frame. What the
            // first is ahead of the second by is the bounce.
            Self::Morph => (340, Curve::Spring(0.2)),
            Self::MorphSettle => (440, Curve::Spring(0.2)),
            Self::Glint => (900, Curve::EaseInOut),
            Self::Unfold => (340, Curve::Spring(0.15)),
            Self::Fold => (300, Curve::Spring(0.)),
            Self::Gather => (380, Curve::Spring(0.25)),
            Self::Rise => (360, Curve::Spring(0.3)),
            Self::Reorder => (340, Curve::Spring(0.)),
        }
    }

    /// How long until it has visibly arrived. A spring goes on past its period.
    pub fn settles(self) -> std::time::Duration {
        let (ms, curve) = self.shape();
        std::time::Duration::from_millis(match curve {
            Curve::Spring(_) => ms * 3 / 2,
            _ => ms,
        })
    }

    /// The part of the way covered after `elapsed`, or nothing once it has arrived.
    pub fn progress(self, elapsed: std::time::Duration) -> Option<f32> {
        self.travel(elapsed, -1., 0.).map(|(off, _)| 1. + off)
    }

    /// How far from its target something is after `elapsed`, and its speed a second, when it set off
    /// `off` from it at `speed`. Nothing once it has arrived.
    pub fn travel(self, elapsed: std::time::Duration, off: f32, speed: f32) -> Option<(f32, f32)> {
        if elapsed >= self.settles() {
            return None;
        }
        let (ms, curve) = self.shape();
        let (time, period) = (elapsed.as_secs_f32(), ms as f32 / 1000.);
        let turn = std::f32::consts::TAU / period;
        Some(match curve {
            // Only a spring can take a speed over.
            Curve::EaseInOut => {
                let part = time / period;
                let left = 1. - part * part * (3. - 2. * part);
                (off * left, -off * 6. * part * (1. - part) / period)
            }
            Curve::Spring(bounce) if bounce <= 0. => {
                let fades = (-turn * time).exp();
                let push = speed + turn * off;
                (
                    (off + push * time) * fades,
                    (speed - turn * push * time) * fades,
                )
            }
            Curve::Spring(bounce) => {
                let slows = (1. - bounce) * turn;
                let swings = turn * (1. - (1. - bounce).powi(2)).sqrt();
                let fades = (-slows * time).exp();
                let (sin, cos) = (swings * time).sin_cos();
                let push = (speed + slows * off) / swings;
                let at = off * cos + push * sin;
                let turns = swings * (push * cos - off * sin);
                (at * fades, (turns - slows * at) * fades)
            }
        })
    }

    /// The most speed it takes over for a way this long: about what it reaches on that by itself. A
    /// slow motion that follows a quick one would else be thrown far past its target.
    pub(crate) fn top_speed(self, way: f32) -> f32 {
        way.abs() * std::f32::consts::PI * 1000. / self.shape().0 as f32
    }
}

/// How far page arrival moves headings and items (NavigationMotionRules.cs:6-8).
pub const ARRIVAL_HEADING_RISE: Pixels = px(22.);
pub const ARRIVAL_ITEM_RISE: Pixels = px(44.);
/// A tab's content is already where the eye is, so it rises only a little.
pub const TAB_RISE: Pixels = px(10.);
/// How lit that content is as it starts.
pub const TAB_OPACITY: f32 = 0.35;

/// The volume slider's gain is the position cubed; the rule is `volume_gain` in
/// goosic-shell-support, which the shell calls. Named here so no one reimplements it.
pub const VOLUME_STEP: f32 = 0.05;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_light_control_keeps_global_accessibility_options() {
        let mut dark = Theme::new(true).with_glass_tint(0.25);
        dark.reduce_motion = true;
        dark.reduce_transparency = true;
        dark.increase_contrast = true;
        dark.performance = true;
        let light = dark.with_appearance(false);
        assert!(!light.dark);
        assert_eq!(light.colors.text_primary, Colors::light().text_primary);
        assert!(
            light.reduce_motion
                && light.reduce_transparency
                && light.increase_contrast
                && light.performance
        );
        assert_eq!(light.glass_tint, 0.25);
    }

    #[test]
    fn there_is_no_colour_accent() {
        for colors in [Colors::dark(), Colors::light()] {
            assert_eq!(
                colors.accent, colors.text_primary,
                "the accent is the neutral primary"
            );
        }
    }

    #[test]
    fn every_glass_surface_has_a_preset() {
        use Glass::*;
        for glass in [
            Sidebar,
            SidebarOverlay,
            SidePanel,
            PlayerPill,
            PlayerStacked,
            Search,
            Segmented,
            Capsule,
            Control,
            ClearCapsule,
            ClearCircle,
            Card,
        ] {
            let _ = glass.material();
        }
    }
}
