use orvyn_core::{InputState, Motion};

fn sample(seq: u64, x: i64) -> Motion {
    Motion {
        epoch: 0,
        seq,
        x,
        y: -x,
    }
}

#[test]
fn missing_samples_do_not_lose_net_displacement() {
    let mut state = InputState::default();
    assert_eq!(state.motion(sample(1, 5)), Some((5, -5)));
    assert_eq!(state.motion(sample(4, 22)), Some((17, -17)));
    assert_eq!(state.motion(sample(3, 16)), None);
    assert_eq!(state.motion(sample(4, 22)), None);
    assert_eq!(state.motion(sample(5, 20)), Some((-2, 2)));
}

#[test]
fn handoff_releases_keys_and_rejects_old_input() {
    let mut state = InputState::default();
    state.motion(sample(10, 60));
    assert!(state.key(0, 224, true));
    assert!(!state.key(0, 224, true));
    assert_eq!(state.advance(1).unwrap(), [224].into());
    assert!(!state.key(0, 224, true));
    assert_eq!(state.motion(sample(11, 70)), None);
    assert_eq!(
        state.motion(Motion {
            epoch: 1,
            ..sample(1, 2)
        }),
        Some((2, -2))
    );
    assert!(state.key(1, 225, true));
    assert_eq!(state.advance(1), None);
    assert!(state.key(1, 225, false));
    assert!(!state.key(1, 225, false));
}

#[test]
fn invalid_delta_does_not_commit_sequence() {
    let mut state = InputState::default();
    state.motion(sample(1, -1));
    assert_eq!(state.motion(sample(3, i64::MAX)), None);
    assert_eq!(state.motion(sample(2, 2)), Some((3, -3)));
}
