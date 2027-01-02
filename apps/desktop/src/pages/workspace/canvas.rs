//! Topology rendering. Keep gesture signals alive across reactive redraws.
use super::{os_label, quick, status, transfers};
use crate::{
    i18n,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, dot, group},
};
use nsh_core::element::Accessible;
use nsh_core::{element::ImageSrc, prelude::*};
use rikka_session::{Command, Device, DisplayInfo, Snapshot, State};

mod artwork;
mod drag;
mod geometry;
mod guides;
mod sizes;
use geometry::{compute_layout, visible_displays};
use rikka_core::topology::{self, CanvasTransform, Rect};
const CANVAS_W: f32 = 552.0;

const CANVAS_PAD: f32 = 22.0;

#[derive(Clone, Copy)]
pub(super) struct CanvasState {
    live: Signal<Snapshot>,

    canvas_width: Signal<f32>,
    preview: Signal<Option<(Rect, Rect)>>,
    drag_token: Signal<u64>,
}
impl CanvasState {
    pub(super) fn new(live: Signal<Snapshot>) -> Self {
        Self {
            live,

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

        let reserve = if has_quick_bar { 436. } else { 300. };
        let height = (nsh_core::element::window().height.0 - reserve).max(136.);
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
        let focus = status::focus(s);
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
            .overflow_hidden()
            .child(
                svg(ImageSrc::svg_markup(include_str!("canvas/grid.svg")))
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w(px(1280.))
                    .h(px(768.))
                    .text_color(theme::muted())
                    .opacity(0.34),
            );

        canvas = local_tiles(
            canvas,
            s,
            t,
            &local_visible,
            &local_rects,
            tf,
            (details, &dispatch),
        );
        let prefs = use_context::<crate::pages::sharing::Preferences>();
        for p in &placed_peers {
            let dev = p.device;
            let is_active = focus.is_some_and(|peer| peer.id == dev.id) && !s.receiving_input;
            let is_online = matches!(dev.state, State::Connected);
            let mut peer_group =
                drag::group(p, local_bounds, &placed_peers, tf, self, dispatch.clone());
            // Compare only with other computers, never with a sibling panel.
            let previous = reachable_tiles.len();
            let can_send = s.ready
                && !s.service_stopped
                && !matches!(s.share_state, rikka_session::ShareState::Unavailable(_))
                && quick::can_control(s, dev);
            let pairs = geometry::paired_tiles(&p.displays, &p.tiles, p.bounds);
            for ((disp, &rel), target) in p.displays.iter().zip(&p.tiles).zip(pairs) {
                let dx = rel.x as f32 * tf.scale;
                let dy = rel.y as f32 * tf.scale;
                let dw = (rel.width as f32 * tf.scale).max(24.0);
                let dh = (rel.height as f32 * tf.scale).max(18.0);
                if can_send && !disp.hidden {
                    reachable_tiles.push(target);
                    for lr in &reachable_tiles[..previous] {
                        if let Some(seam) = topology::shared_seam(lr.visual, target.visual, 0)
                            && topology::shared_seam(lr.logical, target.logical, 0)
                                .is_some_and(|s| s.side == seam.side)
                        {
                            seams.push((lr.visual, seam));
                        }
                    }
                }
                let wp = s
                    .peer_wallpapers
                    .get(&dev.id)
                    .and_then(|m| m.get(&disp.id))
                    .map(std::path::PathBuf::as_path)
                    .filter(|p| p.is_file());
                let id = dev.id.clone();
                let live = self.live;
                let keys = dispatch.clone();
                let key_id = id.clone();
                let target = id.clone();
                let label = if is_online && dev.displays.len() > 1 {
                    format!("{} · {}", dev.name, disp.name)
                } else if is_online {
                    dev.name.clone()
                } else {
                    format!("{} · {}", dev.name, quick::status(dev, t))
                };
                let mut content = screen(&dev.os, Some(is_online), is_active, wp)
                    .w(px(dw))
                    .h(px(dh))
                    .test_id(&format!("screen-{id}-{}", disp.id))
                    .focusable(true)
                    .role(nsh_core::AccessibilityRole::Button)
                    .label(label.clone())
                    .on_key_down(move |ev: &KeyEvent| {
                        if !ev.repeat
                            && ev.modifiers == Default::default()
                            && let Some(edge) = direction(&ev.key)
                        {
                            keys(Command::SetPeerEdge(key_id.clone(), edge))
                        }
                    })
                    .focus_visible(|v| v.border_2().border_color(theme::accent()))
                    .transition_colors()
                    .duration(if nsh_core::element::reduce_motion() {
                        0.
                    } else {
                        120.
                    })
                    .hover(|v| v.border_color(theme::accent()))
                    .child(peer_label(label, dw, dh, is_online, wp.is_some()));
                let hide = dispatch.clone();
                let context_id = id.clone();
                let context_send = dispatch.clone();
                content = content.on_context_menu(move |_: &nsh_core::ContextMenuEvent| {
                    use nsh_core::element::desktop::MenuItem;
                    let mut items = vec![];
                    let target = context_id.clone();
                    let send = context_send.clone();
                    if live.with_untracked(|s| transfers::available(s, &target)) {
                        items.push(MenuItem::new(t.file_pick).on_select(move || {
                            transfers::choose(live, target.clone(), send.clone())
                        }));
                    }
                    if let Some(prefs) = prefs {
                        let peer = context_id.clone();
                        items.push(
                            MenuItem::new(t.ws_preferences)
                                .on_select(move || prefs.peer(peer.clone())),
                        );
                    }
                    let hide = hide.clone();
                    let target = context_id.clone();
                    items.push(
                        MenuItem::new(t.ws_hide)
                            .on_select(move || hide(Command::SetPeerHidden(target.clone(), true))),
                    );
                    items.push(MenuItem::new(t.ws_details).on_select(move || details.set(true)));
                    crate::ui::open_popup_menu(items)
                });
                if is_online {
                    content = transfers::target(content, live, target, t, dispatch.clone());
                }
                let send = dispatch.clone();
                peer_group = peer_group.child(
                    view()
                        .absolute()
                        .left(px(dx))
                        .top(px(dy))
                        .w(px(dw))
                        .h(px(dh))
                        .child(crate::ui::peer_popover(content, move || {
                            quick::sheet(live, id.clone(), send.clone(), details, prefs)
                        })),
                );
            }
            let (x, y, w, h) = tf.to_canvas(p.bounds.visual);
            let room = y + h + 10. <= height
                && !placed_peers
                    .iter()
                    .filter(|other| other.device.id != dev.id)
                    .map(|other| other.bounds.visual)
                    .chain([local_bounds.visual])
                    .any(|rect| {
                        let (l, t, width, height) = tf.to_canvas(rect);
                        l < x + w && l + width > x && t < y + h + 10. && t + height > y + h
                    });
            if room && w >= 64. {
                peer_group =
                    peer_group.child(transfers::indicator(self.live, dev.id.clone(), w, h));
            }
            canvas = canvas.child(peer_group);
        }

        let anchors: Vec<_> = std::iter::once(local_bounds.visual)
            .chain(placed_peers.iter().map(|p| p.bounds.visual))
            .collect();
        canvas = canvas.child(dynamic(move || {
            if let Some((start, r)) = preview.get() {
                return guides::landing(r, start, &anchors, tf);
            }
            let mut layer = view()
                .absolute()
                .left(px(0.))
                .top(px(0.))
                .w_full()
                .h_full()
                .pointer_events(nsh_core::PointerEvents::None);
            for &(r, seam) in &seams {
                layer = layer.child(guides::seam_view(r, seam, tf).test_id("crossing-seam"));
            }
            layer
        }));
        canvas
    }
}
pub(super) fn shortcuts(s: &Snapshot, t: &'static i18n::Strings, dispatch: Dispatcher) -> View {
    let mut row = view().flex_row().items_center().gap(px(6.));
    let locked = s.options.cursor_locked;
    if !s.options.all_paused
        && (locked
            || (s.ready
                && !s.service_stopped
                && s.share_enabled
                && s.devices
                    .iter()
                    .any(|d| d.trusted && d.state == State::Connected)))
    {
        let send = dispatch.clone();
        let label = t.ws_pin_cursor[usize::from(locked)];
        row = row.child(crate::ui::ghost_button(
            label,
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .rounded(px(8.))
                .px(px(9.))
                .h(px(30.))
                .bg(if locked {
                    theme::accent_tint()
                } else {
                    theme::surface()
                })
                .hover(|v| v.bg(theme::quiet_hover_bg()))
                .child(crate::ui::glyph(
                    crate::ui::LOCK,
                    14.,
                    if locked {
                        theme::accent()
                    } else {
                        theme::muted()
                    },
                ))
                .child(text(label).text_size(px(12.)).text_color(if locked {
                    theme::accent()
                } else {
                    theme::ink()
                })),
            move || send(Command::SetCursorLock(!locked)),
        ));
    }
    if let Some(token) = s.layout_undo {
        row = row.child(action(t.ws_undo, Kind::Quiet, move || {
            dispatch(Command::UndoLayout(token))
        }));
    }
    row
}
pub(super) fn toolbar(s: &Snapshot, t: &'static i18n::Strings, dispatch: Dispatcher) -> View {
    let hide_offline = s.hide_offline;
    let hide_offline_dispatch = dispatch.clone();
    let reset_dispatch = dispatch.clone();
    let mut toolbar = view().flex_row().items_center().justify_end().gap(px(10.));
    if let Some(token) = s.layout_undo {
        let restore = dispatch.clone();
        toolbar = toolbar.child(action(t.ws_undo, Kind::Quiet, move || {
            restore(Command::UndoLayout(token))
        }));
    }
    let toolbar = toolbar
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
            screen(
                &s.os,
                None,
                s.receiving_input && status::focus(s).is_some(),
                wp,
            )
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
                    wp.is_some().then_some(cw),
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

fn glass_badge(v: View) -> View {
    let mut material = nsh_core::MacOsBackdrop::default();
    material.material = nsh_core::MacOsBackdropMaterial::HudWindow;
    v.macos_backdrop(material)
        .bg(theme::tile_badge())
        .border_1()
        .border_color(theme::tile_badge_border())
        .shadow_sm()
}

fn tile_menu(
    t: &'static i18n::Strings,
    disp: &DisplayInfo,
    os: &str,
    wallpaper_width: Option<f32>,
    details: Signal<bool>,
    hide: Option<(Dispatcher, Command)>,
) -> View {
    use nsh_core::element::desktop::MenuItem;
    let label = format!("{} · {}", disp.name, t.ws_details);
    let title = format!(
        "{} · {}{}",
        disp.name,
        super::format_resolution(disp, os),
        super::dimensions(disp)
    );
    let mut menu = vec![MenuItem::new(title).disabled(true)];
    if let Some((send, cmd)) = hide {
        let label = t.ws_hide_display;
        menu.push(MenuItem::new(label).on_select(move || send(cmd.clone())));
    }
    menu.push(MenuItem::new(t.ws_details).on_select(move || details.set(true)));
    if let Some(width) = wallpaper_width {
        use crate::ui::{DEVICES, MORE_HORIZONTAL, ghost_button, glyph};
        let mut row = view().w_full().flex_row().items_center().justify_between();
        if width >= 128. {
            let role = if disp.primary {
                t.ws_primary_display
            } else {
                t.ws_secondary_display
            };
            let title = if width >= 196. {
                format!("{} · {role}", os_label(os))
            } else {
                role.to_owned()
            };
            row = row.child(
                glass_badge(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .max_w(px(width - 56.))
                        .px(px(9.))
                        .h(px(30.))
                        .rounded(px(15.)),
                )
                .child(glyph(DEVICES, 14., theme::tile_ink()))
                .child(
                    text(title)
                        .truncate()
                        .text_color(theme::tile_ink())
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(12.)),
                ),
            );
        } else {
            row = row.justify_end();
        }
        return row.child(ghost_button(
            label,
            glass_badge(view().p(px(6.)).rounded(px(15.)))
                .hover(|s| s.border_color(theme::tile_badge_border_hover()))
                .child(glyph(MORE_HORIZONTAL, 16., theme::tile_ink())),
            move || crate::ui::open_popup_menu(menu.clone()),
        ));
    }
    let row = view().flex_row().items_center().gap(px(8.)).child(
        text(if disp.primary {
            t.ws_primary_display
        } else {
            t.ws_secondary_display
        })
        .text_color(theme::muted())
        .text_size(px(12.)),
    );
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
                    .gradient_from(theme::tile_vignette_top())
                    .gradient_to(theme::tile_vignette_bottom()),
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
        t = t.text_color(theme::tile_sub_ink());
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
    if on_wallpaper && width >= 64. && height >= 48. {
        return view()
            .w_full()
            .h_full()
            .flex_col()
            .justify_end()
            .items_start()
            .p(px(8.))
            .child(header);
    }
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
            .bg(theme::tile_glass_card())
            .border_1()
            .border_color(theme::tile_glass_border())
            .shadow_sm();
    }
    if height >= 40. || measurement.is_empty() {
        let mut title = text(owner)
            .truncate()
            .text_size(px((width.min(height) / 6.5).clamp(13., 24.)))
            .font_weight(FontWeight::SEMIBOLD);
        if on_wallpaper {
            title = title.text_color(theme::tile_ink());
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

fn compact_label(label: String, capacity: usize) -> String {
    if label.chars().count() <= capacity {
        return label;
    }
    let prefix = label
        .chars()
        .take(capacity.saturating_sub(5))
        .collect::<String>();
    let suffix = label.chars().rev().take(4).collect::<Vec<_>>();
    format!("{prefix}…{}", suffix.into_iter().rev().collect::<String>())
}

#[test]
fn small_tiles_keep_distinguishing_suffixes() {
    assert_eq!(compact_label("Studio 2".into(), 9), "Studio 2");
    assert_eq!(
        compact_label("Studio upstairs #3".into(), 11),
        "Studio…s #3"
    );
}
fn peer_label(label: String, w: f32, h: f32, online: bool, wp: bool) -> View {
    if !online && w >= 116. && h >= 60. {
        return view()
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .bg(theme::tile_badge())
            .child(
                view().max_w(px(w - 16.)).child(
                    text(label)
                        .text_color(theme::tile_ink())
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(13.)),
                ),
            );
    }
    let mut row = view()
        .absolute()
        .bottom(px(7.))
        .left(px(7.))
        .right(px(7.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(4.));
    let more = w > 158.;
    let mut name = view()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .max_w(px((w - if more { 48. } else { 14. }).max(40.)))
        .px(px(9.))
        .py(px(5.))
        .rounded(px(16.));
    if wp {
        name = glass_badge(name);
    }
    let fg = if wp { theme::tile_ink() } else { theme::ink() };
    if h > 40. && w > 62. {
        row = row.child(
            name.child(dot(online)).child(
                text(compact_label(
                    label,
                    ((w - if more { 84. } else { 50. }) / 7.).max(6.) as usize,
                ))
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(12.))
                .text_color(fg)
                .font_weight(FontWeight::MEDIUM),
            ),
        );
        if more {
            row = row.child(glass_badge(view().p(px(6.)).rounded(px(15.))).child(
                crate::ui::glyph(crate::ui::MORE_HORIZONTAL, 16., theme::tile_ink()),
            ));
        }
    } else {
        row = row.child(dot(online))
    }
    row
}

fn direction(key: &str) -> Option<rikka_session::Edge> {
    use rikka_session::Edge::*;
    match key {
        "ArrowLeft" => Some(Left),
        "ArrowRight" => Some(Right),
        "ArrowUp" => Some(Top),
        "ArrowDown" => Some(Bottom),
        _ => None,
    }
}
#[test]
fn only_arrow_keys_rearrange_screens() {
    use rikka_session::Edge::*;
    for (key, edge) in [
        ("ArrowLeft", Left),
        ("ArrowRight", Right),
        ("ArrowUp", Top),
        ("ArrowDown", Bottom),
    ] {
        assert_eq!(direction(key), Some(edge));
    }
    for key in ["Escape", " ", "Enter", "Tab"] {
        assert_eq!(direction(key), None);
    }
}
