//! The covers a window is drawing, and as many of the last ones as fit in `KEPT`.
//!
//! A decoded cover is far larger than the file it came from, so holding every one a session has
//! shown grew without end. One that is let go comes back from the file, which the image client
//! keeps for a while (`artwork.rs`), or from the network.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    hash, App, AppContext, Entity, EntityId, Global, ImageCache, ImageCacheError, ImageCacheItem,
    RenderImage, Resource, Window,
};

/// Bytes of decoded pictures, those on screen among them.
const KEPT: usize = 24 * 1024 * 1024;
/// Failed and pending images have no decoded bytes, but still occupy a cache entry. The
/// byte budget alone cannot bound those while browsing a long catalog.
const MAX_COVERS: usize = 512;
/// A picture asked for less than this long ago may be on screen.
const SHOWN: Duration = Duration::from_secs(1);

struct Cover {
    item: ImageCacheItem,
    asked: Instant,
    /// A window can sit still for longer than SHOWN while an image loads. If we cancel
    /// that load, its subscribers need another draw to request a replacement.
    waiting: HashSet<EntityId>,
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
        // Leave room for the new entry as well as for its eventual decoded image.
        let retired = surplus(held.collect(), KEPT, MAX_COVERS - 1);
        self.retire(retired, window, cx);
    }

    fn retire(&mut self, retired: Vec<u64>, window: &mut Window, cx: &mut App) {
        let mut waiting = HashSet::new();
        for key in retired {
            let Some(cover) = self.0.remove(&key) else {
                continue;
            };
            match cover.item.get() {
                Some(Ok(picture)) => cx.drop_image(picture, Some(window)),
                Some(Err(_)) => {}
                None => waiting.extend(cover.waiting),
            }
        }
        if !waiting.is_empty() {
            // As when GPUI removes a pending asset, defer until outside the draw. A
            // canceled task cannot report its result, even if one of these views still
            // needs the cover. Notify each waiting view only once for the eviction batch.
            cx.defer(move |cx| {
                for view in waiting {
                    cx.notify(view);
                }
            });
        }
    }
}

/// Which entries to let go, given each one's bytes and how long ago it was asked for: the oldest
/// first until both budgets fit, and never one that may be on screen.
fn surplus(mut held: Vec<(u64, usize, Duration)>, kept: usize, limit: usize) -> Vec<u64> {
    let mut total: usize = held.iter().map(|(_, bytes, _)| bytes).sum();
    let mut count = held.len();
    if total <= kept && count <= limit {
        return Vec::new();
    }
    held.retain(|(_, _, idle)| *idle >= SHOWN);
    held.sort_by_key(|(_, _, idle)| std::cmp::Reverse(*idle));
    held.into_iter()
        .take_while(|(_, bytes, _)| {
            let over = total > kept || count > limit;
            total -= bytes;
            count -= 1;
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
            self.0.insert(
                key,
                Cover {
                    item,
                    asked: now,
                    waiting: HashSet::new(),
                },
            );
        }
        let cover = self.0.get_mut(&key)?;
        cover.asked = now;
        let image = cover.item.use_image(window);
        if image.is_none() {
            cover.waiting.insert(window.current_view());
        } else {
            cover.waiting.clear();
        }
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second window can remain visible without another frame for longer than SHOWN.
    /// Dropping its pending image must wake it and request a replacement, not leave it blank.
    #[gpui::test]
    fn retiring_a_pending_cover_wakes_its_idle_subscriber(cx: &mut gpui::TestAppContext) {
        use gpui::{Context, IntoElement, Render};
        use http_client::{AsyncBody, FakeHttpClient, Response};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Mutex;

        const URI: &str = "https://lh3.googleusercontent.com/synthetic-cover";
        let (first_sender, first_receiver) = futures::channel::oneshot::channel::<()>();
        let first_receiver = Arc::new(Mutex::new(Some(first_receiver)));
        let calls = Arc::new(AtomicUsize::new(0));
        let client = FakeHttpClient::create({
            let calls = calls.clone();
            move |_| {
                let first = if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    first_receiver.lock().unwrap().take()
                } else {
                    None
                };
                async move {
                    if let Some(first) = first {
                        let _ = first.await;
                    }
                    let mut png = std::io::Cursor::new(Vec::new());
                    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                        4,
                        4,
                        image::Rgba([100, 130, 150, 255]),
                    ))
                    .write_to(&mut png, image::ImageFormat::Png)
                    .unwrap();
                    Ok(Response::builder()
                        .status(200)
                        .body(AsyncBody::from(png.into_inner()))?)
                }
            }
        });
        struct Viewing {
            covers: Entity<Covers>,
            loaded: bool,
        }
        impl Render for Viewing {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let source = Resource::Uri(URI.into());
                self.loaded = self
                    .covers
                    .update(cx, |covers, cx| covers.load(&source, window, cx))
                    .is_some_and(|result| result.is_ok());
                gpui::div()
            }
        }
        let covers = cx.update(|cx| {
            cx.set_http_client(client);
            Covers::shared(cx)
        });
        let (view, cx) = cx.add_window_view(|_, _| Viewing {
            covers: covers.clone(),
            loaded: false,
        });
        cx.run_until_parked();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(!view.read_with(cx, |view, _| view.loaded));

        let key = hash(&Resource::Uri(URI.into()));
        cx.update(|window, cx| {
            covers.update(cx, |covers, cx| {
                assert!(covers
                    .0
                    .get(&key)
                    .is_some_and(|cover| cover.item.get().is_none() && !cover.waiting.is_empty()));
                // This is the production retirement path after the budget has selected
                // a pending image which has not been used in more than SHOWN.
                covers.retire(vec![key], window, cx);
            });
        });
        cx.run_until_parked();
        assert!(
            first_sender.send(()).is_err(),
            "the old request was canceled"
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "the idle view requested a new image"
        );
        assert!(view.read_with(cx, |view, _| view.loaded));
    }

    #[test]
    fn the_longest_unseen_go_first_and_only_until_the_rest_fit() {
        let ago = Duration::from_secs;
        let held = vec![
            (1, 40, ago(5)),
            (2, 40, ago(0)),
            (3, 40, ago(9)),
            (4, 40, ago(2)),
        ];
        assert_eq!(surplus(held.clone(), 200, MAX_COVERS), Vec::<u64>::new());
        assert_eq!(surplus(held.clone(), 130, MAX_COVERS), vec![3]);
        assert_eq!(surplus(held.clone(), 100, MAX_COVERS), vec![3, 1]);
        // What is on screen stays, however much it comes to.
        assert_eq!(surplus(held, 0, MAX_COVERS), vec![3, 1, 4]);
    }

    #[test]
    fn zero_byte_failures_and_pending_images_still_count_toward_the_entry_budget() {
        let ago = Duration::from_secs;
        let held = (0..700)
            .map(|key| (key, 0, ago(key + 2)))
            .chain([(700, 0, ago(0)), (701, 0, ago(0))])
            .collect::<Vec<_>>();
        let dropped = surplus(held, KEPT, MAX_COVERS - 1);
        assert_eq!(dropped, (509..700).rev().collect::<Vec<_>>());
        assert_eq!(702 - dropped.len() + 1, MAX_COVERS);
    }

    #[test]
    fn visible_burst_contracts_on_the_next_insertion_without_retiring_recent_entries() {
        let count = MAX_COVERS + 80;
        let recent = (0..count as u64)
            .map(|key| (key, 0, SHOWN - Duration::from_millis(1)))
            .collect();
        assert!(surplus(recent, KEPT, MAX_COVERS - 1).is_empty());

        let next_insertion = (0..count as u64)
            .map(|key| {
                let idle = if key < 100 {
                    SHOWN + Duration::from_millis(100 - key)
                } else {
                    SHOWN - Duration::from_millis(1)
                };
                (key, 0, idle)
            })
            .collect();
        let retired = surplus(next_insertion, KEPT, MAX_COVERS - 1);
        assert_eq!(retired, (0..81).collect::<Vec<_>>());
        assert_eq!(count - retired.len() + 1, MAX_COVERS);
    }

    #[test]
    fn entry_pressure_does_not_evict_recently_used_images_or_drop_extra_bytes() {
        let ago = Duration::from_secs;
        let held = vec![
            (1, 0, ago(9)),
            (2, 40, ago(5)),
            (3, 0, ago(2)),
            (4, 40, ago(0)),
            (5, 0, ago(0)),
        ];
        assert_eq!(surplus(held.clone(), 80, 4), [1]);
        assert_eq!(surplus(held.clone(), 40, 4), [1, 2]);
        // A visible burst can exceed the soft cap, as it can the byte budget.
        assert_eq!(surplus(held, 0, 0), [1, 2, 3]);
    }
}
