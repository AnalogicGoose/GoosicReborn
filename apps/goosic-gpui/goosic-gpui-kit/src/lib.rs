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
//!   [`Card`], [`Shelf`], [`ListRow`], [`Heading`], and [`glass_surface`]. Each interactive one
//!   takes its accessible name in its constructor.
//! - **Fields, scrolling and overlays:** [`TextField`] (an entity, with input-method support,
//!   adapted from GPUI's `examples/input.rs`; call [`text_field::bind_keys`] once at start-up),
//!   [`ScrollView`] with edge fades, [`Segmented`], [`Popover`], [`Menu`] (also the context menu),
//!   [`tooltip`] and [`Toast`].
//! - **Still to come**, with these names: `Skeleton`, `HeroHeader`, the icon set, and focus
//!   rings on every interactive component.
//!
//! Changing a name or a signature here is a contract change: a pull request titled
//! `contract: …` that Codex and Gemini approve.

pub mod components;
pub mod decor;
mod glass;
pub mod icons;
pub mod keys;
pub mod overlay;
pub mod scroll;
pub mod segmented;
pub mod text_field;
pub mod tokens;

pub use components::{
    Artwork, Button, ButtonStyle, Card, Heading, IconButton, ListRow, OnChange, OnClick, Shelf,
    Slider, Switch,
};
pub use glass::glass_surface;
pub use icons::{icon, Assets, Icon};
pub use keys::{focus_navigation, init};
pub use overlay::{tooltip, Menu, MenuItem, Popover, Toast};
pub use scroll::ScrollView;
pub use segmented::Segmented;
pub use spark_glass::GlassPreset;
pub use text_field::{TextField, TextFieldEvent};
pub use tokens::{Glass, Motion, Radius, Size, Space, TextRole, TextStyle, Theme};
