use super::super::ShellState;
use goosic_protocol::{Owner, PlaybackState};

fn sample(generation: u64, sequence: u64) -> PlaybackState {
    PlaybackState {
        account_id: None,
        owner: Owner::OfficialWebView,
        generation,
        sample_sequence: sequence,
    }
}

#[test]
fn playback_accepts_advancing_acknowledgements_and_new_generations() {
    let mut state = ShellState::default();
    let first = sample(2, 5);
    assert_eq!(state.report_playback(first.clone()), Ok(true));
    assert_eq!(state.player, Some(first));
    let next = sample(2, 6);
    assert_eq!(state.report_playback(next.clone()), Ok(true));
    assert_eq!(state.player, Some(next));
    let new_generation = sample(3, 1);
    assert_eq!(state.report_playback(new_generation.clone()), Ok(true));
    assert_eq!(state.player, Some(new_generation));
}

#[test]
fn invalid_or_stale_playback_does_not_change_player() {
    let mut state = ShellState::default();
    let accepted = sample(2, 5);
    assert_eq!(state.report_playback(accepted.clone()), Ok(true));
    let mut wrong_account = sample(2, 6);
    wrong_account.account_id = Some("other-account".into());
    let mut wrong_owner = sample(2, 6);
    wrong_owner.owner = Owner::None;
    for rejected in [
        sample(2, 5),
        sample(2, 4),
        sample(1, 99),
        sample(3, 0),
        wrong_account,
        wrong_owner,
    ] {
        assert_eq!(state.report_playback(rejected), Ok(false));
        assert_eq!(state.player, Some(accepted.clone()));
    }
}
