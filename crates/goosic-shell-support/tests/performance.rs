//! Performance checks for the rules every shell runs on its hot paths.
//!
//! Each check times a realistic worst case and holds it to a budget with wide headroom, so a
//! slow CI runner passes and an accidental quadratic does not. Where size matters, a check also
//! compares a small run with one ten times larger: linear work grows about tenfold, and a
//! growth far beyond that fails whatever machine it runs on.
//!
//! They are ignored in an ordinary `cargo test`, which builds without optimisation and would
//! time the wrong thing. CI runs them optimised and one at a time, so they don't compete for
//! the runner's cores:
//!
//! ```sh
//! cargo test --release --workspace --no-fail-fast --test performance -- --ignored \
//!     --nocapture --test-threads=1
//! ```

use std::time::{Duration, Instant};

use goosic_shell_support::bridge;
use goosic_shell_support::framing::FrameReader;
use goosic_shell_support::queue_engine::{Command, LaunchKind, QueueEngine, QueueTrack};

/// The best of a few runs, which is the least disturbed by whatever else the machine is doing.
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

fn report(name: &str, elapsed: Duration, budget: Duration) {
    eprintln!("perf {name}: {elapsed:?} (budget {budget:?})");
    assert!(
        elapsed <= budget,
        "{name} took {elapsed:?}, over its {budget:?} budget"
    );
}

fn library(count: usize) -> Vec<QueueTrack> {
    (0..count)
        .map(|index| QueueTrack::new(format!("v{index:010}"), format!("Song {index}")))
        .collect()
}

fn launch(engine: &mut QueueEngine, tracks: Vec<QueueTrack>) {
    engine.handle(Command::Launch {
        tracks,
        start: Some(0),
        kind: LaunchKind::Ordered,
        source_title: Some("Liked Music".into()),
        source_key: Some("liked".into()),
        shuffle: None,
    });
}

/// Playing a large library through: launch, shuffle, and step to its end. Every command
/// answers with a full snapshot, so this is what a listener's session actually costs.
fn play_through(count: usize) -> usize {
    let mut engine = QueueEngine::with_seed(7);
    launch(&mut engine, library(count));
    engine.handle(Command::ToggleShuffle);
    let mut steps = 0;
    for _ in 0..count {
        let outcome = engine.handle(Command::Next);
        steps += outcome.snapshot.up_next_count.min(1);
    }
    steps
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_queue_plays_a_large_library_through() {
    let small = best_of(3, || play_through(500));
    let large = best_of(3, || play_through(5_000));
    report(
        "queue: 5,000 songs launched, shuffled, played through",
        large,
        Duration::from_secs(2),
    );
    assert_scales_linearly_or_quadratic_bound("queue play-through", small, large);
}

/// The queue answers each command with every entry, so a walk through n songs is n snapshots of
/// n entries: quadratic by design, and cheap at any real queue size. The bound here catches
/// worse than that, such as a per-step sort or search over the whole queue.
fn assert_scales_linearly_or_quadratic_bound(name: &str, small: Duration, large: Duration) {
    let ratio = large.as_secs_f64() / small.as_secs_f64().max(1e-6);
    eprintln!("perf {name}: x10 input took x{ratio:.1} time");
    assert!(
        ratio < 250.0,
        "{name} grew x{ratio:.1} for x10 input; worse than quadratic"
    );
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_queue_edits_on_a_large_queue_stay_fast() {
    let elapsed = best_of(3, || {
        let mut engine = QueueEngine::with_seed(11);
        launch(&mut engine, library(5_000));
        for index in 0..200 {
            let track = QueueTrack::new(format!("n{index:010}"), "Added");
            engine.handle(Command::PlayNext {
                track: track.clone(),
            });
            engine.handle(Command::AddToQueue { track });
        }
        let entries = engine.snapshot().entries;
        let mut reordered = entries.clone();
        reordered[1..].reverse();
        engine.handle(Command::Reorder { entries: reordered });
        for entry in entries.iter().skip(1).step_by(25) {
            engine.handle(Command::Remove { entry: *entry });
        }
        engine.handle(Command::ClearUpcoming { now: 0.0 });
        engine.handle(Command::UndoClear { now: 1.0 })
    });
    report(
        "queue: 400 adds, a reorder and 200 removals on 5,000 songs",
        elapsed,
        Duration::from_secs(1),
    );
}

fn ndjson_stream(frames: usize, frame_bytes: usize) -> Vec<u8> {
    let frame = format!(
        "{{\"requestId\":\"1\",\"ok\":true,\"payload\":\"{}\"}}\n",
        "x".repeat(frame_bytes)
    );
    frame.repeat(frames).into_bytes()
}

/// Feeds a stream in pipe-sized reads, asking for frames after every read as a shell does.
fn read_frames(stream: &[u8], chunk: usize) -> usize {
    let mut reader = FrameReader::default();
    let mut count = 0;
    for piece in stream.chunks(chunk) {
        reader.push(piece);
        while let Some(frame) = reader.next_frame().unwrap() {
            count += 1;
            std::hint::black_box(frame);
        }
    }
    count
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_the_largest_frame_arriving_in_small_reads() {
    // The largest response a shell accepts, delivered in 4 KB reads. The reader looks for the
    // newline from the start of its buffer on every read, which is quadratic in the number of
    // reads, but the frame limit caps it: this is the worst it can get.
    let stream = ndjson_stream(1, goosic_shell_support::MAX_FRAME_BYTES - 64);
    let elapsed = best_of(3, || {
        (0..50).map(|_| read_frames(&stream, 4096)).sum::<usize>()
    });
    report(
        "framing: 50 frames at the size limit, in 4 KB reads",
        elapsed,
        Duration::from_secs(1),
    );
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_a_full_pipe_of_small_frames() {
    // A full 64 KB pipe of small responses read in one go. Taking each frame moves the rest of
    // the buffer forward, so this too is quadratic in the frames per read, and the pipe's size
    // bounds it.
    let stream = ndjson_stream(600, 64);
    assert!(stream.len() <= 64 * 1024);
    let elapsed = best_of(3, || {
        (0..50)
            .map(|_| read_frames(&stream, 64 * 1024))
            .sum::<usize>()
    });
    report(
        "framing: 50 full pipes of 600 small frames",
        elapsed,
        Duration::from_millis(500),
    );
}

#[test]
#[ignore = "performance: run optimised, see the module documentation"]
fn performance_bridge_events_validate_at_far_above_the_sample_rate() {
    // The observer reports about four times a second; every report is parsed and checked.
    let bodies: Vec<Vec<u8>> = (1..=20_000u64)
        .map(|sequence| {
            serde_json::json!({
                "version": bridge::EVENT_VERSION,
                "token": "tok",
                "generation": 3,
                "videoId": "abcdefghijk",
                "sequence": sequence,
                "state": "playing",
                "currentTime": sequence as f64 / 4.0,
                "duration": 6000.0,
                "isAdvertisement": false,
                "volume": 0.7,
                "muted": false
            })
            .to_string()
            .into_bytes()
        })
        .collect();
    let elapsed = best_of(3, || {
        let mut last = 0;
        for body in &bodies {
            let event = bridge::parse_event(body).unwrap();
            assert!(bridge::rejection_reason(
                &event,
                Some("tok"),
                Some(3),
                Some("abcdefghijk"),
                last
            )
            .is_none());
            last = event.sequence;
        }
        last
    });
    report(
        "bridge: 20,000 events parsed and validated",
        elapsed,
        Duration::from_millis(500),
    );
}
