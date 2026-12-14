//! SparkGlass, Analogic Goose's Liquid Glass material engine, vendored for the Linux shell.
//!
//! These files are SparkGlass's platform-neutral scene vocabulary (`glass.rs`), its `glow` GL
//! backend (`gl/`) and its three fragment shaders, copied unchanged from
//! <https://github.com/AnalogicGoose/SparkGlass> at commit
//! `cf5a54fb4f5fd5a45871bbcdbc36198dc4d91edf`, under the MIT license in `LICENSE` beside them.
//! Only the module paths and the shaders' `include_str!` paths were adjusted to this location,
//! and three things marked "Goosic addition" were added: `GlGlassRenderer::destroy`, because
//! upstream has no teardown yet, a restatement of the GLSL ES shaders for the desktop GL core
//! contexts GDK usually hands out (`gl/shader.rs`), and an outline in `glass.frag` whose three
//! rings burn once where they overlap, so a capsule's sides are no darker than its top.
//!
//! They are copied rather than depended on because the SparkGlass crate also builds its
//! Macroquad reference app, which would pull Macroquad and its windowing stack into a Flatpak
//! that never runs it. Update by copying the same files from a newer SparkGlass commit and
//! changing the commit above, then re-apply the additions; do not edit the material here
//! otherwise, so the two stay comparable.
//!
//! The shell's side of the contract (the GL context, the backdrop texture and handing the result
//! back to GTK) is in `liquid_glass.rs`.

// SparkGlass's API is wider than the shell uses (groups, interaction states, the hit testing its
// reference app needs). Keeping the files whole is the point, so unused parts are expected.
#![allow(dead_code, unused_imports, clippy::all)]

pub mod gl;
pub mod glass;
