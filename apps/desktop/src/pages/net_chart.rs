//! On-demand per-device link quality & historical chart modal.
//! Mounted only while open so the Devices page never subscribes to 2-second RTT ticks.
use crate::{
    i18n,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, caption, choice_menu, dot, segmented},
};
use nsh_core::{
    element::{Accessible, ImageSrc, blocking},
    prelude::*,
};
use rikka_session::{Command, LinkSample, Snapshot, State, TelemetryRange};

#[derive(Clone, PartialEq, Eq)]
struct LiveLink {
    connected: bool,
    rtt_ms: Option<u32>,
    jitter_ms: u32,
    loss_permille: u32,
    effective_hz: u32,
    path: String,
}

fn stat_chip(label: &'static str, value: String) -> View {
    view()
        .flex_1()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(9.))
        .bg(theme::surface())
        .border_1()
        .border_color(theme::card_border())
        .flex_col()
        .gap(px(2.))
        .child(caption(label))
        .child(
            text(value)
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::ink()),
        )
}

fn render_chart_svg(samples: &[LinkSample]) -> (String, u32) {
    const W: f32 = 428.0;
    const H: f32 = 152.0;
    const PAD_L: f32 = 4.0;
    const PAD_R: f32 = 8.0;
    const PAD_T: f32 = 10.0;
    const PAD_B: f32 = 10.0;
    let plot_w = W - PAD_L - PAD_R;
    let plot_h = H - PAD_T - PAD_B;

    let max_val = samples
        .iter()
        .map(|s| s.max_rtt_ms.max(s.rtt_ms))
        .max()
        .unwrap_or(10)
        .max(10);
    // Round Y-axis ceiling to a clean tick.
    let y_max_u32 = if max_val <= 10 {
        10
    } else if max_val <= 20 {
        20
    } else if max_val <= 50 {
        50
    } else if max_val <= 100 {
        100
    } else {
        max_val.div_ceil(50) * 50
    };
    let y_max = y_max_u32 as f32;

    let mut out = String::with_capacity(4096);
    out.push_str(&format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}">"##
    ));
    out.push_str(
        r##"<defs><linearGradient id="rttFill" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#0A84FF" stop-opacity="0.28"/><stop offset="100%" stop-color="#0A84FF" stop-opacity="0.02"/></linearGradient></defs>"##,
    );

    // Three horizontal gridlines (top, mid, baseline); axis ticks are rendered
    // natively via NSH `text()` so `usvg` never attempts font lookup.
    for (idx, frac) in [0.0f32, 0.5, 1.0].into_iter().enumerate() {
        let y = PAD_T + plot_h * frac;
        let dash = if idx == 2 {
            ""
        } else {
            r#" stroke-dasharray="3 3""#
        };
        out.push_str(&format!(
            r##"<line x1="{PAD_L:.1}" y1="{y:.1}" x2="{:.1}" y2="{y:.1}" stroke="#8E8E93" stroke-opacity="0.28" stroke-width="1"{dash}/>"##,
            W - PAD_R
        ));
    }

    if samples.len() >= 2 {
        let denom = (samples.len() - 1) as f32;
        let mut line_pts = String::new();
        let mut area_pts = String::new();
        let base_y = PAD_T + plot_h;
        area_pts.push_str(&format!("{PAD_L:.1},{base_y:.1} "));

        let mut spikes = String::new();
        let mut losses = String::new();

        for (i, s) in samples.iter().enumerate() {
            let x = PAD_L + (i as f32 / denom) * plot_w;
            let y = PAD_T + plot_h * (1.0 - (s.rtt_ms as f32 / y_max).clamp(0.0, 1.0));
            line_pts.push_str(&format!("{x:.1},{y:.1} "));
            area_pts.push_str(&format!("{x:.1},{y:.1} "));

            if s.max_rtt_ms > s.rtt_ms.saturating_add(4) {
                let y_peak = PAD_T + plot_h * (1.0 - (s.max_rtt_ms as f32 / y_max).clamp(0.0, 1.0));
                spikes.push_str(&format!(
                    r##"<line x1="{x:.1}" y1="{y:.1}" x2="{x:.1}" y2="{y_peak:.1}" stroke="#FF9F0A" stroke-opacity="0.65" stroke-width="1.4"/><circle cx="{x:.1}" cy="{y_peak:.1}" r="2" fill="#FF9F0A"/>"##
                ));
            }
            if s.loss_permille > 0 {
                losses.push_str(&format!(
                    r##"<circle cx="{x:.1}" cy="{:.1}" r="2.4" fill="#FF453A"/>"##,
                    base_y - 3.0
                ));
            }
        }
        let end_x = W - PAD_R;
        area_pts.push_str(&format!("{end_x:.1},{base_y:.1}"));

        out.push_str(&format!(
            r##"<polygon points="{area_pts}" fill="url(#rttFill)"/>"##
        ));
        out.push_str(&format!(
            r##"<polyline points="{line_pts}" fill="none" stroke="#0A84FF" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>"##
        ));
        out.push_str(&spikes);
        out.push_str(&losses);
    } else if let Some(s) = samples.first() {
        let x = PAD_L + plot_w * 0.5;
        let y = PAD_T + plot_h * (1.0 - (s.rtt_ms as f32 / y_max).clamp(0.0, 1.0));
        out.push_str(&format!(
            r##"<circle cx="{x:.1}" cy="{y:.1}" r="3.5" fill="#0A84FF"/>"##
        ));
    }

    out.push_str("</svg>");
    (out, y_max_u32)
}

pub(super) fn modal(
    state: Signal<Snapshot>,
    peer_id: String,
    peer_name: String,
    t: &'static i18n::Strings,
    dispatch: Dispatcher,
    on_close: impl Fn() + Clone + 'static,
) -> AnyElement {
    let range = signal(TelemetryRange::Live5m);
    let history: Signal<Vec<LinkSample>> = signal(Vec::new());
    let refresh_rev = signal(0u64);

    let live_id = peer_id.clone();
    let live_key = computed(move || {
        state.with(|s| {
            let dev = s.devices.iter().find(|d| d.id == live_id);
            let diag = s.diagnostics.get(&live_id);
            LiveLink {
                connected: dev.is_some_and(|d| d.state == State::Connected),
                rtt_ms: dev.and_then(|d| d.rtt_ms),
                jitter_ms: dev.map_or(0, |d| d.jitter_ms),
                loss_permille: diag.map_or(0, |d| d.loss_permille),
                effective_hz: dev.map_or(0, |d| d.effective_hz),
                path: diag.map(|d| d.path.clone()).unwrap_or_default(),
            }
        })
    });

    let retention_key = computed(move || state.with(|s| s.options.telemetry_retention_days));

    // Fetch historical SQLite samples asynchronously whenever range changes (never blocks UI).
    let query_id = peer_id.clone();
    effect(move || {
        let selected = range.get();
        let _rev = refresh_rev.get();
        if selected == TelemetryRange::Live5m {
            return;
        }
        let id = query_id.clone();
        spawn(async move {
            let rows = blocking(move || rikka_session::query_link_history(&id, selected, 120))
                .await
                .unwrap_or_default();
            history.set(rows);
        });
    });

    let chart_peer_id = peer_id.clone();
    let clear_peer_id = peer_id;
    let retention_dispatch = dispatch.clone();
    let clear_dispatch = dispatch;
    let close_btn = on_close.clone();

    let title = format!("{peer_name} · {}", t.net_chart_title);
    nsh_base::dialog()
        .label(title.clone())
        .close_on_escape(true)
        .on_cancel(on_close)
        .child(
            view()
                .flex_1()
                .w_full()
                .h_full()
                .items_center()
                .justify_center()
                .bg(theme::scrim())
                .child(
                    view()
                        .w(px(520.))
                        .max_w(px(560.))
                        .rounded(px(14.))
                        .bg(theme::modal_bg())
                        .border_1()
                        .border_color(theme::card_border())
                        .shadow_lg()
                        .flex_col()
                        .gap(px(14.))
                        .p(px(20.))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(10.))
                                .child(
                                    text(title)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::ink())
                                        .text_size(px(14.5)),
                                )
                                .child(dynamic(move || {
                                    let current = retention_key.get();
                                    let send = retention_dispatch.clone();
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(caption(t.net_chart_retention))
                                        .child(choice_menu(
                                            t.net_chart_retention,
                                            [
                                                (t.net_chart_retain_live, 0u16),
                                                (t.net_chart_retain_1d, 1),
                                                (t.net_chart_retain_7d, 7),
                                                (t.net_chart_retain_30d, 30),
                                            ],
                                            current,
                                            move |days| {
                                                send(Command::SetTelemetryRetentionDays(days));
                                                refresh_rev.update(|r| *r = r.wrapping_add(1));
                                            },
                                        ))
                                })),
                        )
                        // Live KPI strip (only this subtree updates on 2s ticks)
                        .child(dynamic(move || {
                            let live = live_key.get();
                            let rtt_str = live
                                .rtt_ms
                                .map_or_else(|| "—".to_owned(), |ms| format!("{ms} ms"));
                            let jitter_str = if live.connected {
                                format!("±{} ms", live.jitter_ms)
                            } else {
                                "—".to_owned()
                            };
                            let loss_str = if live.connected {
                                format!("{:.1}%", live.loss_permille as f32 / 10.0)
                            } else {
                                "—".to_owned()
                            };
                            let hz_str = if live.connected && live.effective_hz > 0 {
                                format!("{} Hz", live.effective_hz)
                            } else {
                                "—".to_owned()
                            };
                            let mut box_v = view().flex_col().gap(px(8.)).child(
                                view()
                                    .flex_row()
                                    .gap(px(8.))
                                    .child(stat_chip(t.net_chart_rtt, rtt_str))
                                    .child(stat_chip(t.net_chart_jitter, jitter_str))
                                    .child(stat_chip(t.loss, loss_str))
                                    .child(stat_chip(t.net_chart_rate, hz_str)),
                            );
                            if live.connected && !live.path.is_empty() {
                                box_v = box_v.child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(dot(true))
                                        .child(caption(live.path)),
                                );
                            }
                            box_v
                        }))
                        // Time range selector
                        .child(dynamic(move || {
                            let current = range.get();
                            segmented(
                                &[
                                    (t.net_chart_range_5m, TelemetryRange::Live5m),
                                    (t.net_chart_range_1h, TelemetryRange::Hour1),
                                    (t.net_chart_range_24h, TelemetryRange::Day1),
                                    (t.net_chart_range_7d, TelemetryRange::Day7),
                                    (t.net_chart_range_30d, TelemetryRange::Day30),
                                ],
                                current,
                                move |next| range.set(next),
                            )
                        }))
                        // Chart surface
                        .child(dynamic(move || {
                            let selected = range.get();
                            let samples = if selected == TelemetryRange::Live5m {
                                // Subscribe to live_key so the 5m ring buffer redraws every 2s.
                                let _ = live_key.get();
                                let _ = refresh_rev.get();
                                rikka_session::live_link_samples(&chart_peer_id)
                            } else {
                                history.get()
                            };
                            if samples.is_empty() {
                                return view()
                                    .h(px(164.))
                                    .rounded(px(10.))
                                    .bg(theme::surface())
                                    .border_1()
                                    .border_color(theme::card_border())
                                    .items_center()
                                    .justify_center()
                                    .child(caption(t.net_chart_empty));
                            }
                            let min_rtt = samples.iter().map(|s| s.rtt_ms).min().unwrap_or(0);
                            let avg_rtt = (samples.iter().map(|s| u64::from(s.rtt_ms)).sum::<u64>()
                                / samples.len() as u64)
                                as u32;
                            let peak_rtt = samples
                                .iter()
                                .map(|s| s.max_rtt_ms.max(s.rtt_ms))
                                .max()
                                .unwrap_or(0);
                            let max_loss =
                                samples.iter().map(|s| s.loss_permille).max().unwrap_or(0);
                            let (markup, y_max) = render_chart_svg(&samples);
                            let axis_tick = |value: u32| {
                                text(value.to_string())
                                    .text_size(px(10.))
                                    .text_color(theme::muted())
                            };
                            view()
                                .flex_col()
                                .gap(px(8.))
                                .child(
                                    view()
                                        .p(px(8.))
                                        .rounded(px(10.))
                                        .bg(theme::surface())
                                        .border_1()
                                        .border_color(theme::card_border())
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            view()
                                                .w(px(26.))
                                                .h(px(144.))
                                                .py(px(2.))
                                                .flex_col()
                                                .items_end()
                                                .justify_between()
                                                .child(axis_tick(y_max))
                                                .child(axis_tick(y_max / 2))
                                                .child(axis_tick(0)),
                                        )
                                        .child(
                                            svg(ImageSrc::svg_markup(&markup))
                                                .w(px(428.))
                                                .h(px(152.)),
                                        ),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .child(caption(format!(
                                            "{} {min_rtt} ms · {} {avg_rtt} ms · {} {peak_rtt} ms",
                                            t.net_chart_min, t.net_chart_avg, t.net_chart_peak
                                        )))
                                        .child(caption(format!(
                                            "{} {:.1}%",
                                            t.loss,
                                            max_loss as f32 / 10.0
                                        ))),
                                )
                        }))
                        // Footer actions
                        .child(
                            view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(action(t.net_chart_clear, Kind::Quiet, move || {
                                    clear_dispatch(Command::ClearTelemetryHistory(Some(
                                        clear_peer_id.clone(),
                                    )));
                                    history.set(Vec::new());
                                    refresh_rev.update(|r| *r = r.wrapping_add(1));
                                }))
                                .child(action(t.net_chart_close, Kind::Primary, close_btn)),
                        ),
                ),
        )
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_svg_renders_polyline_and_spike_markers() {
        let samples = vec![
            LinkSample {
                ts: 1000,
                rtt_ms: 3,
                max_rtt_ms: 3,
                jitter_ms: 1,
                loss_permille: 0,
                effective_hz: 1000,
            },
            LinkSample {
                ts: 1030,
                rtt_ms: 8,
                max_rtt_ms: 25,
                jitter_ms: 4,
                loss_permille: 12,
                effective_hz: 500,
            },
        ];
        let (svg_str, y_max) = render_chart_svg(&samples);
        assert_eq!(y_max, 50);
        assert!(svg_str.contains("<polyline"));
        assert!(svg_str.contains("#FF9F0A")); // peak RTT spike marker
        assert!(svg_str.contains("#FF453A")); // packet loss dot
        assert!(!svg_str.contains("<text"));
    }
}
