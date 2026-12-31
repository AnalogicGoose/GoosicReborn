//! A view onto *loaded* Library cards, never a change to the service's order.
use std::rc::Rc;

use goosic_gpui::state::Section;
use goosic_shell_support::{
    catalog::{visible_library_cards, Shelf},
    sidebar_pins::PinScope,
};

/// What the Sort button and its menu call each order.
pub(crate) fn label(by_title: bool) -> &'static str {
    if by_title {
        "Title A–Z"
    } else {
        "Library Order"
    }
}

#[derive(Default)]
pub(crate) struct LibraryOrder {
    by_title: bool,
    titles: Vec<String>,
    positions: Rc<[usize]>,
}

impl LibraryOrder {
    pub fn new(by_title: bool) -> Self {
        Self {
            by_title,
            ..Self::default()
        }
    }

    /// Follows the listener's choice, which is kept with the preferences. True when it changed.
    pub fn set_by_title(&mut self, on: bool) -> bool {
        let changed = self.by_title != on;
        if changed {
            *self = Self {
                by_title: on,
                ..Self::default()
            };
        }
        changed
    }

    /// The preference survives a scope change; the previous account's labels do not.
    pub fn clear(&mut self) {
        if !self.titles.is_empty() || !self.positions.is_empty() {
            self.titles = Vec::new();
            self.positions = Rc::default();
        }
    }

    /// A live view can still use its current positions while the stronger account fence
    /// is unavailable, but keep neither labels nor indices in the retained sort cache.
    pub fn scoped_positions<T>(
        &mut self,
        cards: &[T],
        title: impl Fn(&T) -> &str,
        verified: bool,
    ) -> Option<Rc<[usize]>> {
        let positions = self.positions(cards, title);
        if !verified {
            self.clear();
        }
        positions
    }

    /// No work for service order. When enabled, cache by the actual sequence of titles:
    /// an edit/replacement of the same length must not keep yesterday's order. Positions
    /// always refer to the current shelf, so even equal-title cards keep their own actions.
    pub fn positions<T>(&mut self, cards: &[T], title: impl Fn(&T) -> &str) -> Option<Rc<[usize]>> {
        if !self.by_title {
            return None;
        }
        if cards.len() != self.titles.len()
            || !cards
                .iter()
                .zip(&self.titles)
                .all(|(c, old)| title(c) == old)
        {
            self.titles = cards.iter().map(|card| title(card).to_owned()).collect();
            let positions = goosic_shell_support::catalog::library_title_order(&self.titles);
            self.positions = positions.into();
        }
        Some(Rc::clone(&self.positions))
    }
}

// Only one active Find result is kept. Very large libraries or unusually long
// labels keep the normal uncached rendering path.
const FIND_CARDS: usize = 2048;
const FIND_TEXT_BYTES: usize = 256 * 1024;

#[derive(Default)]
pub(crate) struct LibraryMatches {
    scope: Option<(Section, PinScope)>,
    held: Option<Matched>,
}

struct Matched {
    query: String,
    labels: Vec<(String, String)>,
    sorted: Option<Rc<[usize]>>,
    positions: Rc<[usize]>,
}

impl LibraryMatches {
    pub fn context(&mut self, scope: Option<(Section, PinScope)>) -> bool {
        if self.scope == scope {
            return false;
        }
        self.held = None;
        self.scope = scope;
        true
    }

    #[cfg(test)]
    pub(crate) fn cached(&self) -> bool {
        self.held.is_some()
    }

    pub fn positions(
        &mut self,
        shelf: Option<&Shelf>,
        query: &str,
        sorted: Option<&Rc<[usize]>>,
    ) -> Option<Rc<[usize]>> {
        let Some(shelf) = shelf.filter(|_| !query.trim().is_empty()) else {
            self.held = None;
            return sorted.cloned();
        };
        let same_sort = |old: &Option<Rc<[usize]>>| match (old.as_ref(), sorted) {
            (Some(old), Some(new)) => Rc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if let Some(held) = self.held.as_ref().filter(|held| {
            held.query == query
                && same_sort(&held.sorted)
                && held.labels.len() == shelf.cards.len()
                && held
                    .labels
                    .iter()
                    .zip(&shelf.cards)
                    .all(|((title, byline), card)| title == &card.title && byline == &card.subtitle)
        }) {
            return Some(Rc::clone(&held.positions));
        }

        // Keep the exact shared matcher and order intersection as the source of truth.
        let positions: Rc<[usize]> = visible_library_cards(
            sorted.map(|order| order.as_ref()),
            shelf.matching_library_cards(query),
        )?
        .into_owned()
        .into();
        let bytes = shelf.cards.iter().fold(query.len(), |bytes, card| {
            bytes
                .saturating_add(card.title.len())
                .saturating_add(card.subtitle.len())
        });
        self.held = (self.scope.is_some()
            && shelf.cards.len() <= FIND_CARDS
            && positions.len() <= FIND_CARDS
            && sorted.is_none_or(|order| order.len() <= FIND_CARDS)
            && bytes <= FIND_TEXT_BYTES)
            .then(|| Matched {
                query: query.to_owned(),
                labels: shelf
                    .cards
                    .iter()
                    .map(|card| (card.title.clone(), card.subtitle.clone()))
                    .collect(),
                sorted: sorted.cloned(),
                positions: Rc::clone(&positions),
            });
        Some(positions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_shell_support::catalog::visible_library_cards as visible;

    fn shelf(labels: &[(&str, &str)]) -> Shelf {
        use goosic_shell_support::catalog::Card;
        Shelf {
            id: "synthetic".into(),
            title: "Synthetic shelf".into(),
            cards: labels
                .iter()
                .enumerate()
                .map(|(index, (title, subtitle))| Card {
                    id: index.to_string(),
                    title: (*title).into(),
                    subtitle: (*subtitle).into(),
                    action: None,
                    thumbnail: None,
                    color: None,
                })
                .collect(),
            is_list: false,
        }
    }

    fn owner(account: &str, epoch: u64) -> (Section, PinScope) {
        (
            Section::Albums,
            PinScope {
                profile: uuid::Uuid::from_u128(42),
                epoch,
                account_id: account.into(),
            },
        )
    }

    #[test]
    fn active_find_reuses_positions_and_invalidates_changed_input_or_order() {
        let mut shelf = shelf(&[
            ("Night Tide", "Ámbar"),
            ("Day Tide", "Blue"),
            ("Ámbar", "Tide"),
        ]);
        let mut matches = LibraryMatches::default();
        matches.context(Some(owner("a", 1)));
        let query = "tIDE ÁMB";
        let normal = matches.positions(Some(&shelf), query, None).unwrap();
        assert_eq!(&*normal, &[0, 2]);
        let again = matches.positions(Some(&shelf), query, None).unwrap();
        assert!(Rc::ptr_eq(&normal, &again));

        let sorted: Rc<[usize]> = vec![2, 1, 0].into();
        let ordered = matches
            .positions(Some(&shelf), query, Some(&sorted))
            .unwrap();
        assert_eq!(&*ordered, &[2, 0]);
        assert!(Rc::ptr_eq(
            &ordered,
            &matches
                .positions(Some(&shelf), query, Some(&sorted))
                .unwrap()
        ));
        let other_sort: Rc<[usize]> = vec![0, 2, 1].into();
        assert_eq!(
            &*matches
                .positions(Some(&shelf), query, Some(&other_sort))
                .unwrap(),
            &[0, 2]
        );

        // Same count, new byline: no stale match.
        shelf.cards[0].subtitle = "Blue".into();
        let changed = matches.positions(Some(&shelf), query, None).unwrap();
        assert_eq!(&*changed, &[2]);
        // Same labels, new action identity: positions refer to live cards, not old actions.
        shelf.cards[2].id = "replacement".into();
        assert!(Rc::ptr_eq(
            &changed,
            &matches.positions(Some(&shelf), query, None).unwrap()
        ));
        shelf.cards.push(shelf.cards[2].clone());
        assert_eq!(
            &*matches.positions(Some(&shelf), query, None).unwrap(),
            &[2, 3]
        );
        let none = matches.positions(Some(&shelf), "no match", None).unwrap();
        assert!(none.is_empty());

        assert!(matches.positions(Some(&shelf), "  ", None).is_none());
        assert!(matches.held.is_none());
        let sorted: Rc<[usize]> = vec![1, 0, 2, 3].into();
        assert!(Rc::ptr_eq(
            &sorted,
            &matches.positions(Some(&shelf), "", Some(&sorted)).unwrap()
        ));
    }

    #[test]
    fn private_find_cache_is_scoped_and_bounded() {
        let mut matches = LibraryMatches::default();
        let private = shelf(&[("Private title", "Artist")]);
        matches.context(Some(owner("a", 1)));
        matches.positions(Some(&private), "title", None).unwrap();
        assert!(matches.held.is_some());
        matches.context(Some(owner("a", 1)));
        assert!(matches.held.is_some());

        // The sort preference survives while old private titles and positions are dropped.
        let mut order = LibraryOrder::new(true);
        assert_eq!(&*order.positions(&["B", "A"], |s| *s).unwrap(), &[1, 0]);
        order.clear();
        assert!(order.titles.is_empty() && order.positions.is_empty());
        // Even if the view may calculate a current order, unverified metadata must
        // never be retained by that sort cache after the render.
        let live = order.scoped_positions(&["B", "A"], |s| *s, false).unwrap();
        assert_eq!(&*live, &[1, 0]);
        assert!(order.titles.is_empty() && order.positions.is_empty());
        let fresh = order.scoped_positions(&["B", "A"], |s| *s, true).unwrap();
        assert_eq!(&*fresh, &[1, 0]);
        assert!(!Rc::ptr_eq(&live, &fresh));
        assert!(!order.titles.is_empty());

        for scope in [Some(owner("a", 2)), Some(owner("b", 2)), None] {
            matches.context(scope);
            assert!(matches.held.is_none());
            let found = matches.positions(Some(&private), "title", None).unwrap();
            assert_eq!(&*found, &[0]);
            assert_eq!(matches.held.is_some(), matches.scope.is_some());
        }
        matches.context(Some(owner("a", 3)));
        matches.positions(Some(&private), "title", None).unwrap();
        matches.context(Some((Section::Artists, owner("a", 3).1)));
        assert!(matches.held.is_none());

        let mut oversized = private;
        oversized.cards[0].title = "t".repeat(FIND_TEXT_BYTES + 1);
        assert_eq!(
            &*matches.positions(Some(&oversized), "t", None).unwrap(),
            &[0]
        );
        assert!(matches.held.is_none());
        oversized.cards[0].title = "t".into();
        oversized
            .cards
            .resize(FIND_CARDS + 1, oversized.cards[0].clone());
        assert_eq!(
            matches
                .positions(Some(&oversized), "t", None)
                .unwrap()
                .len(),
            FIND_CARDS + 1
        );
        assert!(matches.held.is_none());
    }

    #[test]
    fn default_is_free_and_title_order_is_stable_even_with_blank_or_folded_names() {
        let cards = ["Tide", "  dawn", "", "Dawn", "  "];
        let mut order = LibraryOrder::default();
        assert!(order
            .positions(&cards, |_| panic!("no title work in service order"))
            .is_none());
        order.set_by_title(true);
        let positions = order.positions(&cards, |s| *s).unwrap();
        assert_eq!(&*positions, &[1, 3, 0, 2, 4]);
        let again = order.positions(&cards, |s| *s).unwrap();
        assert!(Rc::ptr_eq(&positions, &again));
        assert_eq!(
            visible(Some(&again), Some(vec![0, 3])).as_deref(),
            Some(&[3, 0][..])
        );
        assert_eq!(
            visible(Some(&again), Some(vec![])).as_deref(),
            Some(&[][..])
        );
        order.set_by_title(false);
        assert!(order.positions(&cards, |s| *s).is_none());
        assert!(order.titles.is_empty() && order.positions.is_empty());
    }

    #[test]
    fn append_and_same_size_replacement_reorder_without_touching_the_source() {
        let mut order = LibraryOrder::default();
        order.set_by_title(true);
        assert_eq!(
            &*order.positions(&["West", "East"], |s| *s).unwrap(),
            &[1, 0]
        );
        assert_eq!(
            &*order.positions(&["West", "East", "Bay"], |s| *s).unwrap(),
            &[2, 1, 0]
        );
        assert_eq!(
            &*order.positions(&["A", "East", "Bay"], |s| *s).unwrap(),
            &[0, 2, 1]
        );
        assert!(visible(None, None).is_none());
        assert_eq!(
            visible(None, Some(vec![0, 2])).as_deref(),
            Some(&[0, 2][..])
        );
    }
}
