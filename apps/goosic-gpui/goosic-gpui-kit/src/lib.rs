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
//! - **Still to come in phase 1**, with these names: `TextField` (with input-method support,
//!   ported from GPUI's `examples/input.rs`), `Menu` and `ContextMenu`, `Popover`, `Tooltip`,
//!   `Tabs` and `Segmented`, `ScrollView` with edge fades, `Toast`, `Skeleton`, `HeroHeader`,
//!   an icon set, keyboard focus rings, and the fix for GPUI publishing its accessibility tree
//!   only after the first request.
//!
//! Changing a name or a signature here is a contract change: a pull request titled
//! `contract: …` that Codex and Gemini approve.

pub mod components;
mod glass;
pub mod tokens;

pub use components::{
    Artwork, Button, ButtonStyle, Card, Heading, IconButton, ListRow, OnChange, OnClick, Shelf,
    Slider, Switch,
};
pub use glass::glass_surface;
pub use spark_glass::GlassPreset;
pub use tokens::{Glass, Motion, Radius, Size, Space, TextRole, TextStyle, Theme};
