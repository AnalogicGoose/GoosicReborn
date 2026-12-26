//! Curated release media, independent of GPUI and network/working directory.
//! See assets/release-showcase/README.md before extending this table.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Showcase {
    /// Used only when the archival notes open with installation instructions
    /// rather than an editorial lede. The full original notes remain intact.
    pub(crate) title: Option<&'static str>,
    pub(crate) image: Option<ShowcaseImage>,
}

/// A wide picture, whose edges the page carries on and whose colours it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShowcaseImage {
    pub(crate) name: &'static str,
    /// What is in it, said at the page's foot and to assistive technology.
    pub(crate) caption: &'static str,
    /// Known before it is decoded, so the words never move.
    pub(crate) size: (u32, u32),
    pub(crate) bytes: &'static [u8],
}

/// Also what a release with no picture of its own takes its colours from.
pub(crate) const ICON: ShowcaseImage = ShowcaseImage {
    name: "app-icon",
    caption: "The Goosic icon. There is no screenshot from this release.",
    size: (1500, 640),
    bytes: include_bytes!("../../../assets/release-showcase/app-icon.jpg"),
};
const FULL_PLAYER: ShowcaseImage = ShowcaseImage {
    name: "mac-full-player",
    caption: "Goosic 0.4.7 on Mac. The song and its cover are made up for the picture.",
    size: (1500, 720),
    bytes: include_bytes!("../../../assets/release-showcase/mac-full-player.jpg"),
};
const MINI_PLAYER: ShowcaseImage = ShowcaseImage {
    name: "mac-mini-player",
    caption: "Goosic 0.4.8 on Mac. The song and its cover are made up for the picture.",
    size: (1500, 637),
    bytes: include_bytes!("../../../assets/release-showcase/mac-mini-player.jpg"),
};
const CHRISTMAS: ShowcaseImage = ShowcaseImage {
    name: "mac-christmas",
    caption: "The Christmas greeting in Goosic 0.4.9 on Mac.",
    size: (1500, 640),
    bytes: include_bytes!("../../../assets/release-showcase/mac-christmas.jpg"),
};

// Any larger addition needs an explicit review of packaged size and decode memory.
const _: () = assert!(
    ICON.bytes.len() + FULL_PLAYER.bytes.len() + MINI_PLAYER.bytes.len() + CHRISTMAS.bytes.len()
        <= 512 * 1024
);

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
        "0.4.7" => (None, Some(FULL_PLAYER)),
        "0.4.8" => (None, Some(MINI_PLAYER)),
        "0.4.9" => (None, Some(CHRISTMAS)),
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
    fn each_release_shows_its_own_picture() {
        let picture = |version| for_version(version, true).unwrap().image;
        assert_eq!(picture("0.1.0"), Some(ICON));
        assert_eq!(picture("0.4.7"), Some(FULL_PLAYER));
        assert_eq!(picture("0.4.8"), Some(MINI_PLAYER));
        assert_eq!(picture("0.4.9"), Some(CHRISTMAS));
        assert!(CHRISTMAS.caption.contains("0.4.9"));
        assert!(FULL_PLAYER.caption.contains("0.4.7"));
        assert!(MINI_PLAYER.caption.contains("0.4.8"));
    }

    #[test]
    fn pictures_are_small_and_of_the_size_they_say() {
        for picture in [ICON, FULL_PLAYER, MINI_PLAYER, CHRISTMAS] {
            assert!(picture.bytes.len() < 256 * 1024, "{}", picture.name);
            let decoded = image::load_from_memory(picture.bytes).unwrap();
            assert_eq!((decoded.width(), decoded.height()), picture.size);
        }
    }
}
