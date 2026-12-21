use super::super::ShellState;
use goosic_shell_support::queue_engine::{Command, Effect, Outcome, QueueEngine};

fn check(actual: Outcome, expected: Outcome) {
    assert_eq!(actual.snapshot, expected.snapshot);
    assert_eq!(actual.effects, expected.effects);
    assert_eq!(actual.added, expected.added);
    assert!(!actual.effects.iter().any(|effect| matches!(
        effect,
        Effect::Play { .. } | Effect::SeekToStart | Effect::StopForSleep
    )));
}

#[test]
fn queue_preferences_follow_shared_engine_without_playback_effects() {
    let mut shell = ShellState::default();
    let mut engine = QueueEngine::new();
    check(
        shell.toggle_shuffle(),
        engine.handle(Command::ToggleShuffle),
    );
    check(
        shell.toggle_shuffle(),
        engine.handle(Command::ToggleShuffle),
    );
    for _ in 0..3 {
        check(shell.cycle_repeat(), engine.handle(Command::CycleRepeat));
    }
    for enabled in [true, true, false] {
        check(
            shell.set_sleep_at_end_of_song(enabled),
            engine.handle(Command::SetSleepAtEnd { enabled }),
        );
    }
}
