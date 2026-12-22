use super::super::{navigation::Direction, ShellState};
use goosic_protocol::CatalogPage;

fn succeed(state: &mut ShellState, route: &str, direction: Direction) {
    let ticket = state.begin_page(route.to_owned(), direction);
    assert!(state.finish_page(ticket, Some(CatalogPage::default())));
}

#[test]
fn stale_reply_does_not_replace_newer_page() {
    let mut state = ShellState::default();
    let old = state.begin_page("old".into(), Direction::Push);
    let new = state.begin_page("new".into(), Direction::Push);
    assert!(state.finish_page(new, Some(CatalogPage::default())));
    assert!(!state.finish_page(old, Some(CatalogPage::default())));
    assert_eq!(state.route, "new");
    assert!(state.history.is_empty());
}

#[test]
fn failure_preserves_route_and_history() {
    let mut state = ShellState::default();
    succeed(&mut state, "first", Direction::Push);
    succeed(&mut state, "second", Direction::Push);
    let history = state.history.clone();
    let ticket = state.begin_page("third".into(), Direction::Push);
    assert!(!state.finish_page(ticket, None));
    assert_eq!(state.route, "second");
    assert_eq!(state.history, history);
}

#[test]
fn back_pops_only_on_success() {
    let mut state = ShellState::default();
    succeed(&mut state, "first", Direction::Push);
    succeed(&mut state, "second", Direction::Push);
    assert_eq!(state.history, vec!["first"]);
    let ticket = state.begin_page("first".into(), Direction::Back);
    assert!(!state.finish_page(ticket, None));
    assert_eq!(state.route, "second");
    assert_eq!(state.history, vec!["first"]);
    succeed(&mut state, "first", Direction::Back);
    assert_eq!(state.route, "first");
    assert!(state.history.is_empty());
}

#[test]
fn replace_does_not_push_history() {
    let mut state = ShellState::default();
    succeed(&mut state, "first", Direction::Push);
    succeed(&mut state, "second", Direction::Push);
    succeed(&mut state, "replacement", Direction::Replace);
    assert_eq!(state.route, "replacement");
    assert_eq!(state.history, vec!["first"]);
}

#[test]
fn cancellation_and_account_changes_invalidate_outstanding_reads() {
    let mut state = ShellState::default();
    let ticket = state.begin_page("home".into(), Direction::Push);
    state.cancel_pending_navigation_except_search().unwrap();
    assert!(!state.finish_page(ticket, Some(CatalogPage::default())));
    let ticket = state.begin_page("charts".into(), Direction::Push);
    state.accounts = Some(goosic_protocol::AccountsSnapshot {
        active_account_id: Some("other".into()),
        epoch: 1,
        ..Default::default()
    });
    assert!(!state.finish_page(ticket, Some(CatalogPage::default())));
    assert!(state.page.is_none());
    assert!(state.history.is_empty());
}

#[test]
fn a_page_that_failed_is_the_one_tried_again() {
    let mut state = ShellState::default();
    let ticket = state.begin_page("home".into(), Direction::Push);
    assert_eq!(state.loading(), Some("home"));
    assert!(!state.finish_page(ticket, None));
    assert_eq!((state.loading(), state.failed()), (None, Some("home")));

    succeed(&mut state, "home", Direction::Push);
    assert_eq!(state.failed(), None);
    let ticket = state.begin_page("charts".into(), Direction::Push);
    assert!(!state.finish_page(ticket, None));
    // The page on screen has not changed, but Try again is about the one that did not come.
    assert_eq!(
        (state.route.as_str(), state.failed()),
        ("home", Some("charts"))
    );

    let ticket = state.begin_page("home".into(), Direction::Continue);
    assert!(state.loading_more() && state.loading().is_none());
    assert!(!state.finish_page(ticket, None));
    assert!(state.more_failed() && state.failed().is_none());
}

#[test]
fn back_from_a_page_that_never_came_stays_on_the_one_showing() {
    let mut state = ShellState::default();
    let ticket = state.begin_page("home".into(), Direction::Push);
    assert!(!state.stay_here(), "there is no page to stay on yet");
    assert!(!state.finish_page(ticket, None));
    succeed(&mut state, "home", Direction::Push);
    let late = state.begin_page("charts".into(), Direction::Push);
    assert!(state.stay_here());
    assert_eq!((state.loading(), state.failed()), (None, None));
    assert!(!state.finish_page(late, Some(Default::default())));
    assert_eq!(state.route, "home");
    assert!(state.history.is_empty() && !state.stay_here());
}
