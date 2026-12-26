//! A one-hop Library bookmark. Only navigation proof and the local view choices live
//! here; never a page, card ID list, continuation, or persisted preference.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Outcome {
    Keep,
    Discard,
    Restore,
}

pub(crate) struct Visit<'a, Owner> {
    pub owner: Option<Owner>,
    pub route: &'a str,
    pub requested: Option<&'a str>,
    pub history: &'a [String],
}

pub(crate) struct LibraryReturn<Owner> {
    owner: Owner,
    source: String,
    destination: String,
    depth: usize,
    returning: bool,
    pub query: String,
    pub by_title: bool,
}

impl<Owner: Eq> LibraryReturn<Owner> {
    pub fn new(
        owner: Owner,
        source: String,
        destination: String,
        depth: usize,
        query: String,
        by_title: bool,
    ) -> Self {
        Self {
            owner,
            source,
            destination,
            depth,
            returning: false,
            query,
            by_title,
        }
    }

    fn same_owner(&self, visit: &Visit<'_, Owner>) -> bool {
        visit.owner.as_ref() == Some(&self.owner)
    }

    fn at_source(&self, visit: &Visit<'_, Owner>) -> bool {
        visit.route == self.source && visit.history.len() == self.depth
    }

    fn at_destination(&self, visit: &Visit<'_, Owner>) -> bool {
        visit.route == self.destination
            && visit.history.len() == self.depth + 1
            && visit.history.last() == Some(&self.source)
    }

    fn outbound(&self, visit: &Visit<'_, Owner>) -> bool {
        (self.at_source(visit) && visit.requested == Some(&self.destination))
            || (self.at_destination(visit) && visit.requested.is_none())
    }

    pub fn back(&mut self, visit: &Visit<'_, Owner>) -> bool {
        if self.returning || !self.same_owner(visit) || !self.outbound(visit) {
            return false;
        }
        self.returning = true;
        true
    }

    pub fn observe(&self, visit: &Visit<'_, Owner>) -> Outcome {
        if !self.same_owner(visit) {
            return Outcome::Discard;
        }
        if !self.returning {
            return if self.outbound(visit) {
                Outcome::Keep
            } else {
                Outcome::Discard
            };
        }
        if self.at_source(visit) && visit.requested.is_none() {
            // Back either canceled the attempted departure or popped exactly that history entry.
            Outcome::Restore
        } else if self.at_destination(visit) && visit.requested == Some(&self.source) {
            // The requested return is loading (or retryable). Keep no page of our own.
            Outcome::Keep
        } else {
            Outcome::Discard
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "albums";
    const DESTINATION: &str = "album:fixture";
    fn bookmark() -> LibraryReturn<(u8, u64)> {
        LibraryReturn::new(
            (1, 4),
            SOURCE.into(),
            DESTINATION.into(),
            1,
            "water".into(),
            true,
        )
    }

    #[test]
    fn cancel_outbound_or_complete_one_back_only() {
        let mut mark = bookmark();
        let original = ["home".into()];
        let left = ["home".into(), SOURCE.into()];
        let visit = |route, requested, history| Visit {
            owner: Some((1, 4)),
            route,
            requested,
            history,
        };
        assert_eq!(
            mark.observe(&visit(SOURCE, Some(DESTINATION), &original)),
            Outcome::Keep
        );
        assert!(mark.back(&visit(SOURCE, Some(DESTINATION), &original)));
        assert_eq!(
            mark.observe(&visit(SOURCE, None, &original)),
            Outcome::Restore
        );

        let mut mark = bookmark();
        assert_eq!(
            mark.observe(&visit(DESTINATION, None, &left)),
            Outcome::Keep
        );
        assert!(mark.back(&visit(DESTINATION, None, &left)));
        assert_eq!(
            mark.observe(&visit(DESTINATION, Some(SOURCE), &left)),
            Outcome::Keep
        );
        assert_eq!(
            mark.observe(&visit(SOURCE, None, &original)),
            Outcome::Restore
        );
        // A second Back during the pending return is a cancellation, not another restore.
        assert!(!mark.back(&visit(DESTINATION, Some(SOURCE), &left)));
    }

    #[test]
    fn rejects_wrong_scope_history_unrelated_visit_and_unarmed_return() {
        let original = ["home".into()];
        let left = ["home".into(), SOURCE.into()];
        let bad = ["home".into(), "artists".into()];
        let mark = bookmark();
        assert_eq!(
            mark.observe(&Visit {
                owner: Some((1, 4)),
                route: SOURCE,
                requested: None,
                history: &original
            }),
            Outcome::Discard
        );
        assert_eq!(
            mark.observe(&Visit {
                owner: Some((1, 4)),
                route: DESTINATION,
                requested: None,
                history: &bad
            }),
            Outcome::Discard
        );
        assert_eq!(
            mark.observe(&Visit {
                owner: Some((1, 4)),
                route: DESTINATION,
                requested: Some("search"),
                history: &left
            }),
            Outcome::Discard
        );
        for owner in [None, Some((2, 4)), Some((1, 5))] {
            assert_eq!(
                mark.observe(&Visit {
                    owner,
                    route: DESTINATION,
                    requested: None,
                    history: &left
                }),
                Outcome::Discard
            );
        }
    }
}
