//! Goosic's components and design tokens for GPUI: contracts C3 and C4 of
//! docs/GPUI_SHELL_PLAN.md.
//!
//! Nothing here knows about Goosic's state, its service or its web host. A component takes values
//! and callbacks; the shell binds them to `ShellState`. That keeps the kit testable on its own and
//! keeps every rule where AGENTS.md puts rules, in goosic-shell-support.
//!
//! # The contract
//!
//! - **Tokens** ([`tokens`]): [`Theme`] is a GPUI global; every colour, size, radius, glass
//!   surface and motion comes from it or from the constants beside it. A screen never writes a
//!   colour or a size of its own.
//! - **Components** ([`components`]): [`Button`], [`IconButton`], [`Switch`], [`Slider`],
//!   [`Card`], [`Shelf`], [`Tile`], [`ListRow`], [`Heading`], and [`glass_surface`]. Each interactive one
//!   takes its accessible name in its constructor.
//! - **Fields, scrolling and overlays:** [`TextField`] (an entity, with input-method support,
//!   adapted from GPUI's `examples/input.rs`; [`init`] binds its keys),
//!   [`ScrollView`] with edge fades, [`Segmented`], [`Popover`], [`Menu`] (also the context menu),
//!   [`tooltip`] and [`Toast`].
//! - **Long pages** ([`sight`]): [`Sight`] tells a page which of its sections, rows and cards are
//!   near the window, and it builds only those.
//! - **Decor** ([`decor`]): `Skeleton` for loading pages and `HeroHeader` for an artist.
//! - **Icons** ([`icons`]): [`Icon`], drawn by [`icon`] and taken by every control through
//!   [`Glyph`]. The application must be given [`Assets`], or none of them draw.
//! - **Keyboard** ([`keys`]): call [`init`] once at start-up and wrap each window's root in
//!   [`focus_navigation`]; every control shows a ring for keyboard focus only.
//!
//! Changing a name or a signature here is a contract change: a pull request titled
//! `contract: …` that Codex and Gemini approve.

pub mod components;
pub mod decor;
mod glass;
pub mod icons;
pub mod keys;
pub mod lens;
pub mod motion;
mod origin;
pub mod overlay;
mod return_menu;
pub mod scroll;
pub mod segmented;
pub mod sight;
pub mod system;
pub mod text_field;
pub mod themed;
pub mod timeline;
pub mod tokens;
pub mod track_row;
pub mod unfold;

pub use components::{
    artwork, picture, AccountRow, Artwork, Button, ButtonStyle, Card, Face, Glyph, Heading,
    IconButton, ListRow, OnChange, OnClick, Person, Shelf, Slider, Switch, TextLink, Tile,
};
pub use glass::{
    column_inset, glass_surface, glass_surface_joined, glass_surface_moving, glass_surface_rounded,
    keep_glass_lit, set_see_through, GlassJoin,
};
pub use icons::{icon, Assets, Icon};
pub use keys::{focus_navigation, focus_region, init, song_has_focus};
pub use origin::{Origin, Outline, Source, Spot};
pub use overlay::{hush_tooltips, tooltip, Menu, MenuItem, Opening, Popover, Toast};
pub use return_menu::{ReturnMenu, WayTo};
pub use scroll::ScrollView;
pub use segmented::Segmented;
pub use sight::Sight;
pub use text_field::{TextField, TextFieldEvent};
pub use themed::themed;
pub use timeline::Timeline;
pub use tokens::{
    display_font, ui_font, Glass, Motion, Radius, Size, Space, TextRole, TextStyle, Theme,
};
pub use track_row::{explicit_badge, Lead, TrackRow, UNAVAILABLE_OPACITY};
