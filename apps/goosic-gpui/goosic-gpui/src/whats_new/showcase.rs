//! The pictures of stable releases in the Changelog, all of them bundled. The release notes stay the
//! only source of what a release did, and no address or path in them is ever read as a picture.

mod catalog;

use super::{ReleaseChannel, ReleaseNotes};
pub(crate) use catalog::{Showcase, ShowcaseImage, ICON};

pub(crate) fn for_release(notes: &ReleaseNotes) -> Option<Showcase> {
    catalog::for_version(&notes.version, notes.channel == ReleaseChannel::Stable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_bundled_channels_use_the_correct_presentation() {
        for notes in crate::whats_new::all() {
            assert_eq!(
                for_release(notes).is_some(),
                notes.channel == ReleaseChannel::Stable,
                "{}",
                notes.version
            );
        }
    }
}
