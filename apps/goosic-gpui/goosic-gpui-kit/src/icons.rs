//! The kit's icon set: original 24x24 glyphs drawn as black-on-transparent SVGs.
//!
//! GPUI renders an SVG as a mask tinted by `text_color`, so the files carry no colour of their own.
//! Register [`Assets`] with `Application::with_assets`, then use [`icon`].

use std::borrow::Cow;

use gpui::{px, svg, AssetSource, Result, SharedString, Styled, Svg};

/// Every glyph the kit ships. There is deliberately no download icon: Goosic plays online only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Account,
    Albums,
    Artists,
    Back,
    Charts,
    Check,
    ChevronDown,
    ChevronUp,
    ChevronUpDown,
    Close,
    Dislike,
    Edit,
    Explore,
    Filter,
    Forward,
    FullPlayer,
    Grid,
    Heart,
    HeartFilled,
    History,
    Home,
    Info,
    Library,
    LikedMusic,
    Link,
    Lyrics,
    MiniPlayer,
    Moods,
    More,
    NewReleases,
    Next,
    Pause,
    Picture,
    Clock,
    Play,
    Playlist,
    Plus,
    Previous,
    Queue,
    Radio,
    Reorder,
    Repeat,
    RepeatOne,
    Search,
    Settings,
    Share,
    Shuffle,
    Sidebar,
    SignOut,
    Sort,
    Swap,
    TextSize,
    Timer,
    Trash,
    VolumeHigh,
    VolumeLow,
    VolumeOff,
    WindowMaximize,
    WindowMinimize,
    WindowRestore,
}

impl Icon {
    /// Every icon, in file-name order.
    pub const ALL: &'static [Icon] = &[
        Icon::Account,
        Icon::Albums,
        Icon::Artists,
        Icon::Back,
        Icon::Charts,
        Icon::Check,
        Icon::ChevronDown,
        Icon::ChevronUp,
        Icon::ChevronUpDown,
        Icon::Close,
        Icon::Dislike,
        Icon::Edit,
        Icon::Explore,
        Icon::Filter,
        Icon::Forward,
        Icon::FullPlayer,
        Icon::Grid,
        Icon::Heart,
        Icon::HeartFilled,
        Icon::History,
        Icon::Home,
        Icon::Info,
        Icon::Library,
        Icon::LikedMusic,
        Icon::Link,
        Icon::Lyrics,
        Icon::MiniPlayer,
        Icon::Moods,
        Icon::More,
        Icon::NewReleases,
        Icon::Next,
        Icon::Pause,
        Icon::Picture,
        Icon::Clock,
        Icon::Play,
        Icon::Playlist,
        Icon::Plus,
        Icon::Previous,
        Icon::Queue,
        Icon::Radio,
        Icon::Reorder,
        Icon::Repeat,
        Icon::RepeatOne,
        Icon::Search,
        Icon::Settings,
        Icon::Share,
        Icon::Shuffle,
        Icon::Sidebar,
        Icon::SignOut,
        Icon::Sort,
        Icon::Swap,
        Icon::TextSize,
        Icon::Timer,
        Icon::Trash,
        Icon::VolumeHigh,
        Icon::VolumeLow,
        Icon::VolumeOff,
        Icon::WindowMaximize,
        Icon::WindowMinimize,
        Icon::WindowRestore,
    ];

    /// The asset path to hand to `svg().path(..)`.
    pub fn path(self) -> &'static str {
        match self {
            Icon::Account => "icons/account.svg",
            Icon::Albums => "icons/albums.svg",
            Icon::Artists => "icons/artists.svg",
            Icon::Back => "icons/back.svg",
            Icon::Charts => "icons/charts.svg",
            Icon::Check => "icons/check.svg",
            Icon::ChevronDown => "icons/chevron-down.svg",
            Icon::ChevronUp => "icons/chevron-up.svg",
            Icon::ChevronUpDown => "icons/chevron-up-down.svg",
            Icon::Close => "icons/close.svg",
            Icon::Dislike => "icons/dislike.svg",
            Icon::Edit => "icons/edit.svg",
            Icon::Explore => "icons/explore.svg",
            Icon::Filter => "icons/filter.svg",
            Icon::Forward => "icons/forward.svg",
            Icon::FullPlayer => "icons/full-player.svg",
            Icon::Grid => "icons/grid.svg",
            Icon::Heart => "icons/heart.svg",
            Icon::HeartFilled => "icons/heart-filled.svg",
            Icon::History => "icons/history.svg",
            Icon::Home => "icons/home.svg",
            Icon::Info => "icons/info.svg",
            Icon::Library => "icons/library.svg",
            Icon::LikedMusic => "icons/liked-music.svg",
            Icon::Link => "icons/link.svg",
            Icon::Lyrics => "icons/lyrics.svg",
            Icon::MiniPlayer => "icons/mini-player.svg",
            Icon::Moods => "icons/moods.svg",
            Icon::More => "icons/more.svg",
            Icon::NewReleases => "icons/new-releases.svg",
            Icon::Next => "icons/next.svg",
            Icon::Pause => "icons/pause.svg",
            Icon::Picture => "icons/picture.svg",
            Icon::Clock => "icons/clock.svg",
            Icon::Play => "icons/play.svg",
            Icon::Playlist => "icons/playlist.svg",
            Icon::Plus => "icons/plus.svg",
            Icon::Previous => "icons/previous.svg",
            Icon::Queue => "icons/queue.svg",
            Icon::Radio => "icons/radio.svg",
            Icon::Reorder => "icons/reorder.svg",
            Icon::Repeat => "icons/repeat.svg",
            Icon::RepeatOne => "icons/repeat-one.svg",
            Icon::Search => "icons/search.svg",
            Icon::Settings => "icons/settings.svg",
            Icon::Share => "icons/share.svg",
            Icon::Shuffle => "icons/shuffle.svg",
            Icon::Sidebar => "icons/sidebar.svg",
            Icon::SignOut => "icons/sign-out.svg",
            Icon::Sort => "icons/sort.svg",
            Icon::Swap => "icons/swap.svg",
            Icon::TextSize => "icons/text-size.svg",
            Icon::Timer => "icons/timer.svg",
            Icon::Trash => "icons/trash.svg",
            Icon::VolumeHigh => "icons/volume-high.svg",
            Icon::VolumeLow => "icons/volume-low.svg",
            Icon::VolumeOff => "icons/volume-off.svg",
            Icon::WindowMaximize => "icons/window-maximize.svg",
            Icon::WindowMinimize => "icons/window-minimize.svg",
            Icon::WindowRestore => "icons/window-restore.svg",
        }
    }

    fn bytes(self) -> &'static [u8] {
        match self {
            Icon::Account => include_bytes!("../assets/icons/account.svg"),
            Icon::Albums => include_bytes!("../assets/icons/albums.svg"),
            Icon::Artists => include_bytes!("../assets/icons/artists.svg"),
            Icon::Back => include_bytes!("../assets/icons/back.svg"),
            Icon::Charts => include_bytes!("../assets/icons/charts.svg"),
            Icon::Check => include_bytes!("../assets/icons/check.svg"),
            Icon::ChevronDown => include_bytes!("../assets/icons/chevron-down.svg"),
            Icon::ChevronUp => include_bytes!("../assets/icons/chevron-up.svg"),
            Icon::ChevronUpDown => include_bytes!("../assets/icons/chevron-up-down.svg"),
            Icon::Close => include_bytes!("../assets/icons/close.svg"),
            Icon::Dislike => include_bytes!("../assets/icons/dislike.svg"),
            Icon::Edit => include_bytes!("../assets/icons/edit.svg"),
            Icon::Explore => include_bytes!("../assets/icons/explore.svg"),
            Icon::Filter => include_bytes!("../assets/icons/filter.svg"),
            Icon::Forward => include_bytes!("../assets/icons/forward.svg"),
            Icon::FullPlayer => include_bytes!("../assets/icons/full-player.svg"),
            Icon::Grid => include_bytes!("../assets/icons/grid.svg"),
            Icon::Heart => include_bytes!("../assets/icons/heart.svg"),
            Icon::HeartFilled => include_bytes!("../assets/icons/heart-filled.svg"),
            Icon::History => include_bytes!("../assets/icons/history.svg"),
            Icon::Home => include_bytes!("../assets/icons/home.svg"),
            Icon::Info => include_bytes!("../assets/icons/info.svg"),
            Icon::Library => include_bytes!("../assets/icons/library.svg"),
            Icon::LikedMusic => include_bytes!("../assets/icons/liked-music.svg"),
            Icon::Link => include_bytes!("../assets/icons/link.svg"),
            Icon::Lyrics => include_bytes!("../assets/icons/lyrics.svg"),
            Icon::MiniPlayer => include_bytes!("../assets/icons/mini-player.svg"),
            Icon::Moods => include_bytes!("../assets/icons/moods.svg"),
            Icon::More => include_bytes!("../assets/icons/more.svg"),
            Icon::NewReleases => include_bytes!("../assets/icons/new-releases.svg"),
            Icon::Next => include_bytes!("../assets/icons/next.svg"),
            Icon::Pause => include_bytes!("../assets/icons/pause.svg"),
            Icon::Picture => include_bytes!("../assets/icons/picture.svg"),
            Icon::Clock => include_bytes!("../assets/icons/clock.svg"),
            Icon::Play => include_bytes!("../assets/icons/play.svg"),
            Icon::Playlist => include_bytes!("../assets/icons/playlist.svg"),
            Icon::Plus => include_bytes!("../assets/icons/plus.svg"),
            Icon::Previous => include_bytes!("../assets/icons/previous.svg"),
            Icon::Queue => include_bytes!("../assets/icons/queue.svg"),
            Icon::Radio => include_bytes!("../assets/icons/radio.svg"),
            Icon::Reorder => include_bytes!("../assets/icons/reorder.svg"),
            Icon::Repeat => include_bytes!("../assets/icons/repeat.svg"),
            Icon::RepeatOne => include_bytes!("../assets/icons/repeat-one.svg"),
            Icon::Search => include_bytes!("../assets/icons/search.svg"),
            Icon::Settings => include_bytes!("../assets/icons/settings.svg"),
            Icon::Share => include_bytes!("../assets/icons/share.svg"),
            Icon::Shuffle => include_bytes!("../assets/icons/shuffle.svg"),
            Icon::Sidebar => include_bytes!("../assets/icons/sidebar.svg"),
            Icon::SignOut => include_bytes!("../assets/icons/sign-out.svg"),
            Icon::Sort => include_bytes!("../assets/icons/sort.svg"),
            Icon::Swap => include_bytes!("../assets/icons/swap.svg"),
            Icon::TextSize => include_bytes!("../assets/icons/text-size.svg"),
            Icon::Timer => include_bytes!("../assets/icons/timer.svg"),
            Icon::Trash => include_bytes!("../assets/icons/trash.svg"),
            Icon::VolumeHigh => include_bytes!("../assets/icons/volume-high.svg"),
            Icon::VolumeLow => include_bytes!("../assets/icons/volume-low.svg"),
            Icon::VolumeOff => include_bytes!("../assets/icons/volume-off.svg"),
            Icon::WindowMaximize => include_bytes!("../assets/icons/window-maximize.svg"),
            Icon::WindowMinimize => include_bytes!("../assets/icons/window-minimize.svg"),
            Icon::WindowRestore => include_bytes!("../assets/icons/window-restore.svg"),
        }
    }
}

/// An `AssetSource` serving the kit's icons.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Icon::ALL
            .iter()
            .find(|icon| icon.path() == path)
            .map(|icon| Cow::Borrowed(icon.bytes())))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Icon::ALL
            .iter()
            .map(|icon| icon.path())
            .filter(|p| p.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

/// An icon element, 16px by default; callers set the colour (`text_color`) and size.
pub fn icon(icon: Icon) -> Svg {
    svg().path(icon.path()).size(px(16.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_loads_and_looks_like_an_svg() {
        for icon in Icon::ALL {
            let bytes = Assets.load(icon.path()).unwrap().expect(icon.path());
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(text.starts_with("<svg"), "{}", icon.path());
            assert!(text.contains("viewBox=\"0 0 24 24\""), "{}", icon.path());
        }
    }

    #[test]
    fn unknown_paths_are_none_and_list_filters_by_prefix() {
        assert!(Assets.load("icons/nope.svg").unwrap().is_none());
        assert_eq!(Assets.list("icons/").unwrap().len(), Icon::ALL.len());
        assert!(Assets.list("other/").unwrap().is_empty());
    }

    #[test]
    fn paths_are_unique_and_there_is_no_download_icon() {
        let mut seen = std::collections::HashSet::new();
        for icon in Icon::ALL {
            assert!(seen.insert(icon.path()), "{}", icon.path());
            assert!(!icon.path().contains("download"));
        }
    }
}
