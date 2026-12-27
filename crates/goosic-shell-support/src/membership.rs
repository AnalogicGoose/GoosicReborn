//! Whether an account has Premium, from the two things its own YouTube Music page says.
//!
//! A wrong badge is worse than none, so anything short of a clear answer is no answer.

/// What the account has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Membership {
    Premium,
    Free,
}

/// `subscriber` is the page's own subscriber flag, and `upsell` is whether its guide offers an
/// upgrade. Either is `None` when the page did not say. Premium needs the flag itself: an upgrade
/// entry that is merely missing proves nothing.
pub fn membership(subscriber: Option<bool>, upsell: Option<bool>) -> Option<Membership> {
    match (subscriber, upsell) {
        (Some(true), Some(false) | None) => Some(Membership::Premium),
        (Some(false), Some(true) | None) | (None, Some(true)) => Some(Membership::Free),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premium_needs_the_pages_own_word_and_nothing_against_it() {
        assert_eq!(
            membership(Some(true), Some(false)),
            Some(Membership::Premium)
        );
        assert_eq!(membership(Some(true), None), Some(Membership::Premium));
        assert_eq!(membership(None, Some(false)), None);
        assert_eq!(membership(None, None), None);
    }

    #[test]
    fn free_is_the_flag_or_the_upgrade_offer() {
        assert_eq!(membership(Some(false), Some(true)), Some(Membership::Free));
        assert_eq!(membership(Some(false), None), Some(Membership::Free));
        assert_eq!(membership(None, Some(true)), Some(Membership::Free));
    }

    #[test]
    fn a_page_that_contradicts_itself_gets_no_badge() {
        assert_eq!(membership(Some(true), Some(true)), None);
        assert_eq!(membership(Some(false), Some(false)), None);
    }
}
