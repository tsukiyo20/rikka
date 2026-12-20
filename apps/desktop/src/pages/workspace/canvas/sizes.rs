//! Read-only comparison. Never use millimetres for hit testing or persisted offsets.
use super::{CANVAS_H, CANVAS_PAD, geometry::PlacedPeer, theme};
use nsh_core::prelude::*;
use rikka_session::DisplayInfo;

pub(super) struct Panel {
    label: String,
    owner: String,
    w: f32,
    h: f32,
    local: bool,
}

pub(super) fn panels(local: &[DisplayInfo], peers: &[PlacedPeer<'_>], name: &str) -> Vec<Panel> {
    let mut list = vec![];
    let mut add = |d: &DisplayInfo, owner: &str, local: bool, x: i32| {
        if let Some((w, h)) = d.oriented_mm() {
            list.push((
                x,
                Panel {
                    label: d.name.clone(),
                    owner: owner.into(),
                    w: w.into(),
                    h: h.into(),
                    local,
                },
            ));
        }
    };
    let origin = local.iter().map(|d| d.x).min().unwrap_or_default();
    for d in local {
        add(d, name, true, d.x - origin);
    }
    for peer in peers {
        let origin = peer.displays.iter().map(|d| d.x).min().unwrap_or_default();
        for d in &peer.displays {
            add(d, &peer.device.name, false, peer.origin.0 + d.x - origin);
        }
    }
    list.sort_by_key(|(x, _)| *x);
    list.into_iter().map(|(_, p)| p).collect()
}

pub(super) fn render(panels: &[Panel], width: Signal<f32>) -> View {
    let mut canvas = view()
        .relative()
        .w_full()
        .h(px(CANVAS_H))
        .rounded(px(10.))
        .bg(theme::pin_bg())
        .on_layout(move |b: &Bounds<Points>| {
            let w = b.size.width.0;
            if w > 0. && (width.get_untracked() - w).abs() > 0.5 {
                width.set(w);
            }
        });
    let total = panels.iter().map(|p| p.w).sum::<f32>();
    let tallest = panels.iter().map(|p| p.h).fold(1f32, f32::max);
    let available = (width.get() - 2. * CANVAS_PAD).max(1.);
    let gap = (available / (panels.len() as f32 * 4.)).min(10.);
    let gaps = gap * panels.len().saturating_sub(1) as f32;
    let scale = ((available - gaps) / total).min((CANVAS_H - 2. * CANVAS_PAD) / tallest);
    let mut x = (width.get() - total * scale - gaps) / 2.;
    for p in panels {
        let (w, h) = (p.w * scale, p.h * scale);
        let label = |s: String| {
            text(s)
                .text_size(px(11.))
                .text_color(theme::ink())
                .truncate()
        };
        canvas = canvas.child(
            view()
                .absolute()
                .left(px(x))
                .top(px((CANVAS_H - h) / 2.))
                .w(px(w))
                .h(px(h))
                .rounded(px(7.))
                .border_1()
                .border_color(theme::sidebar_divider())
                .bg(if p.local {
                    theme::accent_tint()
                } else {
                    theme::remote_tint()
                })
                .flex_col()
                .justify_center()
                .gap(px(4.))
                .p(px(6.))
                .overflow_hidden()
                .child(label(p.label.clone()))
                .child(label(format!(
                    "{:.1}″ · {}×{} mm",
                    p.w.hypot(p.h) / 25.4,
                    p.w,
                    p.h
                )))
                .child(label(p.owner.clone())),
        );
        x += w + gap;
    }
    canvas
}
