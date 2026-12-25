//! Curated release media, independent of GPUI and network/working directory.
//! See assets/release-showcase/README.md before extending this table.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Showcase {
    /// Used only when the archival notes open with installation instructions
    /// rather than an editorial lede. The full original notes remain intact.
    pub(crate) title: Option<&'static str>,
    pub(crate) image: Option<ShowcaseImage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShowcaseImage {
    pub(crate) caption: &'static str,
    pub(crate) is_icon: bool,
    pub(crate) bytes: &'static [u8],
    pub(super) picture: Picture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Picture {
    Icon,
    Player,
    Artist,
}

const ICON: ShowcaseImage = ShowcaseImage {
    picture: Picture::Icon,
    is_icon: true,
    caption: "Goosic app icon from the release archive.",
    bytes: include_bytes!("../../../assets/release-showcase/archive-icon.png"),
};
const PLAYER: ShowcaseImage = ShowcaseImage {
    picture: Picture::Player,
    is_icon: false,
    caption: "Full-player controls on Mac, from the 0.4.7 guide.",
    bytes: include_bytes!("../../../assets/release-showcase/macos-transport.png"),
};
const ARTIST: ShowcaseImage = ShowcaseImage {
    picture: Picture::Artist,
    is_icon: false,
    caption: "Artist controls on Mac. The 0.4.8 guide retained this 0.4.7 screenshot.",
    bytes: include_bytes!("../../../assets/release-showcase/macos-artist-controls.png"),
};

// Any larger addition needs an explicit review of packaged size and decode memory.
const _: () = assert!(ICON.bytes.len() + PLAYER.bytes.len() + ARTIST.bytes.len() <= 512 * 1024);

/// Both the bundled channel and an exact final-version key must agree. A
/// prerelease accidentally marked stable must never acquire the presentation.
pub(super) fn for_version(version: &str, is_stable: bool) -> Option<Showcase> {
    if !is_stable || !is_final_version(version) {
        return None;
    }
    let (title, image) = match version {
        "0.1.0" => (Some("Goosic comes to Windows"), Some(ICON)),
        "0.2.0" => (Some("Goosic can now update itself"), Some(ICON)),
        "0.2.1" => (Some("Edit your playlists"), Some(ICON)),
        "0.2.2" => (Some("A mini player for Windows"), Some(ICON)),
        "0.2.3" => (Some("Your media keys, back in control"), Some(ICON)),
        "0.2.5" => (Some("Next and Previous follow your queue"), Some(ICON)),
        "0.2.6" => (Some("Volume without moving the player"), Some(ICON)),
        "0.2.7" => (Some("A compact player for Windows"), Some(ICON)),
        "0.2.8" => (Some("Search beyond the first twenty results"), Some(ICON)),
        "0.2.9" | "0.3.0" | "0.3.1" | "0.3.2" | "0.4.0" | "0.4.1" | "0.4.2" | "0.4.3" | "0.4.4"
        | "0.4.5" | "0.4.6" => (None, Some(ICON)),
        "0.4.7" => (None, Some(PLAYER)),
        "0.4.8" => (None, Some(ARTIST)),
        // A new stable automatically gets its own published notes and layout.
        // Never silently backfill it with another release's capture.
        _ => (None, None),
    };
    Some(Showcase { title, image })
}

fn is_final_version(version: &str) -> bool {
    let mut parts = version.split('.');
    (0..3).all(|_| {
        parts.next().is_some_and(|part| {
            !part.is_empty()
                && (part == "0" || !part.starts_with('0'))
                && part.bytes().all(|b| b.is_ascii_digit())
                && part.parse::<u64>().is_ok()
        })
    }) && parts.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_channel_and_exact_final_tag_must_agree() {
        assert!(for_version("0.4.8", false).is_none());
        for key in [
            "0.4.8-beta.7",
            "0.5.0-beta.2",
            "0.5.0-rc.1",
            "0.2.4_MACOS_ALPHA_1",
            "0.5.0+build.1",
            "nightly",
            "01.2.3",
            "0.4",
            "0.4.8.1",
            "0..8",
            "../0.4.8",
        ] {
            assert!(for_version(key, true).is_none(), "{key}");
        }
        assert_eq!(
            for_version("1.0.0", true),
            Some(Showcase {
                title: None,
                image: None
            })
        );
    }

    #[test]
    fn archive_and_screenshot_media_are_not_interchangeable() {
        let older = for_version("0.1.0", true).unwrap();
        assert!(older.title.is_some());
        assert_eq!(older.image.unwrap().picture, Picture::Icon);
        assert!(older.image.unwrap().is_icon);
        let player = for_version("0.4.7", true).unwrap().image.unwrap();
        let artist = for_version("0.4.8", true).unwrap().image.unwrap();
        assert!(!player.is_icon && !artist.is_icon);
        assert_eq!(
            (player.picture, artist.picture),
            (Picture::Player, Picture::Artist)
        );
        assert!(artist.caption.contains("0.4.7"));
    }

    #[test]
    fn pictures_have_bounded_pixel_and_file_sizes() {
        for (image, width, height) in [
            (ICON, 256u32, 256u32),
            (PLAYER, 571, 235),
            (ARTIST, 590, 284),
        ] {
            assert!(image.bytes.len() < 256 * 1024);
            assert_eq!(&image.bytes[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(&image.bytes[12..16], b"IHDR");
            assert_eq!(
                u32::from_be_bytes(image.bytes[16..20].try_into().unwrap()),
                width
            );
            assert_eq!(
                u32::from_be_bytes(image.bytes[20..24].try_into().unwrap()),
                height
            );
        }
    }
}
