//! Shared motion tokens and reduced-motion-aware spring driver.
use nsh_core::prelude::*;

pub const DURATION_FAST: f32 = 120.;
pub const DURATION_NORMAL: f32 = 140.;

pub fn duration_fast() -> f32 {
    if nsh_core::element::reduce_motion() {
        0.
    } else {
        DURATION_FAST
    }
}

pub fn duration_normal() -> f32 {
    if nsh_core::element::reduce_motion() {
        0.
    } else {
        DURATION_NORMAL
    }
}

/// Smoothly glides an `AnimatedValue` to `target` with a critically-damped spring
/// on the GPU compositor thread, exiting cleanly once settled (0% idle CPU).
/// Honors the system's Reduce Motion preference by snapping immediately.
pub fn spring_to(val: AnimatedValue, token: Signal<u64>, current: Signal<f32>, target: f32) {
    spring_with(val, token, current, target, 22.0, 1.0, 0.2, 0.5);
}

/// Organic slightly-underdamped spring (zeta = 0.80) for Dynamic Island morphing
/// (`scale`, `translate_y`, `opacity`) with subtle Apple-style physical bounce.
/// Avoids window-scoped signals so closing an overlay window mid-animation
/// never panics on a disposed signal owner.
pub fn spring_bounce(val: AnimatedValue, start: f32, target: f32, epsilon: f32) {
    if nsh_core::element::reduce_motion() {
        val.set(target);
        return;
    }
    val.set(start);
    spawn(async move {
        let mut pos = start;
        let mut vel = 0.0_f32;
        let mut last = std::time::Instant::now();
        let omega = 26.0_f32;
        let zeta = 0.80_f32;
        let vel_eps = epsilon * 4.0;
        for _ in 0..180 {
            next_frame().await;
            let now = std::time::Instant::now();
            let dt = (now - last).as_secs_f32().clamp(0.001, 0.033);
            last = now;
            let disp = pos - target;
            let acc = -omega * omega * disp - 2.0 * zeta * omega * vel;
            vel += acc * dt;
            pos += vel * dt;
            if (pos - target).abs() < epsilon && vel.abs() < vel_eps {
                val.set(target);
                break;
            }
            val.set(pos);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn spring_with(
    val: AnimatedValue,
    token: Signal<u64>,
    current: Signal<f32>,
    target: f32,
    omega: f32,
    zeta: f32,
    pos_eps: f32,
    vel_eps: f32,
) {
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
        while token.get_untracked() == run {
            next_frame().await;
            if token.get_untracked() != run {
                break;
            }
            let now = std::time::Instant::now();
            let dt = (now - last).as_secs_f32().clamp(0.001, 0.033);
            last = now;
            let disp = pos - target;
            let acc = -omega * omega * disp - 2.0 * zeta * omega * vel;
            vel += acc * dt;
            pos += vel * dt;
            if (pos - target).abs() < pos_eps && vel.abs() < vel_eps {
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
