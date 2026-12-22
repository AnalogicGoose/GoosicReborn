//! The searches offered again on the Search page and under its field.
//! Kept to the same cases as the Swift and C# shells' `RecentSearches`.

/// How many are kept.
pub const LIMIT: usize = 8;

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// `query` first, without a second copy of it, at most [`LIMIT`].
pub fn remember(earlier: &[String], query: &str) -> Vec<String> {
    let query = query.trim();
    let newest = (!query.is_empty()).then(|| query.to_owned());
    let rest = earlier
        .iter()
        .filter(|item| query.is_empty() || !same(item, query))
        .cloned();
    newest.into_iter().chain(rest).take(LIMIT).collect()
}

/// What to offer while `typed` is in the field: every recent search when it is empty, those
/// containing it otherwise, and never the text already there.
pub fn suggest(recent: &[String], typed: &str) -> Vec<String> {
    let typed = typed.trim().to_lowercase();
    recent
        .iter()
        .filter(|item| {
            let item = item.to_lowercase();
            item != typed && item.contains(&typed)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn the_newest_search_comes_first_and_only_once() {
        assert_eq!(remember(&list(&["b", "A"]), " a "), list(&["a", "b"]));
        assert_eq!(remember(&list(&["b"]), "  "), list(&["b"]));
        let many: Vec<String> = (0..20).map(|n| n.to_string()).collect();
        let kept = remember(&many, "new");
        assert_eq!((kept.len(), kept[0].as_str()), (LIMIT, "new"));
    }

    #[test]
    fn suggestions_match_what_is_typed_and_never_repeat_it() {
        let recent = list(&["Bad Bunny", "bunny", "Sofia"]);
        assert_eq!(suggest(&recent, ""), recent);
        assert_eq!(suggest(&recent, "BUNNY"), list(&["Bad Bunny"]));
        assert!(suggest(&recent, "nothing").is_empty());
    }
}
