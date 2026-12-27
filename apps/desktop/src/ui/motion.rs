//! Shared motion tokens and reduced-motion-aware spring driver.
use nsh_core::prelude::*;

pub const DURATION_FAST: f32 = 120.;
pub const DURATION_NORMAL: f32 = 140.;

/// Smoothly glides an `AnimatedValue` to `target` with a critically-damped spring
/// on the GPU compositor thread, exiting cleanly once settled (0% idle CPU).
/// Honors the system's Reduce Motion preference by snapping immediately.
pub fn spring_to(val: AnimatedValue, token: Signal<u64>, current: Signal<f32>, target: f32) {
    let run = token.get_untracked().wrapping_add(1);
    token.set(run);
    if nsh_core::element::reduce_motion() {
        current.set(target);
        val.set(target);
        return;
    }
    spawn(async move {
        let mut pos = current.get_untracked();
        let mut vel = 0.0_f32;
        let mut last = std::time::Instant::now();
        let omega = 22.0_f32;
        while token.get_untracked() == run {
            next_frame().await;
            if token.get_untracked() != run {
                break;
            }
            let now = std::time::Instant::now();
            let dt = (now - last).as_secs_f32().clamp(0.001, 0.033);
            last = now;
            let disp = pos - target;
            let acc = -omega * omega * disp - 2.0 * omega * vel;
            vel += acc * dt;
            pos += vel * dt;
            if (pos - target).abs() < 0.2 && vel.abs() < 0.5 {
                pos = target;
                current.set(pos);
                val.set(pos);
                break;
            }
            current.set(pos);
            val.set(pos);
        }
    });
}
