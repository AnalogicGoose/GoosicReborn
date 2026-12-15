//! Performance checks for lyrics parsing. Ignored in an ordinary `cargo test`; CI runs them
//! optimised with `cargo test --release --workspace --test performance -- --ignored`.

use std::time::{Duration, Instant};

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

fn lrc(lines: usize) -> String {
    let mut text = String::from("[ar:Signal Fires]\n[ti:Afterglow]\n[offset:120]\n");
    for index in 0..lines {
        let total = index * 1_700;
        text.push_str(&format!(
            "[{:02}:{:02}.{:02}]Line {index} of a long song, with words enough to be real\n",
            total / 60_000,
            (total / 1000) % 60,
            (total / 10) % 100
        ));
    }
    text
}

/// The parser keeps at most 2,000 lines, so the size checks stay under that and a separate
/// check feeds it a hostile file far past it.
#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_long_lyrics_parse_in_linear_time() {
    let (small, large) = (lrc(200), lrc(2_000));
    assert_eq!(goosic_lyrics::parse_lrc(&large).len(), 2_000);
    let small_time = best_of(5, || goosic_lyrics::parse_lrc(&small));
    let large_time = best_of(5, || goosic_lyrics::parse_lrc(&large));
    let ratio = large_time.as_secs_f64() / small_time.as_secs_f64().max(1e-6);
    eprintln!("perf lyrics: 2,000 timed lines {large_time:?}, x10 input x{ratio:.1}");
    assert!(large_time <= Duration::from_millis(100));
    assert!(
        ratio < 40.0,
        "lyrics parsing grew x{ratio:.1} for x10 input"
    );
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_a_hostile_lyrics_file_stays_bounded() {
    // 200,000 timed lines from a provider: the parser keeps its cap and finishes quickly.
    let hostile = lrc(200_000);
    let elapsed = best_of(3, || goosic_lyrics::parse_lrc(&hostile));
    let plain = best_of(3, || goosic_lyrics::parse_plain(&hostile));
    eprintln!("perf lyrics: 200,000-line file {elapsed:?}, as plain text {plain:?}");
    assert!(goosic_lyrics::parse_lrc(&hostile).len() <= 2_000);
    assert!(elapsed <= Duration::from_secs(1));
    assert!(plain <= Duration::from_secs(1));
}
