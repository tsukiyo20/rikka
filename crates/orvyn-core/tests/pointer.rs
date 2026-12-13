use orvyn_core::pointer::{Button, Receiver, Source};

fn left(down: bool) -> Button {
    Button { usage: 1, down }
}

#[test]
fn future_motion_cannot_overtake_a_click_or_drag() {
    let mut src = Source::new(9);
    let mut rx = Receiver::new(9);
    let before = src.sample(100, 20).unwrap();
    let press = src.button(left(true)).unwrap();
    src.sample(-7, 5).unwrap();
    let release = src.button(left(false)).unwrap();
    let after = src.sample(12, 9).unwrap();
    assert!(rx.offer(after));
    assert!(!rx.offer(before));
    assert_eq!(rx.drain(), None);
    assert_eq!(rx.boundary(release), None);
    let down = rx.boundary(press).unwrap();
    assert_eq!(down.step.unwrap().delta, (100, 20));
    assert_eq!(down.button, Some(left(true)));
    assert_eq!(rx.boundary(press), None);
    assert_eq!(rx.drain(), None);
    let up = rx.boundary(release).unwrap();
    assert_eq!(up.step.unwrap().delta, (-7, 5));
    assert_eq!(up.button, Some(left(false)));
    assert_eq!(rx.drain().unwrap().delta, (12, 9));
    assert_eq!(rx.drain(), None);
}

#[test]
fn stale_epoch_and_late_idle_snapshot_do_not_rewind() {
    let mut src = Source::new(1);
    let mut rx = Receiver::new(1);
    let mut old = Source::default();
    assert!(!rx.offer(old.sample(2, 3).unwrap()));
    assert_eq!(rx.boundary(old.button(left(true)).unwrap()), None);
    src.sample(1, 1).unwrap();
    let idle = src.settle();
    rx.offer(src.sample(5, -8).unwrap());
    assert_eq!(rx.drain().unwrap().delta, (6, -7));
    assert_eq!(rx.boundary(idle), None);
    assert_eq!(
        rx.boundary(src.button(left(true)).unwrap()).unwrap().step,
        None
    );
}

#[test]
fn stalled_sink_consumes_only_one_update() {
    let mut src = Source::default();
    let mut rx = Receiver::default();
    for _ in 0..8000 {
        assert!(rx.offer(src.sample(1, -1).unwrap()));
    }
    assert_eq!(rx.drain().unwrap().delta, (8000, -8000));
    assert_eq!(rx.drain(), None);
    src.sample(-4, 1).unwrap();
    let tail = src.settle();
    assert_eq!(rx.boundary(tail).unwrap().step.unwrap().delta, (-4, 1));
    assert_eq!(rx.boundary(tail).unwrap().step, None);
}
