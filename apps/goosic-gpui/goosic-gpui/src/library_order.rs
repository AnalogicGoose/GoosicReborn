//! A view onto *loaded* Library cards, never a change to the service's order.
use std::borrow::Cow;
use std::rc::Rc;

#[derive(Default)]
pub(crate) struct LibraryOrder {
    by_title: bool,
    titles: Vec<String>,
    positions: Rc<[usize]>,
}

impl LibraryOrder {
    pub fn by_title(&self) -> bool {
        self.by_title
    }

    pub fn set_by_title(&mut self, on: bool) {
        if !on {
            *self = Self::default();
        } else {
            self.by_title = true;
        }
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
            let mut positions: Vec<_> = (0..cards.len()).collect();
            // Stable for duplicate names. Put missing titles after named cards.
            positions.sort_by_cached_key(|&i| {
                let name = self.titles[i].trim();
                (name.is_empty(), name.to_lowercase())
            });
            self.positions = positions.into();
        }
        Some(Rc::clone(&self.positions))
    }
}

/// Find produces increasing original positions. Intersect without re-sorting or changing
/// card identities; an unfiltered title view borrows the cached positions directly.
pub(crate) fn visible(
    sorted: Option<&[usize]>,
    matches: Option<Vec<usize>>,
) -> Option<Cow<'_, [usize]>> {
    match (sorted, matches) {
        (None, matches) => matches.map(Cow::Owned),
        (Some(sorted), None) => Some(Cow::Borrowed(sorted)),
        (Some(sorted), Some(matches)) => {
            let mut keep = vec![false; sorted.len()];
            for i in matches {
                keep[i] = true;
            }
            Some(Cow::Owned(
                sorted.iter().copied().filter(|&i| keep[i]).collect(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
