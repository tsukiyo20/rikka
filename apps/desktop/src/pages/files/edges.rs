//! A short-lived native drop target. The OS owns the source drag and
//! supplies URLs only on an actual drop. The remote HUD never accepts input.
use super::*;
use nsh_core::{
    desktop::window::{WindowAttributes, WindowKind, WindowPointerEvents, WindowPosition},
    element::desktop,
};
use orvyn_core::topology::Rect;
use std::cell::RefCell;

#[derive(Clone, PartialEq)]
struct Target {
    id: String,
    name: String,
    generation: u64,
    zone: Option<Rect>,
    ready: Option<u64>,
}

pub fn install_edges(state: Signal<Snapshot>, dispatch: Dispatcher) {
    let current = RefCell::new(None::<(Target, desktop::WindowRef)>);
    let shown = std::cell::Cell::new(0);
    effect(move || {
        let s = state.get();
        let next = s.devices.iter().find_map(|d| {
            let info = s.diagnostics.get(&d.id)?;
            let ready = s
                .transfers
                .get(&d.id)
                .filter(|f| f.incoming_copy && f.phase == Phase::Copied && f.number > shown.get())
                .map(|f| f.number);
            (info.direct_files
                && (info.drop_zone.is_some() || info.drop_preview || ready.is_some()))
            .then(|| Target {
                ready: if info.drop_zone.is_none() && !info.drop_preview {
                    ready
                } else {
                    None
                },
                id: d.id.clone(),
                name: d.name.clone(),
                generation: info.generation,
                zone: info.drop_zone,
            })
        });
        if current.borrow().as_ref().map(|v| &v.0) == next.as_ref() {
            return;
        }
        if let Some((_, old)) = current.borrow_mut().take() {
            old.close();
        }
        let Some(target) = next else {
            return;
        };
        let mut attrs = WindowAttributes::default();
        let mut window = desktop::window().kind(WindowKind::Overlay);
        let t = crate::i18n::strings(crate::i18n::current(s.language));
        if let Some(z) = target.zone {
            let Some(screen) = s.local_displays.iter().find(|d| {
                !d.hidden
                    && d.x <= z.x
                    && d.y <= z.y
                    && d.x + d.width >= z.right()
                    && d.y + d.height >= z.bottom()
            }) else {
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
            let x = bounds.origin.x.0 + (z.x - screen.x) as f32 * sx;
            let y = bounds.origin.y.0 + (z.y - screen.y) as f32 * sy;
            attrs.pointer_events = Some(WindowPointerEvents::Auto);
            window = window
                .default_size(nsh_core::prelude::size(
                    px(z.width as f32 * sx),
                    px(z.height as f32 * sy),
                ))
                .default_position(WindowPosition::At(point(px(x), px(y))));
        } else {
            window = window
                .default_size(nsh_core::prelude::size(px(284.), px(72.)))
                .default_position(WindowPosition::Center);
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
                .bg(theme::surface())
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
                return body.child(caption(if key.ready.is_some() {
                    t.file_copied
                } else {
                    t.file_landing
                }));
            }
            let id = key.id.clone();
            let n = key.generation;
            let tx = send.clone();
            let event = move |a| tx(Command::File(id.clone(), a));
            let enter = event.clone();
            let leave = event.clone();
            body.child(caption(t.file_files))
                .on_file_drag_enter(move |ev: &FileDragEvent| {
                    if !ev.uris.is_empty() {
                        enter(Act::Hover(n, true));
                    }
                })
                .on_file_drag_leave(move || leave(Act::Hover(n, false)))
                .on_file_drop(move |ev: &FileDropEvent| event(Act::EdgeDrop(n, ev.uris.clone())))
        }));
        if let Some(w) = opened {
            if let Some(n) = target.ready {
                shown.set(n);
                let toast = w.clone();
                set_timeout(std::time::Duration::from_millis(1600), move || {
                    toast.close()
                });
            }
            current.replace(Some((target, w)));
        }
    });
}
