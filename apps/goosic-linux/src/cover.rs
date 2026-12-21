/*
 * cover.rs — the rule that asks YouTube's image servers for a larger cover, and the sampling
 * that tints an artist page from its banner.
 *
 * getHighResVariant is ported from the previous Goosic application
 * (src/components/shared/thumbnail.tsx), as apps/goosic-swift's NowPlayingMesh.swift has it.
 *
 * Copyright (C) Oscar Mantilla, George Shyshov, and Goosic contributors.
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of
 * the GNU General Public License as published by the Free Software Foundation, version 3.
 *
 * This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
 * without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
 * See the GNU General Public License for more details. A copy is in LICENSE-GPL-3.0 at the
 * repository root.
 */

use gtk::gdk;
use gtk::prelude::*;

/// The side banners are sampled down to before their tint is read.
pub const SAMPLE_SIDE: usize = 48;

/// A larger render of a YouTube Music cover, or `None` when no upgrade applies.
pub fn high_resolution_variant(url: &str, size: u32) -> Option<String> {
    if let Some(pos) = url.find("=w") {
        let rest = &url[pos + 2..];
        let w_digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if w_digits > 0 && rest[w_digits..].starts_with("-h") {
            let after_h = &rest[w_digits + 2..];
            let h_digits = after_h.bytes().take_while(|b| b.is_ascii_digit()).count();
            if h_digits > 0 {
                let end = pos + 2 + w_digits + 2 + h_digits;
                return Some(format!("{}=w{size}-h{size}{}", &url[..pos], &url[end..]));
            }
        }
    }
    if let Some(pos) = url.find("=s") {
        let rest = &url[pos + 2..];
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 {
            let end = pos + 2 + digits;
            return Some(format!("{}=s{size}{}", &url[..pos], &url[end..]));
        }
    }
    if let Some(vi) = url.find("/vi/") {
        let after_vi = &url[vi + 4..];
        if let Some(slash) = after_vi.find('/') {
            let file = &after_vi[slash + 1..];
            if let Some(dot_jpg) = file.find(".jpg") {
                if !file[..dot_jpg].contains('/') && !file[..dot_jpg].contains('.') {
                    let prefix = &url[..vi + 4 + slash + 1];
                    let suffix = &file[dot_jpg + 4..];
                    return Some(format!("{prefix}maxresdefault.jpg{suffix}"));
                }
            }
        }
    }
    if (url.contains("lh3.googleusercontent.com") || url.contains("yt3.ggpht.com"))
        && !url.contains('=')
    {
        return Some(format!("{url}=w{size}-h{size}-l90-rj"));
    }
    None
}

/// Samples a `gdk::Texture` down to a `SAMPLE_SIDE x SAMPLE_SIDE` RGBA buffer in pure Rust.
/// `gdk::Texture::download` writes BGRA premultiplied bytes (`B8G8R8A8` on little-endian);
/// swapping B and R recovers RGBA cleanly for palette extraction and artist hero tinting.
pub fn sample_texture_rgba(texture: &gdk::Texture) -> Option<(Vec<u8>, usize, usize)> {
    let w = usize::try_from(texture.width()).ok()?;
    let h = usize::try_from(texture.height()).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let stride = w.checked_mul(4)?;
    let mut raw = vec![0u8; stride.checked_mul(h)?];
    texture.download(&mut raw, stride);

    let out_w = SAMPLE_SIDE.min(w);
    let out_h = SAMPLE_SIDE.min(h);
    let mut rgba = vec![0u8; out_w * out_h * 4];
    for oy in 0..out_h {
        let sy = (oy * h) / out_h;
        for ox in 0..out_w {
            let sx = (ox * w) / out_w;
            let src = sy * stride + sx * 4;
            let dst = (oy * out_w + ox) * 4;
            let b = raw[src];
            let g = raw[src + 1];
            let r = raw[src + 2];
            let a = raw[src + 3];
            rgba[dst] = r;
            rgba[dst + 1] = g;
            rgba[dst + 2] = b;
            rgba[dst + 3] = a;
        }
    }
    Some((rgba, out_w, out_h))
}

/// Samples the dominant artist page tint colour from a banner/portrait texture using
/// `goosic_shell_support::hero::tint`.
pub fn sample_hero_tint(texture: &gdk::Texture) -> Option<(f32, f32, f32)> {
    let (rgba, w, h) = sample_texture_rgba(texture)?;
    let [r, g, b] = goosic_shell_support::hero::tint(&rgba, w, h)?;
    Some((
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_resolution_variant_upgrades_google_and_youtube_urls() {
        assert_eq!(
            high_resolution_variant(
                "https://lh3.googleusercontent.com/abc=w120-h120-l90-rj",
                1080
            )
            .as_deref(),
            Some("https://lh3.googleusercontent.com/abc=w1080-h1080-l90-rj")
        );
        assert_eq!(
            high_resolution_variant("https://yt3.ggpht.com/xyz=s120-c-k", 1080).as_deref(),
            Some("https://yt3.ggpht.com/xyz=s1080-c-k")
        );
        assert_eq!(
            high_resolution_variant("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg", 1080)
                .as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg")
        );
        assert_eq!(
            high_resolution_variant("https://lh3.googleusercontent.com/bare", 1080).as_deref(),
            Some("https://lh3.googleusercontent.com/bare=w1080-h1080-l90-rj")
        );
    }
}
