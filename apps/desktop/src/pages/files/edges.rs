//! A short-lived native drop target. The OS owns the source drag and
//! can expose local URLs on enter. The remote HUD never accepts input.
use super::*;
use nsh_core::{
    desktop::{
        WindowFrame,
        window::{WindowAttributes, WindowKind, WindowPointerEvents, WindowPosition},
    },
    element::desktop,
};
use rikka_core::topology::Rect;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, PartialEq)]
struct TargetKey {
    id: String,
    generation: u64,
    has_zone: bool,
    ready: Option<u64>,
}

#[derive(Clone, PartialEq)]
struct Target {
    id: String,
    name: String,
    generation: u64,
    zone: Option<Rect>,
    ready: Option<u64>,
    dest: Dest,
}

impl Target {
    fn key(&self) -> TargetKey {
        TargetKey {
            id: self.id.clone(),
            generation: self.generation,
            has_zone: self.zone.is_some(),
            ready: self.ready,
        }
    }
}

pub fn install_edges(state: Signal<Snapshot>, dispatch: Dispatcher) {
    install_card(state);
    let started = std::cell::Cell::new(0);
    effect(move || {
        let launch = state.with(|s| {
            s.transfers
                .values()
                .filter_map(|f| {
                    let (ticket, paths) = f.flight.as_ref()?;
                    (f.number > started.get()).then(|| (f.number, ticket.clone(), paths.clone()))
                })
                .collect::<Vec<_>>()
        });
        for (number, ticket, paths) in launch {
            started.set(number);
            native_drag::track(ticket, paths);
        }
    });
    let current = RefCell::new(None::<(TargetKey, desktop::WindowRef)>);
    let shown = std::cell::Cell::new(0);
    let hud_follow_gen = Rc::new(Cell::new(0_u64));
    effect(move || {
        let next = state.with(|s| {
            s.devices.iter().find_map(|d| {
                let info = s.diagnostics.get(&d.id)?;
                let ready = s
                    .transfers
                    .get(&d.id)
                    .filter(|f| {
                        f.incoming_copy && f.phase == Phase::Copied && f.number > shown.get()
                    })
                    .map(|f| f.number);
                let edge_enabled = info.direct_files || (s.options.edge_drag_drop && info.files);
                let dest = match s.options.drop_destinations.get(&d.id).cloned() {
                    Some(Dest::Continuous) if !info.continuous => Dest::Application,
                    Some(other) => other,
                    None if s.options.edge_drag_drop && info.continuous => Dest::Continuous,
                    None => Dest::Downloads,
                };
                // `f.native_drop` is only set when a transfer reaches `Phase::Done`,
                // so keep the cursor-following progress HUD open throughout the
                // active receiving phases whenever continuous drag is configured
                // and no native OS drag flight has started yet.
                let receiving_drag = dest == Dest::Continuous
                    && s.transfers.get(&d.id).is_some_and(|f| {
                        !f.incoming_copy
                            && f.flight.is_none()
                            && matches!(
                                f.phase,
                                Phase::Receiving | Phase::Preparing | Phase::Verifying
                            )
                    });
                ((edge_enabled
                    && (info.drop_zone.is_some() || info.drop_preview || receiving_drag))
                    || (info.direct_files && ready.is_some()))
                .then(|| Target {
                    dest,
                    ready: if info.drop_zone.is_none() && !info.drop_preview && !receiving_drag {
                        ready
                    } else {
                        None
                    },
                    id: d.id.clone(),
                    name: d.name.clone(),
                    generation: info.generation,
                    zone: info.drop_zone,
                })
            })
        });
        // Compare by stable session key (NOT pixel-level `zone` coordinates):
        // recreating the overlay window on every cursor move destroys the OS
        // IDropTarget / NSDraggingDestination before DragEnter can fire.
        let next_key = next.as_ref().map(Target::key);
        if current.borrow().as_ref().map(|v| &v.0) == next_key.as_ref() {
            return;
        }
        let follow_gen = hud_follow_gen.get().wrapping_add(1);
        hud_follow_gen.set(follow_gen);
        if let Some((_, old)) = current.borrow_mut().take() {
            old.close();
        }
        let Some(target) = next else {
            return;
        };
        let mut attrs = WindowAttributes::default();
        attrs.close_on_blur = Some(false);
        attrs.activate = Some(false);
        attrs.transparent = Some(true);
        attrs.shadow = Some(false);
        let mut window = desktop::window().kind(WindowKind::Popup);
        let (language, screen) = state.with(|s| {
            let screen = target.zone.and_then(|z| {
                s.local_displays
                    .iter()
                    .find(|d| {
                        !d.hidden
                            && d.x <= z.x
                            && d.y <= z.y
                            && d.x + d.width >= z.right()
                            && d.y + d.height >= z.bottom()
                    })
                    .cloned()
            });
            (s.language, screen)
        });
        let t = crate::i18n::strings(crate::i18n::current(language));
        if let Some(z) = target.zone {
            let Some(screen) = screen else {
                return;
            };
            let Some(display) = desktop::displays()
                .into_iter()
                .find(|d| format!("{:?}", d.id) == screen.id)
            else {
                return;
            };
            let bounds = display.bounds;
            let sx = bounds.size.width.0 / screen.width as f32;
            let sy = bounds.size.height.0 / screen.height as f32;
            // Span the full shared display edge so diagonal drags toward any
            // point on the edge always hit the invisible native drop target on
            // the first attempt instead of missing a small cursor-centered patch.
            let (w_px, h_px) = if z.height >= z.width {
                ((z.width as f32 * sx).max(48.0), bounds.size.height.0)
            } else {
                (bounds.size.width.0, (z.height as f32 * sy).max(48.0))
            };
            let (raw_x, raw_y) = if z.height >= z.width {
                (
                    bounds.origin.x.0 + (z.x - screen.x) as f32 * sx,
                    bounds.origin.y.0,
                )
            } else {
                (
                    bounds.origin.x.0,
                    bounds.origin.y.0 + (z.y - screen.y) as f32 * sy,
                )
            };
            let x = raw_x.clamp(
                bounds.origin.x.0,
                bounds.origin.x.0 + bounds.size.width.0 - w_px,
            );
            let y = raw_y.clamp(
                bounds.origin.y.0,
                bounds.origin.y.0 + bounds.size.height.0 - h_px,
            );
            attrs.pointer_events = Some(WindowPointerEvents::Auto);
            window = window
                .default_size(nsh_core::prelude::size(px(w_px), px(h_px)))
                .default_position(WindowPosition::At(point(px(x), px(y))));
        } else {
            // Keep default `Auto` pointer events because NSH `run_app` does not
            // grant `capabilities.windows.overlay` (which would reject
            // `WindowPointerEvents::None` and refuse to open the HUD). The pill
            // is positioned 24px away from the cursor with `activate = false`.
            attrs.pointer_events = Some(WindowPointerEvents::Auto);
            let hud_w = 300.0_f32;
            let hud_h = 84.0_f32;
            let pos = state
                .with_untracked(|s| cursor_hud_point(hud_w, hud_h, &s.local_displays))
                .map(|(x, y)| WindowPosition::At(point(px(x), px(y))))
                .unwrap_or(WindowPosition::Center);
            window = window
                .default_size(nsh_core::prelude::size(px(hud_w), px(hud_h)))
                .default_position(pos);
        }
        let send = dispatch.clone();
        let key = target.clone();
        let opened = desktop::open_window(window.attributes(attrs).content(move || {
            let body = view()
                .flex_1()
                .flex_col()
                .gap(px(4.))
                .items_center()
                .justify_center()
                .rounded(px(12.))
                .bg(theme::modal_bg())
                .border_1()
                .border_color(theme::accent())
                .child(
                    text(key.name.clone())
                        .truncate()
                        .text_size(px(13.))
                        .text_color(theme::ink())
                        .font_weight(FontWeight::SEMIBOLD),
                );
            if key.zone.is_none() {
                if key.ready.is_some() {
                    return body.child(caption(t.file_copied)).into_element();
                }
                if key.dest == Dest::Continuous {
                    let peer_id = key.id.clone();
                    let fallback_name = key.name.clone();
                    return view()
                        .flex_1()
                        .flex_col()
                        .justify_center()
                        .gap(px(6.))
                        .px(px(14.))
                        .py(px(10.))
                        .rounded(px(14.))
                        .bg(theme::modal_bg())
                        .border_1()
                        .border_color(theme::accent())
                        .child(dynamic(move || {
                            let transfer = state.with(|s| {
                                s.transfers
                                    .get(&peer_id)
                                    .map(|f| (f.name.clone(), f.phase, f.done, f.total, f.count))
                            });
                            let (title, detail, pct) = match transfer {
                                Some((
                                    name,
                                    Phase::Receiving | Phase::Preparing | Phase::Verifying,
                                    done,
                                    total,
                                    count,
                                )) => {
                                    let label = if name.is_empty() {
                                        fallback_name.clone()
                                    } else if count > 1 {
                                        format!("{name} · {count} {}", t.file_items)
                                    } else {
                                        name
                                    };
                                    if total > 0 {
                                        let ratio = (done as f64 / total as f64).clamp(0.0, 1.0);
                                        let pct_num = (ratio * 100.0).floor() as u32;
                                        (
                                            label,
                                            format!(
                                                "{} {pct_num}% · {} / {}",
                                                t.file_receiving,
                                                super::size(done),
                                                super::size(total)
                                            ),
                                            Some((ratio * 100.0) as f32),
                                        )
                                    } else {
                                        (label, t.file_hold.to_owned(), None)
                                    }
                                }
                                _ => (fallback_name.clone(), t.file_hold.to_owned(), None),
                            };
                            view()
                                .flex_col()
                                .gap(px(5.))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(crate::ui::glyph(
                                            crate::ui::FILES,
                                            16.,
                                            theme::accent(),
                                        ))
                                        .child(
                                            text(title)
                                                .flex_1()
                                                .truncate()
                                                .text_size(px(13.))
                                                .text_color(theme::ink())
                                                .font_weight(FontWeight::SEMIBOLD),
                                        ),
                                )
                                .child(caption(detail))
                                .child(
                                    nsh_base::progress()
                                        .value(pct.unwrap_or_default())
                                        .indeterminate(pct.is_none())
                                        .track_style(|s| {
                                            s.h(px(4.))
                                                .rounded_full()
                                                .overflow_hidden()
                                                .bg(theme::divider())
                                        })
                                        .indicator_style(|s| {
                                            s.h_full().rounded_full().bg(theme::accent())
                                        }),
                                )
                        }))
                        .into_element();
                }
                let name = match &key.dest {
                    Dest::Continuous => unreachable!(),
                    Dest::Desktop => t.file_desktop,
                    Dest::Downloads => t.file_downloads,
                    Dest::Application => t.file_app,
                    Dest::Folder(p) => p
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or(t.file_folder),
                };
                return body
                    .child(
                        text(format!("{} · {}", t.file_landing, name))
                            .truncate()
                            .text_size(px(12.))
                            .text_color(theme::muted()),
                    )
                    .into_element();
            }
            let id = key.id.clone();
            let enter_log_id = id.clone();
            let drop_log_id = id.clone();
            let n = key.generation;
            let tx = send.clone();
            let event = move |a| tx(Command::File(id.clone(), a));
            let enter = event.clone();
            let leave = event.clone();
            let file_hover = signal(false);
            let card_name = key.name.clone();
            let continuous = key.dest == Dest::Continuous;
            view()
                .flex_1()
                // 1/255 alpha is visually invisible while keeping Windows layered
                // DWM hit-testing active so OLE IDropTarget receives DragEnter.
                .bg(crate::theme::hit_test_clear())
                .on_file_drag_enter(move |ev: &FileDragEvent| {
                    if !ev.uris.is_empty() {
                        tracing::info!(
                            peer = %enter_log_id,
                            uris = ev.uris.len(),
                            "edge overlay received file drag enter"
                        );
                        file_hover.set(true);
                        enter(Act::Enter(n, ev.uris.clone()));
                    }
                })
                .on_file_drag_leave(move || {
                    file_hover.set(false);
                    leave(Act::Hover(n, false));
                })
                .on_file_drop(move |ev: &FileDropEvent| {
                    tracing::info!(
                        peer = %drop_log_id,
                        uris = ev.uris.len(),
                        "edge overlay received file drop"
                    );
                    file_hover.set(false);
                    event(Act::EdgeDrop(n, ev.uris.clone()));
                })
                .child(dynamic(move || {
                    if !file_hover.get() || continuous {
                        return view().flex_1();
                    }
                    view()
                        .flex_1()
                        .flex_col()
                        .gap(px(4.))
                        .items_center()
                        .justify_center()
                        .rounded(px(12.))
                        .bg(theme::modal_bg())
                        .border_1()
                        .border_color(theme::accent())
                        .child(
                            text(card_name.clone())
                                .truncate()
                                .text_size(px(13.))
                                .text_color(theme::ink())
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(caption(t.file_files))
                }))
                .into_element()
        }));
        if let Some(w) = opened {
            tracing::info!(
                peer = %target.id,
                has_zone = target.zone.is_some(),
                dest = ?target.dest,
                "opened edge file drop overlay"
            );
            if let Some(n) = target.ready {
                shown.set(n);
                let toast = w.clone();
                set_timeout(std::time::Duration::from_millis(1600), move || {
                    toast.close()
                });
            } else if target.zone.is_none() {
                // Follow the live cursor while cross-screen files are streaming
                // so the progress pill snaps to the entry edge immediately after
                // cursor handoff and tracks smoothly until native drag begins.
                start_cursor_hud_follow(w.clone(), state, hud_follow_gen.clone(), follow_gen);
            }
            current.replace(Some((target.key(), w)));
        }
    });
}

// A separate, interactive window keeps the edge preview click-through.
// Closing it doesn't dismiss the transfer or delete an app's backing files.
fn install_card(state: Signal<Snapshot>) {
    let shown = std::cell::Cell::new(0);
    let current = RefCell::new(None::<desktop::WindowRef>);
    effect(move || {
        let ready = state.with(|s| {
            let f = s
                .transfers
                .values()
                .find(|f| f.native_drop && f.phase == Phase::Done && !f.received.is_empty())?;
            Some((f.number, f.name.clone(), f.received.clone(), s.language))
        });
        let Some((number, file_name, paths, language)) = ready else {
            if let Some(old) = current.borrow_mut().take() {
                old.close();
            }
            return;
        };
        if number <= shown.get() {
            return;
        }
        if let Some(old) = current.borrow_mut().take() {
            old.close();
        }
        // If the user crossed back from a remote peer while still holding the
        // physical left mouse button, hand off immediately to the native OS drag
        // session on either macOS or Windows.
        let held = native_drag::is_left_button_held();
        tracing::info!(
            number,
            paths = paths.len(),
            lbutton_held = held,
            "received native_drop file"
        );
        if held {
            shown.set(number);
            native_drag::handoff(paths);
            return;
        }
        let t = crate::i18n::strings(crate::i18n::current(language));
        let name = format!("{file_name} · {} {}", paths.len(), t.file_items);
        let mut attrs = WindowAttributes::default();
        attrs.pointer_events = Some(WindowPointerEvents::Auto);
        attrs.close_on_blur = Some(false);
        attrs.activate = Some(false);
        attrs.transparent = Some(true);
        attrs.shadow = Some(false);
        let window = desktop::window()
            .kind(WindowKind::Popup)
            .default_size(nsh_core::prelude::size(px(320.), px(96.)))
            .default_position(WindowPosition::Center)
            .attributes(attrs)
            .content(move || {
                let handle = desktop::current_window();
                view()
                    .flex_1()
                    .flex_col()
                    .justify_center()
                    .gap(px(6.))
                    .px(px(12.))
                    .rounded(px(14.))
                    .bg(theme::modal_bg())
                    .border_1()
                    .border_color(theme::accent())
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                text(name.clone())
                                    .flex_1()
                                    .truncate()
                                    .text_color(theme::ink())
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(action(t.file_dismiss, Kind::Quiet, move || handle.close())),
                    )
                    .child(draggable_file_card(paths.clone(), CardTone::Adaptive, None))
            });
        if let Some(w) = desktop::open_window(window) {
            shown.set(number);
            current.replace(Some(w));
        }
    });
}

fn start_cursor_hud_follow(
    window: desktop::WindowRef,
    state: Signal<Snapshot>,
    gen_cell: Rc<Cell<u64>>,
    my_gen: u64,
) {
    fn tick(
        window: desktop::WindowRef,
        state: Signal<Snapshot>,
        gen_cell: Rc<Cell<u64>>,
        my_gen: u64,
    ) {
        if gen_cell.get() != my_gen {
            return;
        }
        if let Some((x, y)) =
            state.with_untracked(|s| cursor_hud_point(300.0, 84.0, &s.local_displays))
        {
            window.set_bounds(WindowFrame {
                x: Some(px(x)),
                y: Some(px(y)),
                ..Default::default()
            });
        }
        set_timeout(std::time::Duration::from_millis(32), move || {
            tick(window, state, gen_cell, my_gen);
        });
    }
    set_timeout(std::time::Duration::from_millis(24), move || {
        tick(window, state, gen_cell, my_gen);
    });
}

fn cursor_hud_point(
    hud_w: f32,
    hud_h: f32,
    local_displays: &[rikka_session::DisplayInfo],
) -> Option<(f32, f32)> {
    let displays = desktop::displays();
    #[cfg(target_os = "macos")]
    let cursor = {
        let _ = local_displays;
        let loc = objc2_app_kit::NSEvent::mouseLocation();
        let primary_h = displays
            .iter()
            .find(|d| d.bounds.origin.x.0.abs() < 1.0 && d.bounds.origin.y.0.abs() < 1.0)
            .or_else(|| displays.first())
            .map(|d| d.bounds.size.height.0)
            .unwrap_or(1080.0);
        Some((loc.x as f32, primary_h - loc.y as f32))
    };
    #[cfg(windows)]
    let cursor = {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut pt = POINT::default();
        // SAFETY: `GetCursorPos` writes the current screen cursor coordinates into `pt`.
        let ok = unsafe { GetCursorPos(&mut pt) }.is_ok();
        ok.then(|| {
            // Convert Windows physical desktop pixels into NSH logical DIP coordinates
            // so HiDPI monitors (e.g. 4K at 150%/200%) position the HUD beside the cursor.
            if let Some(screen) = local_displays.iter().find(|d| {
                !d.hidden
                    && pt.x >= d.x
                    && pt.x < d.x + d.width
                    && pt.y >= d.y
                    && pt.y < d.y + d.height
            }) && let Some(disp) = displays.iter().find(|d| format!("{:?}", d.id) == screen.id)
                && screen.width > 0
                && screen.height > 0
            {
                let sx = disp.bounds.size.width.0 / screen.width as f32;
                let sy = disp.bounds.size.height.0 / screen.height as f32;
                (
                    disp.bounds.origin.x.0 + (pt.x - screen.x) as f32 * sx,
                    disp.bounds.origin.y.0 + (pt.y - screen.y) as f32 * sy,
                )
            } else {
                (pt.x as f32, pt.y as f32)
            }
        })
    };
    #[cfg(not(any(target_os = "macos", windows)))]
    let cursor: Option<(f32, f32)> = {
        let _ = local_displays;
        None
    };

    let (cx, cy) = cursor?;
    let display = displays
        .iter()
        .find(|d| {
            let b = d.bounds;
            cx >= b.origin.x.0
                && cx <= b.origin.x.0 + b.size.width.0
                && cy >= b.origin.y.0
                && cy <= b.origin.y.0 + b.size.height.0
        })
        .or_else(|| displays.first())?;
    let b = display.bounds;
    let x = (cx + 22.0).clamp(
        b.origin.x.0 + 12.0,
        b.origin.x.0 + b.size.width.0 - hud_w - 12.0,
    );
    let y = (cy + 22.0).clamp(
        b.origin.y.0 + 12.0,
        b.origin.y.0 + b.size.height.0 - hud_h - 12.0,
    );
    Some((x, y))
}
