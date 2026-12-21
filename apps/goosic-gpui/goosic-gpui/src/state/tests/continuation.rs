use super::super::{navigation::Direction, ShellState};
use goosic_protocol::CatalogPage;

fn page(title: &str, cursor: Option<&str>, truncated: bool) -> CatalogPage {
    CatalogPage {
        title: title.into(),
        next_cursor: cursor.map(str::to_owned),
        truncated,
        ..CatalogPage::default()
    }
}

#[test]
fn continuation_preserves_title_and_history_and_updates_cursor() {
    let mut state = ShellState::default();
    let initial = state.begin_page("first".into(), Direction::Push);
    assert!(state.finish_page(initial, Some(page("Original", Some("a"), true))));
    let history = state.history.clone();
    let next = state.begin_page("first".into(), Direction::Continue);
    assert!(state.finish_page(next, Some(page("Other", Some("b"), false))));
    assert_eq!(state.page.as_ref().unwrap().title, "Original");
    assert!(state.page.as_ref().unwrap().truncated);
    assert_eq!(state.next_cursor.as_deref(), Some("b"));
    assert_eq!(state.history, history);
    let last = state.begin_page("first".into(), Direction::Continue);
    assert!(state.finish_page(last, Some(page("", None, false))));
    assert!(state.next_cursor.is_none());
    assert!(state.page.as_ref().unwrap().truncated);
    assert_eq!(state.history, history);
}

#[test]
fn failed_continuation_keeps_cursor() {
    let mut state = ShellState::default();
    let initial = state.begin_page("first".into(), Direction::Push);
    assert!(state.finish_page(initial, Some(page("Original", Some("a"), false))));
    let next = state.begin_page("first".into(), Direction::Continue);
    assert!(!state.finish_page(next, None));
    assert_eq!(state.next_cursor.as_deref(), Some("a"));
    assert_eq!(state.page.as_ref().unwrap().title, "Original");
}

#[test]
fn late_continuation_cannot_replace_new_navigation() {
    let mut state = ShellState::default();
    let initial = state.begin_page("first".into(), Direction::Push);
    assert!(state.finish_page(initial, Some(page("Original", Some("a"), false))));
    let late = state.begin_page("first".into(), Direction::Continue);
    let next = state.begin_page("second".into(), Direction::Push);
    assert!(state.finish_page(next, Some(page("New", Some("new"), false))));
    assert!(!state.finish_page(late, Some(page("Late", None, false))));
    assert_eq!(state.route, "second");
    assert_eq!(state.page.as_ref().unwrap().title, "New");
    assert_eq!(state.next_cursor.as_deref(), Some("new"));
}

#[test]
fn repeated_cursor_ends_paging_without_claiming_a_complete_list() {
    let mut state = ShellState::default();
    let initial = state.begin_page("home".into(), Direction::Push);
    assert!(state.finish_page(initial, Some(page("Home", Some("again"), false))));
    let next = state.begin_page("home".into(), Direction::Continue);
    assert!(state.finish_page(next, Some(page("", Some("again"), false))));
    assert!(state.next_cursor.is_none());
    assert!(state.page.unwrap().truncated);
}
