//! When Goosic says Merry Christmas.
//!
//! The greeting opens by itself once a year, from Christmas Eve to the end of December, by the
//! listener's own calendar: someone who was away on the day, or whose copy updated after it, is
//! still wished well. Afterwards it can be opened again on purpose. A shell brings the date and
//! remembers the year; what follows from them is decided here.

/// A day on the listener's calendar, with the month and the day counted from one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Day {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

/// The year to remember once the greeting has opened by itself, or nothing when it is not due.
///
/// Any year but this one counts as not greeted, a later one included: that is what a clock that was
/// once wrong leaves behind, and it must not cost the listener every greeting until then.
pub fn greeting_due(today: Day, last_greeted: Option<i32>) -> Option<i32> {
    let christmas = today.month == 12 && today.day >= 24;
    (christmas && last_greeted != Some(today.year)).then_some(today.year)
}

/// Whether the greeting is offered among the settings: all of December, and until the decorations
/// come down on Twelfth Night.
pub fn greeting_offered(today: Day) -> bool {
    today.month == 12 || (today.month == 1 && today.day <= 6)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(year: i32, month: u8, day: u8) -> Day {
        Day { year, month, day }
    }

    #[test]
    fn it_opens_from_christmas_eve_to_the_end_of_december() {
        for (date, due) in [(23, false), (24, true), (25, true), (28, true), (31, true)] {
            let expected = due.then_some(2026);
            assert_eq!(greeting_due(day(2026, 12, date), None), expected, "{date}");
        }
        assert_eq!(greeting_due(day(2026, 11, 25), None), None);
        assert_eq!(greeting_due(day(2027, 1, 1), None), None);
        assert_eq!(greeting_due(day(2026, 1, 25), None), None);
    }

    #[test]
    fn it_opens_once_a_year_and_again_the_next() {
        let year = greeting_due(day(2026, 12, 24), Some(2025));
        assert_eq!(year, Some(2026));
        assert_eq!(greeting_due(day(2026, 12, 25), year), None);
        assert_eq!(greeting_due(day(2027, 12, 25), year), Some(2027));
    }

    #[test]
    fn a_clock_that_was_wrong_costs_no_greeting() {
        assert_eq!(greeting_due(day(2026, 12, 25), Some(2062)), Some(2026));
    }

    #[test]
    fn it_is_offered_until_twelfth_night() {
        for (date, offered) in [
            (day(2026, 11, 30), false),
            (day(2026, 12, 1), true),
            (day(2026, 12, 31), true),
            (day(2027, 1, 6), true),
            (day(2027, 1, 7), false),
            (day(2026, 6, 25), false),
        ] {
            assert_eq!(greeting_offered(date), offered, "{date:?}");
        }
    }
}
