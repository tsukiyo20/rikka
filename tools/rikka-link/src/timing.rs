//! Compare the sender's Tokio timer with and without a QUIC connection.
use crate::wire::COUNT;
use std::time::{Duration, Instant};
use tokio::time::{Interval, MissedTickBehavior, interval};

const PERIOD: Duration = Duration::from_millis(4);

pub fn clock() -> Interval {
    let mut clock = interval(PERIOD);
    clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
    clock
}

fn report(label: &str, mut values: Vec<Duration>) {
    values.sort_unstable();
    let ms = |percent: usize| {
        let rank = (values.len() * percent).div_ceil(100);
        values[rank - 1].as_secs_f64() * 1000.
    };
    println!(
        "{label}_ms p50={:.3} p99={:.3} max={:.3}",
        ms(50),
        ms(99),
        ms(100)
    );
}

pub async fn baseline() {
    println!(
        "Timer only | {} | {} | target=250 Hz | ticks={COUNT}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let mut gaps = Vec::with_capacity(COUNT as usize - 1);
    let mut late = Vec::with_capacity(COUNT as usize - 1);
    let mut timer = clock();
    timer.tick().await;
    let start = Instant::now();
    let mut prev = start;
    for _ in 1..COUNT {
        let scheduled = timer.tick().await.into_std();
        let now = Instant::now();
        gaps.push(now - prev);
        late.push(now.saturating_duration_since(scheduled));
        prev = now;
    }
    println!(
        "timer_hz={:.1} gaps_over_8ms={}/{}",
        (COUNT - 1) as f64 / (prev - start).as_secs_f64(),
        gaps.iter().filter(|&&gap| gap > PERIOD * 2).count(),
        gaps.len()
    );
    report("timer_gap", gaps);
    report("wake_lateness", late);
}
