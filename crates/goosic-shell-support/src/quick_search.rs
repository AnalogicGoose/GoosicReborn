//! How Quick Search reads what was typed: which commands and library entries it fits, and how long
//! a sleep timer it asks for.

/// How well something fits what was typed. The first come before the songs that were found, since
/// they are what the words name; the others only touch on them, and come last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    /// Every word typed begins a word of the name.
    Name,
    /// The words are somewhere in the name or in what else it is called.
    Loose,
}

/// Fewer characters than this are too little to look for songs with.
pub const FEWEST_CHARACTERS: usize = 2;

/// The longest sleep timer that may be typed, in minutes.
pub const LONGEST_SLEEP: u64 = 12 * 60;

pub fn fit(query: &str, name: &str, also: &str) -> Option<Fit> {
    let (query, name) = (query.to_lowercase(), name.to_lowercase());
    let begins = |typed: &str| {
        name.split(|c: char| !c.is_alphanumeric())
            .any(|word| word.starts_with(typed))
    };
    let mut typed = query.split_whitespace().peekable();
    if typed.peek().is_some() && typed.all(begins) {
        return Some(Fit::Name);
    }
    let all = format!("{name} {}", also.to_lowercase());
    query
        .split_whitespace()
        .all(|typed| all.contains(typed))
        .then_some(Fit::Loose)
}

/// The minutes in "sleep 25", "sleep in 25 min", "sleep 25m" or "sleep 2 hours".
pub fn sleep_minutes(query: &str) -> Option<u64> {
    let query = query.to_lowercase();
    let mut words = query.split_whitespace();
    if words.next() != Some("sleep") {
        return None;
    }
    let rest: String = words.skip_while(|word| *word == "in").collect();
    let digits = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (number, unit) = rest.split_at(digits);
    let each = match unit {
        "" | "m" | "min" | "mins" | "minute" | "minutes" => 1,
        "h" | "hr" | "hrs" | "hour" | "hours" => 60,
        _ => return None,
    };
    let minutes = number.parse::<u64>().ok()?.checked_mul(each)?;
    (1..=LONGEST_SLEEP).contains(&minutes).then_some(minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_comes_before_what_only_touches_on_the_words() {
        assert_eq!(fit("up nex", "Toggle Up Next", "queue"), Some(Fit::Name));
        assert_eq!(fit("SL HAR", "Slow Harbour", ""), Some(Fit::Name));
        assert_eq!(fit("stop", "Play / Pause", "resume stop"), Some(Fit::Loose));
        assert_eq!(fit("low", "Slow Harbour", ""), Some(Fit::Loose));
        assert_eq!(fit("  ", "Slow Harbour", ""), Some(Fit::Loose));
        assert_eq!(fit("rm -rf", "Slow Harbour", ""), None);
    }

    #[test]
    fn a_sleep_timer_takes_any_length_up_to_half_a_day() {
        for (typed, minutes) in [
            ("sleep 25", 25),
            ("Sleep in 25 minutes", 25),
            ("sleep 25m", 25),
            ("sleep 2 hours", 120),
            ("sleep 1h", 60),
            ("sleep 720", 720),
        ] {
            assert_eq!(sleep_minutes(typed), Some(minutes), "{typed}");
        }
        for typed in [
            "sleep",
            "sleep 0",
            "sleep 721",
            "sleep 13 hours",
            "sleep 99999999999999999999",
            "sleep 5 songs",
            "sleepwalkers 25",
            "25",
        ] {
            assert_eq!(sleep_minutes(typed), None, "{typed}");
        }
    }
}
