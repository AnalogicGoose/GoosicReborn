use super::super::ShellState;
use goosic_protocol::{CatalogItem, CatalogItemKind, CatalogPage};
use goosic_shell_support::catalog::PageView;

#[test]
fn disconnected_route_load_preserves_current_route() {
    let mut state = ShellState::default();
    let original = state.route.clone();
    assert!(state
        .load_route("library".to_owned(), true, Some("songs".to_owned()))
        .is_err());
    assert_eq!(state.route, original);
}

fn page() -> CatalogPage {
    let song = CatalogItem {
        kind: CatalogItemKind::Song,
        id: "song".into(),
        title: "Song".into(),
        subtitle: String::new(),
        artist: None,
        artist_id: None,
        album: None,
        album_id: None,
        duration: None,
        thumbnail: None,
        video_id: Some("abcdefghijk".into()),
        explicit: false,
        unavailable: false,
        color: None,
    };
    CatalogPage {
        tracks: vec![song; 100],
        ..CatalogPage::default()
    }
}

#[test]
fn song_count_marks_incomplete_pages() {
    let mut state = ShellState::default();
    let assert_count = |state: &ShellState, expected: Option<&str>| {
        let (tracks, rows) = state.listed_rows();
        assert!(rows.is_empty(), "the Find filter matches nothing");
        assert_eq!(state.song_count().as_deref(), expected);
        assert_eq!(state.listed_song_count(&tracks).as_deref(), expected);
    };
    state.track_filter = "nonexistent synthetic title".into();
    assert_count(&state, None);
    let mut cursor_page = page();
    cursor_page.next_cursor = Some("next".into());
    state.next_cursor = Some("next".into());
    state.page = Some(PageView::from_wire(&cursor_page));
    assert_count(&state, Some("100+ songs"));

    let mut truncated_page = page();
    truncated_page.truncated = true;
    state.next_cursor = None;
    state.page = Some(PageView::from_wire(&truncated_page));
    assert_count(&state, Some("100+ songs"));

    state.page = Some(PageView::from_wire(&page()));
    assert_count(&state, Some("100 songs"));
}
