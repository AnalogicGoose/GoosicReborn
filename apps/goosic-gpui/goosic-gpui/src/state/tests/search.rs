use super::super::{navigation::Direction, ShellState};
use goosic_protocol::CatalogPage;
use goosic_shell_support::navigation::SearchFilter;

fn arrive(state: &mut ShellState, route: &str, direction: Direction) {
    let ticket = state.begin_page(route.into(), direction);
    assert!(state.finish_page(ticket, Some(CatalogPage::default())));
}

#[test]
fn the_search_page_opens_without_the_service_and_back_leaves_it() {
    let mut state = ShellState::default();
    arrive(&mut state, "home", Direction::Push);
    assert!(state.open_search_page().is_ok());
    assert_eq!(state.route, "search");
    assert_eq!(state.history, vec!["home"]);
    // Opening it again, or choosing a category before a search, adds no step to go back over.
    assert!(state.open_search_page().is_ok());
    assert!(state.refilter_search(SearchFilter::Albums).is_ok());
    assert_eq!(state.history, vec!["home"]);
    assert_eq!(state.search_filter(), SearchFilter::Albums);
}

#[test]
fn the_last_search_is_remembered_until_it_is_cleared() {
    let mut state = ShellState::default();
    arrive(&mut state, "home", Direction::Push);
    arrive(&mut state, "search\u{1f}songs\u{1f}sofia", Direction::Push);
    assert_eq!(state.search_query(), "sofia");
    assert_eq!(state.search_filter(), SearchFilter::Songs);
    arrive(&mut state, "home", Direction::Push);
    // Without a service the search cannot be asked again, but it is still the one remembered.
    assert!(state.open_search_page().is_err());
    assert_eq!(state.search_query(), "sofia");
    assert!(state.show_search_landing().is_ok());
    assert_eq!(state.search_query(), "");
}
