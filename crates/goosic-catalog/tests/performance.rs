//! Performance checks for the catalog parser, which turns every page the shell shows.
//!
//! Ignored in an ordinary `cargo test`; CI runs them optimised, one at a time, with
//! `make test-performance`. Each check holds a realistic page to a budget with wide headroom,
//! then times two pages four times apart in size, so a parser that turned quadratic fails on
//! any machine. Both of those pages are far larger than a CPU cache: a small page that fits in
//! cache parses several times faster per row than a large one that does not, which reads as a
//! false quadratic on runners with small caches.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

fn best_of<T>(runs: usize, mut work: impl FnMut() -> T) -> Duration {
    (0..runs)
        .map(|_| {
            let started = Instant::now();
            std::hint::black_box(work());
            started.elapsed()
        })
        .min()
        .unwrap()
}

/// Times `parse` on a realistic page against `budget`, then on two pages of `rows` and four times
/// `rows`, and fails if the larger one grows by more than linear time with room for noise.
fn check<T>(
    name: &str,
    realistic: &T,
    budget: Duration,
    (rows, larger): (&T, &T),
    parse: impl Fn(&T) -> usize,
) {
    let took = best_of(3, || parse(realistic));
    // The two sizes are timed in alternation, keeping the best of each. Timed one after the
    // other, a runner that slowed down for a few seconds slowed only the second size, and a
    // linear parser read as x10 for x4 input; alternating spreads any slow patch over both.
    let (mut small, mut large) = (Duration::MAX, Duration::MAX);
    for _ in 0..5 {
        small = small.min(best_of(1, || parse(rows)));
        large = large.min(best_of(1, || parse(larger)));
    }
    let ratio = large.as_secs_f64() / small.as_secs_f64().max(1e-6);
    eprintln!("perf {name}: {took:?} (budget {budget:?}), x4 input took x{ratio:.1}");
    assert!(took <= budget, "{name} took {took:?}, over {budget:?}");
    // Linear growth is x4 and quadratic is x16.
    assert!(
        ratio < 10.0,
        "{name} grew x{ratio:.1} for x4 input; not linear"
    );
}

fn flex(text: Value) -> Value {
    json!({"musicResponsiveListItemFlexColumnRenderer": {"text": text}})
}

fn song(index: usize) -> Value {
    json!({"musicResponsiveListItemRenderer": {
        "flexColumns": [
            flex(json!({"runs": [{
                "text": format!("Song {index}"),
                "navigationEndpoint": {"watchEndpoint": {"videoId": format!("v{index:010}")}}
            }]})),
            flex(json!({"runs": [
                {"text": "Song"}, {"text": " • "},
                {"text": format!("Artist {}", index % 50), "navigationEndpoint": {"browseEndpoint": {
                    "browseId": format!("UC{}", index % 50),
                    "browseEndpointContextSupportedConfigs": {
                        "browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}
                    }
                }}},
                {"text": " • "}, {"text": "3:42"}
            ]}))
        ],
        "playlistItemData": {"videoId": format!("v{index:010}")},
        "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
            {"url": format!("https://example.test/{index}.jpg"), "width": 226, "height": 226}
        ]}}}
    }})
}

fn playlist(songs: usize) -> Value {
    json!({
        "header": {"musicResponsiveHeaderRenderer": {"title": {"runs": [{"text": "Liked Music"}]}}},
        "contents": (0..songs).map(song).collect::<Vec<_>>()
    })
}

fn home(shelves: usize) -> Value {
    json!({"contents": (0..shelves).map(|shelf| json!({"musicShelfRenderer": {
        "title": {"runs": [{"text": format!("Shelf {shelf}")}]},
        "contents": (0..20).map(|row| song(shelf * 20 + row)).collect::<Vec<_>>()
    }})).collect::<Vec<_>>()})
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_a_long_playlist_parses_in_linear_time() {
    let realistic = playlist(5_000);
    assert_eq!(
        goosic_catalog::track_list_page("VLPL", &realistic)
            .tracks
            .len(),
        5_000
    );
    check(
        "catalog: a 5,000-song playlist",
        &realistic,
        Duration::from_millis(500),
        (&playlist(10_000), &playlist(40_000)),
        |page| goosic_catalog::track_list_page("VLPL", page).tracks.len(),
    );
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_a_page_of_many_shelves_parses_in_linear_time() {
    check(
        "catalog: a page of 100 shelves of 20",
        &home(100),
        Duration::from_millis(500),
        (&home(500), &home(2_000)),
        |page| {
            goosic_catalog::browse_page("FEmusic_home", "Home", page)
                .shelves
                .len()
        },
    );
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_a_large_search_parses_in_linear_time() {
    let rows = |count: usize| json!({"contents": (0..count).map(song).collect::<Vec<_>>()});
    check(
        "catalog: a 3,000-row search",
        &rows(3_000),
        Duration::from_millis(500),
        (&rows(10_000), &rows(40_000)),
        |page| goosic_catalog::search_page("signal", page).shelves.len(),
    );
}
