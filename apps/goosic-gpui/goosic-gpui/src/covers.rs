//! The covers a window is drawing, and as many of the last ones as fit in `KEPT`.
//!
//! A decoded cover is far larger than the file it came from, so holding every one a session has
//! shown grew without end. One that is let go comes back from the file, which the image client
//! keeps for a while (`artwork.rs`), or from the network.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    hash, App, AppContext, Entity, Global, ImageCache, ImageCacheError, ImageCacheItem,
    RenderImage, Resource, Window,
};

/// Bytes of decoded pictures, those on screen among them.
const KEPT: usize = 24 * 1024 * 1024;
/// A picture asked for less than this long ago may be on screen.
const SHOWN: Duration = Duration::from_secs(1);

struct Cover {
    item: ImageCacheItem,
    asked: Instant,
}

#[derive(Default)]
pub struct Covers(HashMap<u64, Cover>);

struct Shared(Entity<Covers>);
impl Global for Shared {}

impl Covers {
    /// One store for every window, as they show the same song.
    pub fn shared(cx: &mut App) -> Entity<Covers> {
        if let Some(shared) = cx.try_global::<Shared>() {
            return shared.0.clone();
        }
        let covers = cx.new(|_| Covers::default());
        cx.set_global(Shared(covers.clone()));
        covers
    }

    fn make_room(&mut self, now: Instant, window: &mut Window, cx: &mut App) {
        let held = self.0.iter().map(|(key, cover)| {
            let bytes = match cover.item.get() {
                Some(Ok(picture)) => picture.as_bytes(0).map_or(0, <[u8]>::len),
                _ => 0,
            };
            (*key, bytes, now.saturating_duration_since(cover.asked))
        });
        for key in surplus(held.collect(), KEPT) {
            if let Some(Some(Ok(picture))) = self.0.remove(&key).map(|cover| cover.item.get()) {
                cx.drop_image(picture, Some(window));
            }
        }
    }
}

/// Which pictures to let go, given each one's bytes and how long ago it was asked for: the oldest
/// first, until the rest fit, and never one that may be on screen.
fn surplus(mut held: Vec<(u64, usize, Duration)>, kept: usize) -> Vec<u64> {
    let mut total: usize = held.iter().map(|(_, bytes, _)| bytes).sum();
    held.retain(|(_, _, idle)| *idle >= SHOWN);
    held.sort_by_key(|(_, _, idle)| std::cmp::Reverse(*idle));
    held.into_iter()
        .take_while(|(_, bytes, _)| {
            let over = total > kept;
            total -= bytes;
            over
        })
        .map(|(key, _, _)| key)
        .collect()
}

impl ImageCache for Covers {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let (key, now) = (hash(resource), Instant::now());
        // One that failed is tried again when it is next come across, not at every frame.
        let failed = self.0.get(&key).is_some_and(|cover| {
            now.saturating_duration_since(cover.asked) >= SHOWN
                && matches!(cover.item.get(), Some(Err(_)))
        });
        if failed {
            self.0.remove(&key);
        }
        if !self.0.contains_key(&key) {
            self.make_room(now, window, cx);
            let item = ImageCacheItem::new(resource, cx);
            self.0.insert(key, Cover { item, asked: now });
        }
        let cover = self.0.get_mut(&key)?;
        cover.asked = now;
        cover.item.use_image(window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_unseen_go_first_and_only_until_the_rest_fit() {
        let ago = Duration::from_secs;
        let held = vec![
            (1, 40, ago(5)),
            (2, 40, ago(0)),
            (3, 40, ago(9)),
            (4, 40, ago(2)),
        ];
        assert_eq!(surplus(held.clone(), 200), Vec::<u64>::new());
        assert_eq!(surplus(held.clone(), 130), vec![3]);
        assert_eq!(surplus(held.clone(), 100), vec![3, 1]);
        // What is on screen stays, however much it comes to.
        assert_eq!(surplus(held, 0), vec![3, 1, 4]);
    }
}
