//! Topology rendering. Keep gesture signals alive across reactive redraws.
use super::os_label;
use crate::{
    i18n,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, dot, group},
};
use nsh_core::{element::ImageSrc, prelude::*};
use rikka_session::{Command, Device, DisplayInfo, Snapshot, State};

mod artwork;
mod drag;
mod geometry;
mod sizes;
use geometry::{compute_layout, visible_displays};
use rikka_core::topology::{self, CanvasTransform, Rect, Side};
const CANVAS_W: f32 = 552.0;

const CANVAS_PAD: f32 = 22.0;

#[derive(Clone, Copy)]
pub(super) struct CanvasState {
    canvas_width: Signal<f32>,
    preview: Signal<Option<Rect>>,
    drag_token: Signal<u64>,
}
impl CanvasState {
    pub(super) fn new() -> Self {
        Self {
            canvas_width: signal(CANVAS_W),
            preview: signal(None),
            drag_token: signal(0),
        }
    }
    pub(super) fn card(
        self,
        s: &Snapshot,
        trusted: &[&Device],
        lang: i18n::Lang,
        dispatch: Dispatcher,
        details: Signal<bool>,
        has_quick_bar: bool,
    ) -> View {
        let Self {
            canvas_width,
            preview,
            ..
        } = self;
        let t = i18n::strings(lang);
        let local_visible = visible_displays(&s.local_displays, t.ws_primary_display);
        let canvas_peers: Vec<&Device> = trusted
            .iter()
            .copied()
            .filter(|d| !d.hidden && (!s.hide_offline || matches!(d.state, State::Connected)))
            .collect();

        let reserve = if has_quick_bar { 316. } else { 242. };
        let height = (nsh_core::element::window().height.0 - reserve).max(196.);
        let (local_bounds, local_rects, placed_peers, tf) = compute_layout(
            &local_visible,
            &canvas_peers,
            &s.positions(),
            canvas_width.get(),
            height,
        );
        let mut seams = Vec::new();
        let mut reachable_tiles =
            geometry::paired_tiles(&local_visible, &local_rects, local_bounds);
        let mut canvas = view()
            .relative()
            .w_full()
            .on_layout(move |b: &Bounds<Points>| {
                let w = b.size.width.0;
                if w > 0. && (canvas_width.get_untracked() - w).abs() > 0.5 {
                    canvas_width.set(w);
                }
            })
            .h(px(height))
            .flex_none()
            .overflow_hidden();

        canvas = local_tiles(
            canvas,
            s,
            t,
            &local_visible,
            &local_rects,
            tf,
            (details, &dispatch),
        );
        for p in &placed_peers {
            let dev = p.device;
            let is_active = dev.controlling;
            let is_online = matches!(dev.state, State::Connected);
            let mut peer_group =
                drag::group(p, local_bounds, &placed_peers, tf, self, dispatch.clone());
            // Compare only with other computers, never with a sibling panel.
            let previous = reachable_tiles.len();
            let can_send = dev.sharing
                && !s.options.block_send.contains(&dev.id)
                && !s
                    .diagnostics
                    .get(&dev.id)
                    .is_some_and(|d| d.peer_blocks_input);
            let pairs = geometry::paired_tiles(&p.displays, &p.tiles, p.bounds);
            for ((disp, &rel), target) in p.displays.iter().zip(&p.tiles).zip(pairs) {
                let dx = rel.x as f32 * tf.scale;
                let dy = rel.y as f32 * tf.scale;
                let dw = (rel.width as f32 * tf.scale).max(24.0);
                let dh = (rel.height as f32 * tf.scale).max(18.0);
                if can_send && !disp.hidden {
                    reachable_tiles.push(target);
                    for &lr in &reachable_tiles[..previous] {
                        if let Some(seam) = topology::shared_seam(lr.visual, target.visual, 0)
                            && topology::shared_seam(lr.logical, target.logical, 0)
                                .is_some_and(|s| s.side == seam.side)
                        {
                            seams.push((lr.visual, seam));
                        }
                    }
                }
                let subtitle = if dev.displays.is_empty() {
                    dev.name.clone()
                } else {
                    disp.name.clone()
                };
                let wp = s
                    .peer_wallpapers
                    .get(&dev.id)
                    .and_then(|m| m.get(&disp.id))
                    .map(std::path::PathBuf::as_path)
                    .filter(|p| p.is_file());
                let ink = theme::ink();
                peer_group = peer_group.child(
                    screen(&dev.os, Some(is_online), is_active, wp)
                        .absolute()
                        .left(px(dx))
                        .top(px(dy))
                        .w(px(dw))
                        .h(px(dh))
                        .child(tile_content(
                            dw,
                            dh,
                            ink,
                            wp.is_some(),
                            tile_menu(
                                t,
                                disp,
                                &dev.os,
                                Some(is_online),
                                wp.is_some(),
                                details,
                                Some((
                                    dispatch.clone(),
                                    Command::SetPeerHidden(dev.id.clone(), true),
                                )),
                            ),
                            os_label(&dev.os).to_owned(),
                            subtitle,
                            if dev.displays.is_empty() {
                                String::new()
                            } else {
                                sizes::label(disp, &dev.os)
                            },
                        )),
                );
            }
            canvas = canvas.child(peer_group);
        }

        for (r, seam) in seams {
            let len = (seam.end - seam.start) as f32 * tf.scale;
            let (x, y, w, h) = match seam.side {
                Side::Left => (r.x, seam.start, 3., len),
                Side::Right => (r.right(), seam.start, 3., len),
                Side::Top => (seam.start, r.y, len, 3.),
                Side::Bottom => (seam.start, r.bottom(), len, 3.),
            };
            let (cx, cy, _, _) = tf.to_canvas(Rect::new(x, y, 1, 1));
            canvas = canvas.child(
                view()
                    .absolute()
                    .left(px(cx - if w == 3. { 1.5 } else { 0. }))
                    .top(px(cy - if h == 3. { 1.5 } else { 0. }))
                    .w(px(w))
                    .h(px(h))
                    .rounded(px(2.))
                    .bg(theme::seam_glow()),
            );
        }
        canvas = canvas.child(dynamic(move || {
            let Some(rect) = preview.get() else {
                return view();
            };
            let (x, y, w, h) = tf.to_canvas(rect);
            view()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .rounded(px(8.))
                .border_2()
                .border_color(theme::accent())
        }));
        canvas
    }
}
pub(super) fn toolbar(s: &Snapshot, t: &'static i18n::Strings, dispatch: Dispatcher) -> View {
    let hide_offline = s.hide_offline;
    let hide_offline_dispatch = dispatch.clone();
    let reset_dispatch = dispatch.clone();
    let toolbar = view()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(10.))
        .py(px(10.))
        .child(action(
            if hide_offline {
                t.ws_show_offline
            } else {
                t.ws_hide_offline
            },
            if hide_offline {
                Kind::Primary
            } else {
                Kind::Quiet
            },
            move || hide_offline_dispatch(Command::SetHideOffline(!hide_offline)),
        ))
        .child(action(t.ws_reset_layout, Kind::Quiet, move || {
            reset_dispatch(Command::ResetLayout)
        }));

    group().child(toolbar)
}
fn local_tiles(
    mut canvas: View,
    s: &Snapshot,
    t: &'static i18n::Strings,
    local_visible: &[DisplayInfo],
    local_rects: &[Rect],
    tf: CanvasTransform,
    (details, dispatch): (Signal<bool>, &Dispatcher),
) -> View {
    let title = os_label(&s.os).to_owned();

    for (disp, rect) in local_visible.iter().zip(local_rects.iter()) {
        let (cx, cy, cw, ch) = tf.to_canvas(*rect);
        let res = if s.local_displays.is_empty() {
            String::new()
        } else {
            sizes::label(disp, &s.os)
        };
        let wp = s
            .local_wallpapers
            .get(&disp.id)
            .map(std::path::PathBuf::as_path)
            .filter(|p| p.is_file());
        let ink = theme::ink();
        canvas = canvas.child(
            screen(&s.os, None, false, wp)
                .absolute()
                .left(px(cx))
                .top(px(cy))
                .w(px(cw))
                .h(px(ch))
                .child(tile_content(
                    cw,
                    ch,
                    ink,
                    wp.is_some(),
                    tile_menu(
                        t,
                        disp,
                        &s.os,
                        None,
                        wp.is_some(),
                        details,
                        (local_visible.len() > 1 && s.panel(&disp.id).is_none()).then(|| {
                            (
                                dispatch.clone(),
                                Command::SetDisplayHidden {
                                    peer_id: None,
                                    display_id: disp.id.clone(),
                                    hidden: true,
                                },
                            )
                        }),
                    ),
                    title.clone(),
                    disp.name.clone(),
                    res,
                )),
        );
    }

    canvas
}

fn tile_menu(
    t: &'static i18n::Strings,
    disp: &DisplayInfo,
    os: &str,
    online: Option<bool>,
    on_wallpaper: bool,
    details: Signal<bool>,
    hide: Option<(Dispatcher, Command)>,
) -> View {
    use nsh_core::element::desktop::MenuItem;
    let label = format!("{} · {}", disp.name, t.ws_details);
    let title = format!("{} · {}", disp.name, super::format_resolution(disp, os));
    let mut menu = vec![MenuItem::new(title).disabled(true)];
    if let Some((send, cmd)) = hide {
        let label = if online.is_some() {
            // This action operates on the entire computer, including its other panels.
            format!("{} · {}", t.ws_hide, t.nav_devices)
        } else {
            t.ws_hide_display.to_owned()
        };
        menu.push(MenuItem::new(label).on_select(move || send(cmd.clone())));
    }
    menu.push(MenuItem::new(t.ws_details).on_select(move || details.set(true)));
    if on_wallpaper {
        let mut pill = view()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .pl(px(9.))
            .pr(px(4.))
            .py(px(3.))
            .rounded(px(999.))
            .bg(rgba(0x1012_18a8))
            .border_1()
            .border_color(rgba(0xffff_ff2e))
            .shadow_sm();
        pill = if let Some(up) = online {
            pill.child(dot(up))
        } else {
            pill.child(
                text(if disp.primary {
                    t.ws_primary_display
                } else {
                    t.ws_secondary_display
                })
                .text_color(rgba(0xffff_ffee))
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(11.)),
            )
        };
        return pill.child(crate::ui::ghost_button(
            label,
            view()
                .w(px(22.))
                .h(px(22.))
                .rounded(px(11.))
                .items_center()
                .justify_center()
                .hover(|s| s.bg(rgba(0xffff_ff24)))
                .child(
                    svg(ImageSrc::svg_markup(crate::ui::MORE_HORIZONTAL))
                        .w(px(14.))
                        .h(px(14.))
                        .text_color(rgba(0xffff_fff2)),
                ),
            move || crate::ui::open_popup_menu(menu.clone()),
        ));
    }
    let mut row = view().flex_row().items_center().gap(px(8.));
    row = if let Some(up) = online {
        row.child(dot(up))
    } else {
        row.child(
            text(if disp.primary {
                t.ws_primary_display
            } else {
                t.ws_secondary_display
            })
            .text_color(theme::muted())
            .text_size(px(11.)),
        )
    };
    row.child(crate::ui::compact_icon_button(
        label,
        crate::ui::MORE_HORIZONTAL,
        move || crate::ui::open_popup_menu(menu.clone()),
    ))
}

fn screen(
    os: &str,
    online: Option<bool>,
    active: bool,
    wallpaper: Option<&std::path::Path>,
) -> View {
    let p = artwork::palette(os);
    let mut panel = view()
        .rounded(px(11.))
        .overflow_hidden()
        .bg_linear_to_br()
        .gradient_from(p.start)
        .gradient_to(p.end)
        .border_1()
        .border_color(p.border)
        .border_t_color(p.top_border)
        .shadow_sm();
    if let Some(wp) = wallpaper {
        let uri = wp.to_string_lossy().into_owned();
        panel = panel
            .child(
                view()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w_full()
                    .h_full()
                    .child(image(ImageSrc::from(uri)).w_full().h_full()),
            )
            // Light edge vignette keeps the wallpaper vibrant while framing the glass pills.
            .child(
                view()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w_full()
                    .h_full()
                    .bg_linear_to_b()
                    .gradient_from(rgba(0x0000_0014))
                    .gradient_to(rgba(0x0000_002e)),
            );
    } else {
        panel = panel.child(
            view()
                .absolute()
                .left(px(0.))
                .top(px(0.))
                .w_full()
                .h_full()
                .p(px(18.))
                .items_center()
                .justify_center()
                .child(
                    svg(ImageSrc::svg_markup(artwork::icon(os)))
                        .w_full()
                        .h_full()
                        .text_color(p.watermark),
                ),
        );
    }
    if online == Some(false) {
        panel = panel.opacity(0.55);
    }
    if active {
        panel = panel.border_2().border_color(theme::accent());
    }
    panel
}

fn tile_line(label: String, on_wallpaper: bool) -> impl IntoElement {
    let mut t = text(label).text_size(px(12.)).truncate();
    if on_wallpaper {
        t = t.text_color(rgba(0xffff_ffdc));
    } else {
        t = t.text_color(theme::muted());
    }
    t
}

#[allow(clippy::too_many_arguments)]
fn tile_content(
    width: f32,
    height: f32,
    ink: AdaptiveColor,
    on_wallpaper: bool,
    header: View,
    owner: String,
    model: String,
    measurement: String,
) -> View {
    let mut content = view()
        .flex_col()
        .w_full()
        .h_full()
        .p(px(if height < 60. { 3. } else { 7. }))
        .justify_center()
        .items_center();
    if height >= 100. && width >= 96. {
        content = content.child(header.absolute().top(px(10.)).right(px(12.)));
    }
    let mut lines = view()
        .max_w(px((width - 20.).max(1.)))
        .items_center()
        .flex_col()
        .gap(px(3.));
    if on_wallpaper {
        lines = lines
            .px(px(if width < 140. { 10. } else { 16. }))
            .py(px(if height < 90. { 5. } else { 10. }))
            .rounded(px(12.))
            .bg(rgba(0x1012_1894))
            .border_1()
            .border_color(rgba(0xffff_ff26))
            .shadow_sm();
    }
    if height >= 40. || measurement.is_empty() {
        let mut title = text(owner)
            .truncate()
            .text_size(px((width.min(height) / 6.5).clamp(13., 24.)))
            .font_weight(FontWeight::SEMIBOLD);
        if on_wallpaper {
            title = title.text_color(rgba(0xffff_ffff));
        } else {
            title = title.text_color(ink);
        }
        lines = lines.child(title);
    }
    if height >= 62. || measurement.is_empty() && height >= 40. {
        lines = lines.child(tile_line(model, on_wallpaper));
    }
    if !measurement.is_empty() {
        let label = if width < 126. {
            measurement
                .split(" · ")
                .next()
                .unwrap_or_default()
                .to_owned()
        } else {
            measurement
        };
        lines = lines.child(tile_line(label, on_wallpaper));
    }
    content.child(lines)
}
