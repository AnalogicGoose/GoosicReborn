//! The native Changelog's optional, offline stable-release art direction.
//! Existing release notes remain the only source of release details. No URLs
//! or file paths from release markdown are interpreted as image resources.

mod catalog;

use super::{ReleaseChannel, ReleaseNotes};
use catalog::Picture;
pub(crate) use catalog::{Showcase, ShowcaseImage};
use gpui::{Image, ImageFormat};
use std::sync::{Arc, OnceLock};

pub(crate) fn for_release(notes: &ReleaseNotes) -> Option<Showcase> {
    catalog::for_version(&notes.version, notes.channel == ReleaseChannel::Stable)
}

impl ShowcaseImage {
    /// GPUI owns decoded image data. Keep just one lazy compressed source per
    /// distinct bundled picture; selecting twenty archives with the same icon
    /// therefore neither reallocates bytes nor registers twenty new images.
    pub(crate) fn source(self) -> Arc<Image> {
        static ICON: OnceLock<Arc<Image>> = OnceLock::new();
        static PLAYER: OnceLock<Arc<Image>> = OnceLock::new();
        static ARTIST: OnceLock<Arc<Image>> = OnceLock::new();
        let cached = match self.picture {
            Picture::Icon => &ICON,
            Picture::Player => &PLAYER,
            Picture::Artist => &ARTIST,
        };
        Arc::clone(
            cached
                .get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, self.bytes.to_vec()))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_bundled_channels_use_the_correct_presentation() {
        for notes in crate::whats_new::all() {
            assert_eq!(
                for_release(&notes).is_some(),
                notes.channel == ReleaseChannel::Stable,
                "{}",
                notes.version
            );
        }
    }

    #[test]
    fn shared_icon_is_reused_and_pictures_decode() {
        let picture = |version| catalog::for_version(version, true).unwrap().image.unwrap();
        assert!(Arc::ptr_eq(
            &picture("0.1.0").source(),
            &picture("0.4.6").source()
        ));
        assert!(!Arc::ptr_eq(
            &picture("0.4.7").source(),
            &picture("0.4.8").source()
        ));
        for version in ["0.1.0", "0.4.7", "0.4.8"] {
            let source = picture(version).source();
            let decoded =
                image::load_from_memory_with_format(&source.bytes, image::ImageFormat::Png)
                    .unwrap();
            assert!(decoded.width() <= 1024 && decoded.height() <= 768);
        }
    }
}
