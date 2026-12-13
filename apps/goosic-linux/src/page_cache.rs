//! The last copy of each catalog page seen, so opening it again is instant, as the macOS and
//! Windows shells do.
//!
//! A page shown before is drawn from its copy at once. Whether it is also asked for again follows
//! the macOS `CatalogFreshness` rule: each kind of page stays believable for as long as the thing
//! behind it takes to move, and past that it is shown and refreshed behind the user, replacing
//! what is on screen only if the answer differs. Only a page's first part is kept, never its
//! continuation cursor, and the copies are the catalog's own small shape (titles, ids, artwork
//! addresses, durations), never credentials. They live per account under the XDG cache directory,
//! so the first page after a restart is instant too, and an account's copies are deleted when it
//! is removed.

use goosic_protocol::CatalogPage;
use goosic_shell_support::navigation::{CatalogKey, Route};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How many copies are held in memory; the rest are read back from disk when needed.
const MEMORY_ENTRIES: usize = 64;
/// The scope of pages read without an account.
pub const CATALOG_SCOPE: &str = "catalog";

/// What to do with a page, given how old its copy is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing usable is kept; the screen has to wait for an answer.
    Load,
    /// Kept and recent enough to stand on its own. No request.
    Serve,
    /// Kept, shown at once, and refreshed behind it.
    ServeAndRevalidate,
}

/// How long each kind of page stays believable, chosen by how fast the thing behind it moves:
/// a library changes because the listener changed it, often in another client seconds ago; Home
/// and the editorial routes move upstream over hours; an album's track list is fixed once
/// published.
pub fn lifetime(key: &CatalogKey) -> Duration {
    let seconds = match key {
        CatalogKey::Route(Route::Library) => 60,
        CatalogKey::Route(Route::Home) => 5 * 60,
        CatalogKey::Route(_) | CatalogKey::Category(_) => 15 * 60,
        CatalogKey::Search { .. } => 10 * 60,
        CatalogKey::Album(_) | CatalogKey::Playlist(_) => 60 * 60,
        CatalogKey::Artist(_) => 30 * 60,
    };
    Duration::from_secs(seconds)
}

pub fn verdict(saved_at: Option<SystemTime>, now: SystemTime, lifetime: Duration) -> Verdict {
    let Some(saved_at) = saved_at else {
        return Verdict::Load;
    };
    // A copy from the future means the clock moved, not that it is unusually fresh.
    match now.duration_since(saved_at) {
        Ok(age) if age < lifetime => Verdict::Serve,
        _ => Verdict::ServeAndRevalidate,
    }
}

/// The name a page's copy is kept under, or `None` for a page that is not kept on disk: a search
/// is only worth keeping for the session it was typed in.
pub fn name_for(key: &CatalogKey, library_browse_id: &str) -> Option<String> {
    Some(match key {
        CatalogKey::Route(Route::Library) => format!("library:{library_browse_id}"),
        CatalogKey::Route(route) => format!("route:{route:?}"),
        CatalogKey::Search { .. } => return None,
        CatalogKey::Album(id) => format!("album:{id}"),
        CatalogKey::Artist(id) => format!("artist:{id}"),
        CatalogKey::Playlist(id) => format!("playlist:{id}"),
        CatalogKey::Category(id) => format!("category:{id}"),
    })
}

#[derive(Debug, Clone, PartialEq)]
struct Saved {
    /// Seconds since the epoch; zero marks a copy that must be refreshed on its next showing.
    saved_at: u64,
    page: CatalogPage,
}

impl Saved {
    fn to_json(&self) -> Option<String> {
        serde_json::to_string(&serde_json::json!({
            "savedAt": self.saved_at,
            "page": serde_json::to_value(&self.page).ok()?,
        }))
        .ok()
    }

    fn from_json(text: &str) -> Option<Self> {
        let mut value: serde_json::Value = serde_json::from_str(text).ok()?;
        Some(Self {
            saved_at: value.get("savedAt")?.as_u64()?,
            page: serde_json::from_value(value.get_mut("page")?.take()).ok()?,
        })
    }
}

pub struct PageCache {
    root: Option<PathBuf>,
    memory: RefCell<HashMap<String, Saved>>,
    order: RefCell<VecDeque<String>>,
}

impl PageCache {
    pub fn new() -> Self {
        Self::at(Some(
            gtk::glib::user_cache_dir().join("goosic").join("pages"),
        ))
    }

    /// A cache kept under `root`, or in memory only when there is none.
    pub fn at(root: Option<PathBuf>) -> Self {
        Self {
            root,
            memory: RefCell::default(),
            order: RefCell::default(),
        }
    }

    /// The copy of `name` in `scope` and when it was saved.
    pub fn get(&self, scope: &str, name: &str) -> Option<(CatalogPage, SystemTime)> {
        let full = full_name(scope, name);
        let kept = self.memory.borrow().get(&full).cloned();
        let saved = match kept {
            Some(saved) => saved,
            None => {
                let text = std::fs::read_to_string(self.path(scope, name)?).ok()?;
                let saved = Saved::from_json(&text)?;
                self.remember(full, saved.clone());
                saved
            }
        };
        Some((saved.page, UNIX_EPOCH + Duration::from_secs(saved.saved_at)))
    }

    /// Keeps `page` as the copy of `name`, without its cursor, and says whether it differs from
    /// the copy it replaces.
    pub fn put(&self, scope: &str, name: &str, page: &CatalogPage, now: SystemTime) -> bool {
        let page = CatalogPage {
            next_cursor: None,
            ..page.clone()
        };
        let previous = self.get(scope, name).map(|(page, _)| page);
        let changed = previous.as_ref() != Some(&page);
        let saved = Saved {
            saved_at: now
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs().max(1)),
            page,
        };
        self.write(scope, name, &saved);
        self.remember(full_name(scope, name), saved);
        changed
    }

    /// Marks every copy in `scope` for refreshing on its next showing, as a change the listener
    /// just made to their library requires. The copies are still shown meanwhile.
    pub fn expire(&self, scope: &str) {
        let prefix = format!("{scope}/");
        for (full, saved) in self.memory.borrow_mut().iter_mut() {
            if full.starts_with(&prefix) {
                saved.saved_at = 0;
            }
        }
        let Some(folder) = self.folder(scope) else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some(mut saved) = Saved::from_json(&text) {
                saved.saved_at = 0;
                if let Some(text) = saved.to_json() {
                    let _ = std::fs::write(&path, text);
                }
            }
        }
    }

    /// Forgets every copy kept for an account, as removing it must.
    pub fn forget(&self, scope: &str) {
        let prefix = format!("{scope}/");
        self.memory
            .borrow_mut()
            .retain(|full, _| !full.starts_with(&prefix));
        self.order
            .borrow_mut()
            .retain(|full| !full.starts_with(&prefix));
        if let Some(folder) = self.folder(scope) {
            let _ = std::fs::remove_dir_all(folder);
        }
    }

    fn remember(&self, full: String, saved: Saved) {
        let mut order = self.order.borrow_mut();
        order.retain(|existing| existing != &full);
        order.push_back(full.clone());
        let mut memory = self.memory.borrow_mut();
        memory.insert(full, saved);
        while order.len() > MEMORY_ENTRIES {
            if let Some(oldest) = order.pop_front() {
                memory.remove(&oldest);
            }
        }
    }

    fn write(&self, scope: &str, name: &str, saved: &Saved) {
        let Some(path) = self.path(scope, name) else {
            return;
        };
        let Some(text) = saved.to_json() else {
            return;
        };
        // The copy on disk is a convenience; the page on screen is already right.
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let partial = path.with_extension("partial");
        if std::fs::write(&partial, text).is_ok() {
            let _ = std::fs::rename(&partial, &path);
        }
    }

    fn folder(&self, scope: &str) -> Option<PathBuf> {
        Some(self.root.as_ref()?.join(safe(scope)))
    }

    fn path(&self, scope: &str, name: &str) -> Option<PathBuf> {
        Some(self.folder(scope)?.join(format!("{}.json", safe(name))))
    }
}

impl Default for PageCache {
    fn default() -> Self {
        Self::new()
    }
}

fn full_name(scope: &str, name: &str) -> String {
    format!("{scope}/{name}")
}

/// A file name that keeps a readable stem and stays unique: unsafe characters become `_`, and a
/// hash of the original tells apart names that differ only in those.
fn safe(name: &str) -> String {
    let stem: String = name
        .chars()
        .take(80)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{stem}-{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(title: &str, cursor: Option<&str>) -> CatalogPage {
        CatalogPage {
            id: "page".into(),
            title: title.to_owned(),
            next_cursor: cursor.map(str::to_owned),
            ..Default::default()
        }
    }

    fn root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("goosic-pages-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn each_kind_of_page_stays_believable_as_long_as_what_is_behind_it() {
        let now = UNIX_EPOCH + Duration::from_secs(10_000);
        let library = lifetime(&CatalogKey::Route(Route::Library));
        let album = lifetime(&CatalogKey::Album("a".into()));
        assert_eq!(library, Duration::from_secs(60));
        assert_eq!(album, Duration::from_secs(3600));
        assert_eq!(verdict(None, now, album), Verdict::Load);
        let two_minutes_ago = now - Duration::from_secs(120);
        assert_eq!(verdict(Some(two_minutes_ago), now, album), Verdict::Serve);
        assert_eq!(
            verdict(Some(two_minutes_ago), now, library),
            Verdict::ServeAndRevalidate
        );
        // A clock that moved back still shows the copy and refreshes it.
        let future = now + Duration::from_secs(60);
        assert_eq!(
            verdict(Some(future), now, album),
            Verdict::ServeAndRevalidate
        );
        assert_eq!(
            name_for(
                &CatalogKey::Search {
                    query: "q".into(),
                    filter: goosic_shell_support::navigation::SearchFilter::All
                },
                ""
            ),
            None
        );
        assert_eq!(
            name_for(&CatalogKey::Route(Route::Library), "FEmusic_liked_albums").as_deref(),
            Some("library:FEmusic_liked_albums")
        );
    }

    #[test]
    fn a_copy_outlives_the_process_without_its_cursor_and_reports_changes() {
        let folder = root("restart");
        let now = UNIX_EPOCH + Duration::from_secs(5_000);
        let first = PageCache::at(Some(folder.clone()));
        assert!(first.put("account", "album:x", &page("Album", Some("cursor")), now));
        assert!(!first.put("account", "album:x", &page("Album", Some("other")), now));
        assert!(first.put("account", "album:x", &page("Renamed", None), now));

        let second = PageCache::at(Some(folder.clone()));
        let (kept, saved_at) = second.get("account", "album:x").unwrap();
        assert_eq!(kept.title, "Renamed");
        assert_eq!(kept.next_cursor, None);
        assert_eq!(saved_at, now);
        assert!(second.get("other", "album:x").is_none());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn expiring_an_account_keeps_its_copies_but_refreshes_them_and_forgetting_removes_them() {
        let folder = root("forget");
        let now = UNIX_EPOCH + Duration::from_secs(5_000);
        let cache = PageCache::at(Some(folder.clone()));
        cache.put("account", "library:VLLM", &page("Liked", None), now);
        cache.put(CATALOG_SCOPE, "route:Home", &page("Home", None), now);
        cache.expire("account");
        let (_, saved_at) = cache.get("account", "library:VLLM").unwrap();
        assert_eq!(saved_at, UNIX_EPOCH);
        let reread = PageCache::at(Some(folder.clone()));
        assert_eq!(reread.get("account", "library:VLLM").unwrap().1, UNIX_EPOCH);
        assert_eq!(cache.get(CATALOG_SCOPE, "route:Home").unwrap().1, now);

        cache.forget("account");
        assert!(cache.get("account", "library:VLLM").is_none());
        assert!(PageCache::at(Some(folder.clone()))
            .get("account", "library:VLLM")
            .is_none());
        assert!(cache.get(CATALOG_SCOPE, "route:Home").is_some());
        assert_ne!(safe("a/b"), safe("a_b"));
        let _ = std::fs::remove_dir_all(folder);
    }
}
