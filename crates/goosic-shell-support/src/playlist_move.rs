//! A move between loaded playlist rows needs their authoritative entry identities. A missing
//! identity must never become the protocol's absent successor, which means the end of the list.

/// `Some(Some(id))` moves before a known entry, `Some(None)` moves to the known end, and `None`
/// means the requested adjacent move cannot be expressed safely. A partial page may still move
/// between loaded, identifiable rows but can never infer the end from its loaded row count.
pub fn successor(
    entries: &[Option<String>],
    row: usize,
    up: bool,
    complete_end: bool,
) -> Option<Option<&str>> {
    let id_at = |index: usize| {
        let id = entries.get(index)?.as_deref().filter(|id| !id.is_empty())?;
        // Intentional repeated songs have different entry IDs. Repeated *entry* IDs cannot name
        // one occurrence confidently and must not become a remote edit.
        (entries
            .iter()
            .filter(|one| one.as_deref() == Some(id))
            .count()
            == 1)
            .then_some(id)
    };
    let _source = id_at(row)?;
    if up {
        return Some(Some(id_at(row.checked_sub(1)?)?));
    }
    let adjacent = row.checked_add(1)?;
    let _crossed = id_at(adjacent)?;
    let before = adjacent.checked_add(1)?;
    if before == entries.len() && complete_end {
        Some(None)
    } else {
        Some(Some(id_at(before)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ids(entries: &[Option<&str>]) -> Vec<Option<String>> {
        entries.iter().map(|id| id.map(str::to_owned)).collect()
    }
    #[test]
    fn an_unknown_or_ambiguous_entry_never_becomes_move_to_end() {
        let up = ids(&[Some("1"), None, Some("3")]);
        assert_eq!(successor(&up, 2, true, true), None);
        let down = ids(&[Some("1"), Some("2"), None]);
        assert_eq!(successor(&down, 0, false, true), None);
        assert_eq!(successor(&down, 2, true, true), None);
        let empty = ids(&[Some("1"), Some(""), Some("3")]);
        assert_eq!(successor(&empty, 0, false, true), None);
        let same = ids(&[Some("entry"), Some("entry"), Some("other")]);
        assert_eq!(successor(&same, 0, false, true), None);
        assert_eq!(successor(&same, 2, true, true), None);
    }
    #[test]
    fn only_a_complete_page_has_an_addressable_end() {
        let list = ids(&[Some("one"), Some("two")]);
        assert_eq!(successor(&list, 0, false, false), None);
        assert_eq!(successor(&list, 0, false, true), Some(None));
        assert_eq!(successor(&list, 1, false, true), None, "already last");
        assert_eq!(successor(&list, 0, true, true), None, "already first");
    }
    #[test]
    fn loaded_identifiable_rows_move_even_on_a_partial_page() {
        let list = ids(&[Some("first"), Some("second"), Some("last-loaded")]);
        assert_eq!(successor(&list, 0, false, false), Some(Some("last-loaded")));
        assert_eq!(successor(&list, 2, true, false), Some(Some("second")));
        assert_eq!(successor(&list, 1, false, false), None);
    }
}
