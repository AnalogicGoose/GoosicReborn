//! Session-local ownership of portrait work, independent of rendering and network IO.
//! Accepted faces are kept only while their pick is still available; outstanding work
//! belongs to the exact verified scope and currently displayed target.
use std::collections::{HashMap, HashSet};

type Ticket = u64;

enum Face<T> {
    Loading(Ticket),
    Ready(T),
    Missing,
}

pub(super) struct PortraitWork<S, T> {
    scope: Option<S>,
    lead: Option<String>,
    wanted: HashSet<String>,
    retained: HashSet<String>,
    next: Ticket,
    faces: HashMap<String, Face<T>>,
    retries: HashMap<String, Ticket>,
    retried: HashSet<String>,
}

impl<S, T> Default for PortraitWork<S, T> {
    fn default() -> Self {
        Self {
            scope: None,
            lead: None,
            wanted: HashSet::new(),
            retained: HashSet::new(),
            next: 0,
            faces: HashMap::new(),
            retries: HashMap::new(),
            retried: HashSet::new(),
        }
    }
}

impl<S: Eq, T> PortraitWork<S, T> {
    /// Only the current artist rows and lead can ask for metadata; only the lead
    /// needs a full decoded face. Already completed images can be reused when a
    /// recommended pick returns. The transition has its own rendered frame and
    /// never depends on keeping the source RGB image alive.
    pub fn reconcile(
        &mut self,
        scope: Option<S>,
        lead: Option<String>,
        wanted: HashSet<String>,
        retained: HashSet<String>,
        same_account: impl FnOnce(&S, &S) -> bool,
    ) {
        let changed = self.scope != scope;
        let keep_completed = self
            .scope
            .as_ref()
            .zip(scope.as_ref())
            .is_some_and(|(old, new)| same_account(old, new));
        if changed && !keep_completed {
            self.faces.clear();
            self.retried.clear();
        }
        // A new epoch/read in the same verified account can keep public completed
        // images, but its pending requests still must use fresh tickets.
        self.scope = scope;
        self.lead = lead;
        self.wanted = wanted;
        self.retained = retained;
        if self.scope.is_none() {
            self.lead = None;
            self.wanted.clear();
            self.retained.clear();
        }
        self.faces.retain(|id, face| {
            self.retained.contains(id)
                && (!matches!(face, Face::Loading(_)) || !changed && self.lead.as_ref() == Some(id))
        });
        self.retries
            .retain(|id, _| !changed && self.wanted.contains(id));
        self.retried.retain(|id| self.retained.contains(id));
    }

    fn ticket(&mut self) -> Ticket {
        self.next = self
            .next
            .checked_add(1)
            .expect("portrait work ticket exhausted");
        self.next
    }

    pub fn wanted(&self) -> &HashSet<String> {
        &self.wanted
    }

    pub fn retained(&self) -> &HashSet<String> {
        &self.retained
    }

    pub fn begins_face(&mut self, id: &str) -> Option<Ticket> {
        if self.scope.is_none() || self.lead.as_deref() != Some(id) || self.faces.contains_key(id) {
            return None;
        }
        let ticket = self.ticket();
        self.faces.insert(id.to_owned(), Face::Loading(ticket));
        Some(ticket)
    }

    pub fn finish_face(&mut self, scope: &S, id: &str, ticket: Ticket, face: Option<T>) -> bool {
        if self.scope.as_ref() != Some(scope)
            || self.lead.as_deref() != Some(id)
            || !matches!(self.faces.get(id), Some(Face::Loading(current)) if *current == ticket)
        {
            return false;
        }
        self.faces
            .insert(id.to_owned(), face.map_or(Face::Missing, Face::Ready));
        true
    }

    /// Drop the executor handles of work that lost its exact place. A task that was
    /// already computing synchronously may finish, but its ticket still cannot be accepted.
    pub fn retain_tasks<F, R>(
        &self,
        faces: &mut HashMap<String, (Ticket, F)>,
        retries: &mut HashMap<String, (Ticket, R)>,
    ) {
        faces.retain(|id, (ticket, _)| self.awaits_face(id, *ticket));
        retries.retain(|id, (ticket, _)| self.awaits_retry(id, *ticket));
    }

    pub fn awaits_face(&self, id: &str, ticket: Ticket) -> bool {
        matches!(self.faces.get(id), Some(Face::Loading(current)) if *current == ticket)
    }

    pub fn awaits_retry(&self, id: &str, ticket: Ticket) -> bool {
        self.retries.get(id) == Some(&ticket)
    }

    pub fn has_face(&self, id: &str) -> bool {
        self.faces.contains_key(id)
    }

    pub fn ready(&self, id: &str) -> Option<&T> {
        match self.faces.get(id) {
            Some(Face::Ready(face)) => Some(face),
            _ => None,
        }
    }

    pub fn schedule_retry(&mut self, id: &str) -> Option<Ticket> {
        if self.scope.is_none()
            || !self.wanted.contains(id)
            || self.retried.contains(id)
            || self.retries.contains_key(id)
        {
            return None;
        }
        let ticket = self.ticket();
        self.retries.insert(id.to_owned(), ticket);
        Some(ticket)
    }

    /// The timer authorizes a request only if it still identifies exactly this
    /// work. Returning to a former pick cannot resurrect its previous timer.
    pub fn take_retry(&mut self, scope: &S, id: &str, ticket: Ticket) -> bool {
        if self.scope.as_ref() != Some(scope)
            || !self.wanted.contains(id)
            || self.retries.get(id) != Some(&ticket)
        {
            return false;
        }
        self.retries.remove(id);
        self.retried.insert(id.to_owned());
        if matches!(self.faces.get(id), Some(Face::Missing)) {
            self.faces.remove(id);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(values: &[&str]) -> HashSet<String> {
        values.iter().map(|id| id.to_string()).collect()
    }

    fn show(work: &mut PortraitWork<u8, Vec<u8>>, scope: Option<u8>, id: &str, retained: &[&str]) {
        work.reconcile(scope, Some(id.into()), ids(&[id]), ids(retained), |a, b| {
            a == b
        });
    }

    #[test]
    fn exact_live_retry_is_one_request_and_old_scope_or_removed_pick_cannot_send() {
        let mut work = PortraitWork::default();
        let mut sent = Vec::new();
        show(&mut work, Some(1), "a", &["a", "b"]);
        let old = work.schedule_retry("a").unwrap();
        // Revoke while the pane is alive (the detached timer can still wake).
        work.reconcile(None, None, ids(&[]), ids(&[]), |a, b| a == b);
        if work.take_retry(&1, "a", old) {
            sent.push("a");
        }
        assert!(sent.is_empty());
        show(&mut work, Some(2), "a", &["a", "b"]);
        let first = work.schedule_retry("a").unwrap();
        assert!(work.awaits_retry("a", first));
        show(&mut work, Some(2), "b", &["a", "b"]);
        assert!(!work.awaits_retry("a", first));
        if work.take_retry(&2, "a", first) {
            sent.push("a");
        }
        assert!(sent.is_empty());
        show(&mut work, Some(2), "a", &["a", "b"]);
        let fresh = work.schedule_retry("a").unwrap();
        assert_ne!(first, fresh);
        assert!(!work.take_retry(&2, "a", first));
        if work.take_retry(&2, "a", fresh) {
            sent.push("a");
        }
        assert_eq!(sent, ["a"]);
        assert!(!work.take_retry(&2, "a", fresh));
        assert!(work.schedule_retry("a").is_none());
    }

    #[test]
    fn face_acceptance_requires_the_current_lead_and_ticket() {
        let mut work = PortraitWork::default();
        show(&mut work, Some(1), "a", &["a", "b"]);
        let old = work.begins_face("a").unwrap();
        assert!(work.awaits_face("a", old));
        show(&mut work, Some(1), "b", &["a", "b"]);
        assert!(!work.awaits_face("a", old));
        assert!(!work.finish_face(&1, "a", old, Some(vec![1])));
        show(&mut work, Some(1), "a", &["a", "b"]);
        let fresh = work.begins_face("a").unwrap();
        assert_ne!(fresh, old);
        assert!(!work.finish_face(&1, "a", old, Some(vec![1])));
        assert!(work.finish_face(&1, "a", fresh, Some(vec![2])));
        show(&mut work, Some(1), "b", &["a", "b"]);
        show(&mut work, Some(1), "a", &["a", "b"]);
        assert_eq!(work.ready("a"), Some(&vec![2]));
        assert!(
            work.begins_face("a").is_none(),
            "no re-fetch while still recommended"
        );
        show(&mut work, Some(2), "b", &["b"]);
        assert!(!work.has_face("a"));
        assert!(!work.finish_face(&1, "a", fresh, Some(vec![3])));
    }

    #[test]
    fn a_completed_source_is_not_reused_under_another_account_even_for_the_same_id() {
        let mut work = PortraitWork::default();
        show(&mut work, Some(1), "same", &["same"]);
        let old = work.begins_face("same").unwrap();
        assert!(work.finish_face(&1, "same", old, Some(vec![1])));
        show(&mut work, Some(2), "same", &["same"]);
        assert!(!work.has_face("same"));
        let new = work.begins_face("same").unwrap();
        assert_ne!(old, new);
        assert!(!work.finish_face(&1, "same", old, Some(vec![1])));
        assert!(work.finish_face(&2, "same", new, Some(vec![2])));
    }

    #[test]
    fn repeated_swaps_around_one_recommendation_set_do_not_refetch_or_grow() {
        let mut work = PortraitWork::default();
        let retained = ["a", "b", "c"];
        let mut requests = 0;
        for index in 0..1000 {
            let pick = retained[index % retained.len()];
            show(&mut work, Some(1), pick, &retained);
            if let Some(ticket) = work.begins_face(pick) {
                requests += 1;
                assert!(work.finish_face(&1, pick, ticket, Some(vec![0; 1024])));
            }
            assert!(work.faces.len() <= retained.len());
        }
        assert_eq!(requests, retained.len());
        assert_eq!(work.faces.len(), retained.len());
        show(&mut work, Some(1), "c", &["b", "c"]);
        assert!(!work.has_face("a"));
        assert_eq!(work.faces.len(), 2);
    }

    #[test]
    fn obsolete_task_handles_are_dropped_without_canceling_current_work() {
        use std::{cell::Cell, rc::Rc};
        struct Handle(Rc<Cell<usize>>);
        impl Drop for Handle {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let drops = Rc::new(Cell::new(0));
        let mut work = PortraitWork::default();
        show(&mut work, Some(1), "a", &["a", "b"]);
        let read = work.begins_face("a").unwrap();
        let retry = work.schedule_retry("a").unwrap();
        let mut faces = HashMap::from([("a".into(), (read, Handle(drops.clone())))]);
        let mut retries = HashMap::from([("a".into(), (retry, Handle(drops.clone())))]);
        work.retain_tasks(&mut faces, &mut retries);
        assert_eq!(drops.get(), 0);
        show(&mut work, Some(1), "b", &["a", "b"]);
        let new = work.begins_face("b").unwrap();
        faces.insert("b".into(), (new, Handle(drops.clone())));
        work.retain_tasks(&mut faces, &mut retries);
        assert_eq!(drops.get(), 2);
        assert!(faces.contains_key("b"));
        assert!(!work.finish_face(&1, "a", read, Some(vec![1])));
        assert!(!work.take_retry(&1, "a", retry));
        assert!(work.finish_face(&1, "b", new, Some(vec![2])));
        work.retain_tasks(&mut faces, &mut retries);
        assert_eq!(drops.get(), 3);
        assert_eq!(work.ready("b"), Some(&vec![2]));
    }

    #[test]
    fn repeated_replacements_keep_only_the_relevant_sources() {
        let mut work = PortraitWork::default();
        for index in 0..500 {
            let name = format!("artist-{index}");
            show(&mut work, Some(1), &name, &[&name, "still-recommended"]);
            let adding = work.begins_face(&name).unwrap();
            assert!(work.finish_face(&1, &name, adding, Some(vec![0; 1024])));
            assert_eq!(work.faces.len(), 1);
        }
        work.reconcile(None, None, ids(&[]), ids(&[]), |a, b| a == b);
        assert!(work.faces.is_empty() && work.retries.is_empty() && work.retried.is_empty());
    }
}
