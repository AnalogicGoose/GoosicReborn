//! Performance checks for the catalog parser, which turns every page the shell shows.
//!
//! Ignored in an ordinary `cargo test`; CI runs them optimised with
//! `cargo test --release --workspace --test performance -- --ignored --nocapture`. Budgets
//! carry wide headroom, and each check compares a page with one ten times larger, so a parser
//! that turned quadratic fails on any machine.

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

fn check(name: &str, small: Duration, large: Duration, budget: Duration) {
    let ratio = large.as_secs_f64() / small.as_secs_f64().max(1e-6);
    eprintln!("perf {name}: {large:?} (budget {budget:?}), x10 input took x{ratio:.1}");
    assert!(large <= budget, "{name} took {large:?}, over {budget:?}");
    assert!(
        ratio < 40.0,
        "{name} grew x{ratio:.1} for x10 input; not linear"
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
    let (small, large) = (playlist(500), playlist(5_000));
    assert_eq!(
        goosic_catalog::track_list_page("VLPL", &large).tracks.len(),
        5_000
    );
    check(
        "catalog: a 5,000-song playlist",
        best_of(3, || goosic_catalog::track_list_page("VLPL", &small)),
        best_of(3, || goosic_catalog::track_list_page("VLPL", &large)),
        Duration::from_millis(500),
    );
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_a_page_of_many_shelves_parses_in_linear_time() {
    let (small, large) = (home(10), home(100));
    check(
        "catalog: a page of 100 shelves of 20",
        best_of(3, || {
            goosic_catalog::browse_page("FEmusic_home", "Home", &small)
        }),
        best_of(3, || {
            goosic_catalog::browse_page("FEmusic_home", "Home", &large)
        }),
        Duration::from_millis(500),
    );
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_a_large_search_parses_in_linear_time() {
    let small = json!({"contents": (0..300).map(song).collect::<Vec<_>>()});
    let large = json!({"contents": (0..3_000).map(song).collect::<Vec<_>>()});
    check(
        "catalog: a 3,000-row search",
        best_of(3, || goosic_catalog::search_page("signal", &small)),
        best_of(3, || goosic_catalog::search_page("signal", &large)),
        Duration::from_millis(500),
    );
}
