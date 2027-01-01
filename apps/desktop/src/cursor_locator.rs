//! Ephemeral, click-through cursor locator halo overlay.
//!
//! Briefly flashes a high-contrast concentric ring and device badge centered at
//! the active OS cursor whenever the user jumps between computers by shortcut or
//! invokes the global Locate Cursor shortcut. Zero idle window or CPU overhead.
use nsh_core::{
    desktop::window::{WindowAttributes, WindowKind, WindowPointerEvents, WindowPosition},
    element::desktop,
    prelude::*,
};
use rikka_session::Snapshot;
use std::{cell::RefCell, rc::Rc, time::Duration};

const OVERLAY_W: f32 = 160.0;
const OVERLAY_H: f32 = 148.0;
const RING_SIZE: f32 = 104.0;
const DISPLAY_DURATION: Duration = Duration::from_millis(700);

/// Returns the current OS pointer location in top-left logical display points.
pub fn current_cursor_logical() -> Option<(f32, f32)> {
    #[cfg(target_os = "macos")]
    {
        let displays = desktop::displays();
        let primary_h = displays
            .iter()
            .find(|d| d.primary)
            .or_else(|| displays.first())
            .map(|d| d.bounds.size.height.0)
            .unwrap_or(900.0);
        let loc = objc2::rc::autoreleasepool(|_| objc2_app_kit::NSEvent::mouseLocation());
        Some((loc.x as f32, primary_h - loc.y as f32))
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
        let mut pt = POINT { x: 0, y: 0 };
        // SAFETY: `pt` is a valid stack-allocated `POINT` out-parameter.
        let ok = unsafe { GetCursorPos(&mut pt) };
        if ok == 0 {
            return None;
        }
        let displays = desktop::displays();
        let scale = displays
            .iter()
            .find(|d| {
                let s = d.scale_factor.max(1.0);
                let x0 = d.bounds.origin.x.0 * s;
                let y0 = d.bounds.origin.y.0 * s;
                let x1 = x0 + d.bounds.size.width.0 * s;
                let y1 = y0 + d.bounds.size.height.0 * s;
                (pt.x as f32) >= x0
                    && (pt.x as f32) <= x1
                    && (pt.y as f32) >= y0
                    && (pt.y as f32) <= y1
            })
            .or_else(|| displays.iter().find(|d| d.primary))
            .map(|d| d.scale_factor.max(1.0))
            .unwrap_or(1.0);
        Some((pt.x as f32 / scale, pt.y as f32 / scale))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

/// Computes the SVG markup for the concentric high-contrast cursor halo.
pub fn halo_svg(accent_hex: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 104 104" width="104" height="104">
  <circle cx="52" cy="52" r="46" fill="{accent_hex}" fill-opacity="0.14"/>
  <circle cx="52" cy="52" r="44" fill="none" stroke="#000000" stroke-opacity="0.45" stroke-width="5"/>
  <circle cx="52" cy="52" r="44" fill="none" stroke="{accent_hex}" stroke-width="3.2"/>
  <circle cx="52" cy="52" r="24" fill="none" stroke="#ffffff" stroke-opacity="0.92" stroke-width="2.4"/>
  <circle cx="52" cy="52" r="6" fill="{accent_hex}" stroke="#ffffff" stroke-width="2"/>
</svg>"##
    )
}

/// Renders the cursor halo + optional device name pill.
pub fn halo_view(device_name: String) -> View {
    let svg = halo_svg("#2F80FF");
    let mut root = view()
        .w(px(OVERLAY_W))
        .h(px(OVERLAY_H))
        .flex_col()
        .items_center()
        .justify_start()
        .gap(px(4.))
        .child(
            image(nsh_core::element::ImageSrc::svg_markup(&svg))
                .w(px(RING_SIZE))
                .h(px(RING_SIZE)),
        );
    if !device_name.is_empty() {
        root = root.child(
            view()
                .px(px(10.))
                .py(px(3.))
                .rounded(px(999.))
                .bg(crate::theme::island_bg())
                .border_1()
                .border_color(crate::theme::island_border())
                .child(
                    text(device_name)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(crate::theme::island_ink()),
                ),
        );
    }
    root
}

/// Installs the reactive cursor-locator observer on the desktop app root.
pub fn install(state: Signal<Snapshot>) {
    let seq = computed(move || state.with(|s| s.cursor_locate_seq));
    let last_seen = Rc::new(std::cell::Cell::new(seq.get_untracked()));
    let active_win = Rc::new(RefCell::new(None::<desktop::WindowRef>));
    let gen_counter = Rc::new(std::cell::Cell::new(0_u64));

    effect(move || {
        let cur = seq.get();
        if cur == last_seen.get() {
            return;
        }
        last_seen.set(cur);

        let device_name = state.with_untracked(|s| s.name.clone());
        let Some((cx, cy)) = current_cursor_logical() else {
            return;
        };
        let x = cx - OVERLAY_W * 0.5;
        let y = cy - RING_SIZE * 0.5;

        let my_gen = gen_counter.get().wrapping_add(1);
        gen_counter.set(my_gen);
        if let Some(old) = active_win.borrow_mut().take() {
            old.close();
        }

        let mut attrs = WindowAttributes::default();
        attrs.pointer_events = Some(WindowPointerEvents::None);
        attrs.close_on_escape = Some(false);
        attrs.close_on_blur = Some(false);
        attrs.transparent = Some(true);
        attrs.shadow = Some(false);
        attrs.activate = Some(false);

        let window = desktop::window()
            .id(format!("rikka-cursor-halo-{my_gen}"))
            .kind(WindowKind::Popup)
            .default_size(nsh_core::prelude::size(px(OVERLAY_W), px(OVERLAY_H)))
            .default_position(WindowPosition::At(point(px(x), px(y))))
            .attributes(attrs)
            .content(move || halo_view(device_name.clone()));

        *active_win.borrow_mut() = desktop::open_window(window);
        let win_ref = active_win.clone();
        let gen_ref = gen_counter.clone();
        set_timeout(DISPLAY_DURATION, move || {
            if gen_ref.get() == my_gen
                && let Some(w) = win_ref.borrow_mut().take()
            {
                w.close();
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halo_svg_contains_high_contrast_rings() {
        let svg = halo_svg("#2F80FF");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("#2F80FF"));
        assert!(svg.contains("#ffffff"));
        assert!(svg.contains("#000000"));
    }
}
