//! Shared Apple-style desktop controls built on nsh-base primitives.
use crate::theme;
use nsh_base::{button, switch};
use nsh_core::{element::ImageSrc, prelude::*};

fn focus_ring<S: Styled>(s: S) -> S {
    s.ring(px(2.))
        .ring_color(theme::focus_ring())
        .ring_offset(px(1.))
}

pub fn line() -> View {
    view().w_full().h(px(0.5)).flex_none().bg(theme::divider())
}

pub fn group() -> View {
    theme::sheet().w_full().px(px(16.)).flex_col()
}

pub fn page_shell(content: View) -> impl IntoElement {
    scroll().flex_1().child(
        view().w_full().items_center().child(
            content
                .w_full()
                .max_w(px(760.))
                .px(px(22.))
                .pt(px(6.))
                .pb(px(24.))
                .flex_col()
                .gap(px(20.)),
        ),
    )
}

pub fn page_title(label: &'static str) -> impl IntoElement {
    text(label)
        .text_color(theme::ink())
        .text_size(px(20.))
        .font_weight(FontWeight::SEMIBOLD)
}

pub fn page_header(_mark: &'static str, title: &'static str, subtitle: &'static str) -> View {
    let mut copy = view()
        .flex_1()
        .flex_col()
        .gap(px(2.))
        .child(page_title(title));
    if !subtitle.is_empty() {
        copy = copy.child(caption(subtitle));
    }
    copy
}

pub fn section_label(label: &'static str) -> impl IntoElement {
    text(label)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::muted())
        .text_size(px(12.))
}

pub fn caption(label: impl Into<SharedString>) -> impl IntoElement {
    text(label.into())
        .text_size(px(12.))
        .text_color(theme::muted())
}

pub fn heading(label: &'static str) -> impl IntoElement {
    text(label)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::ink())
        .text_size(px(14.))
}

pub fn setting_row(
    title: &'static str,
    subtitle: impl Into<SharedString>,
    control: impl IntoElement,
) -> View {
    view()
        .w_full()
        .min_h(px(48.))
        .py(px(10.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(
            view()
                .flex_1()
                .min_w(px(140.))
                .flex_col()
                .gap(px(2.))
                .child(
                    text(title)
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::ink()),
                )
                .child(caption(subtitle)),
        )
        .child(control)
}

pub fn toggle_switch(
    label: &'static str,
    checked: bool,
    on_change: impl Fn(bool) + 'static,
) -> impl IntoElement {
    switch()
        .accessibility_label(label)
        .checked(checked)
        .on_change(move |next: &bool| on_change(*next))
        .w(px(42.))
        .h(px(24.))
        .rounded(px(12.))
        .p(px(2.))
        .flex_row()
        .items_center()
        .justify_start()
        .transition_colors()
        .duration(140.)
        .focus_visible(focus_ring)
        .bg(if checked {
            theme::switch_on()
        } else {
            theme::switch_off()
        })
        .child(view().w(px(if checked { 18. } else { 0. })))
        .child(
            view()
                .w(px(20.))
                .h(px(20.))
                .rounded(px(10.))
                .bg(theme::primary_fg())
                .shadow_sm(),
        )
}

pub fn segmented<T: Copy + PartialEq + 'static>(
    items: &[(&'static str, T)],
    selected: T,
    on_select: impl Fn(T) + Clone + 'static,
) -> View {
    let mut track = view()
        .flex_row()
        .items_center()
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(8.))
        .bg(theme::segment_track());
    for &(label, value) in items {
        let is_active = value == selected;
        let on_select = on_select.clone();
        let mut item = button()
            .accessibility_label(label)
            .on_press(move || on_select(value))
            .h(px(26.))
            .px(px(11.))
            .rounded(px(6.))
            .items_center()
            .justify_center()
            .transition_colors()
            .duration(120.)
            .focus_visible(focus_ring)
            .active(|s| s.opacity(0.75));
        if is_active {
            item = item
                .bg(theme::segment_thumb())
                .border_1()
                .border_color(theme::card_border());
        } else {
            item = item.hover(|s| s.opacity(0.8));
        }
        track = track.child(
            item.child(
                text(label)
                    .text_size(px(12.5))
                    .font_weight(if is_active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if is_active {
                        theme::ink()
                    } else {
                        theme::muted()
                    }),
            ),
        );
    }
    track
}

pub fn pin_code(code: &str) -> View {
    let mut row = view().flex_row().items_center().gap(px(6.));
    for (i, ch) in code.chars().enumerate() {
        if i == 3 {
            row = row.child(view().w(px(8.)));
        }
        row = row.child(
            view()
                .w(px(34.))
                .h(px(42.))
                .rounded(px(9.))
                .bg(theme::pin_bg())
                .border_1()
                .border_color(theme::card_border())
                .items_center()
                .justify_center()
                .child(
                    text(ch.to_string())
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::ink()),
                ),
        );
    }
    row
}

#[derive(Clone, Copy)]
pub enum Kind {
    Primary,
    Quiet,
    Delete,
}

pub fn action(label: &'static str, kind: Kind, press: impl Fn() + 'static) -> impl IntoElement {
    let (fill, fg) = match kind {
        Kind::Primary => (theme::primary_bg(), theme::primary_fg()),
        Kind::Quiet => (theme::quiet_bg(), theme::ink()),
        Kind::Delete => (theme::delete_bg(), theme::delete_fg()),
    };
    let mut btn = button()
        .accessibility_label(label)
        .on_press(press)
        .flex_none()
        .min_h(px(30.))
        .px(px(13.))
        .rounded(px(8.))
        .items_center()
        .justify_center()
        .transition_colors()
        .duration(130.)
        .focus_visible(focus_ring)
        .bg(fill)
        .active(|s| s.opacity(0.76))
        .child(
            text(label)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.5))
                .text_color(fg),
        );
    btn = match kind {
        Kind::Quiet => btn.hover(|s| s.bg(theme::quiet_hover_bg())),
        Kind::Primary => btn.hover(|s| s.opacity(0.88)),
        Kind::Delete => btn.hover(|s| s.opacity(0.86)),
    };
    btn
}

pub const BRAND: &str = include_str!("../Rikka-mark.svg");
pub const DEVICES: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><rect x="2" y="4" width="20" height="14" rx="2.5"/><path d="M12 18v3M7 21h10"/></svg>"#;
pub const LAYOUT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="2" y="4" width="20" height="16" rx="3"/><path d="M12 4v16"/></svg>"#;
pub const SHARING: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="M9 8l-4 4 4 4"/><path d="M15 8l4 4-4 4"/></svg>"#;
pub const FILES: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"><path d="M2 7V5a2 2 0 0 1 2-2h5l3 3h8a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V7Z"/><path d="M9 13h6m-3-3 3 3-3 3"/></svg>"#;
pub const SLIDERS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M4 7h10M18 7h2M4 17h4M12 17h8"/><circle cx="16" cy="7" r="2"/><circle cx="10" cy="17" r="2"/></svg>"#;
pub const RADIO: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="1.8"><circle cx="12" cy="12" r="1.8" fill="currentColor"/><path d="M8 8a6 6 0 0 0 0 8M16 8a6 6 0 0 1 0 8M5 5a10 10 0 0 0 0 14M19 5a10 10 0 0 1 0 14"/></svg>"#;
pub const CHEVRON_DOWN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>"#;
pub const CHEVRON_UP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="m18 15-6-6-6 6"/></svg>"#;
pub const CLOSE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18M6 6l12 12"/></svg>"#;
pub const MORE_HORIZONTAL: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><circle cx="6" cy="12" r="1.6"/><circle cx="12" cy="12" r="1.6"/><circle cx="18" cy="12" r="1.6"/></svg>"#;
pub const ARROW_RIGHT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="m13 6 6 6-6 6"/></svg>"#;

pub fn pill(label: impl Into<SharedString>) -> View {
    view()
        .px(px(8.))
        .py(px(3.))
        .rounded(px(6.))
        .bg(theme::quiet_bg())
        .border_1()
        .border_color(theme::card_border())
        .child(
            text(label.into())
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::muted()),
        )
}

/// Interactive dropdown trigger pill with primary ink contrast and a drawn
/// chevron icon so pickers never appear disabled or rely on text glyphs.
pub fn select_pill(label: impl Into<SharedString>) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .px(px(10.))
        .py(px(4.))
        .rounded(px(7.))
        .bg(theme::quiet_bg())
        .border_1()
        .border_color(theme::card_border())
        .hover(|s| s.bg(theme::quiet_hover_bg()))
        .child(
            text(label.into())
                .truncate()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::ink()),
        )
        .child(glyph(CHEVRON_DOWN, 12., theme::muted()))
}

/// Opens a native popup menu detached from the caller's reactive owner so
/// background `Snapshot` updates (e.g. DDC probe completion) cannot dispose
/// `on_select` callbacks while the menu is open on screen.
pub fn open_popup_menu(items: Vec<nsh_core::element::desktop::MenuItem>) {
    nsh_core::element::Owner::detached().run(|| {
        drop(nsh_core::element::desktop::popup_menu(items));
    });
}

pub fn glyph(mark: &'static str, size: f32, fg: AdaptiveColor) -> Svg {
    svg(ImageSrc::svg_markup(mark))
        .w(px(size))
        .h(px(size))
        .text_color(fg)
}

pub fn dot(online: bool) -> View {
    view().w(px(7.)).h(px(7.)).rounded(px(4.)).bg(if online {
        theme::status_online()
    } else {
        theme::status_offline()
    })
}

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

/// Borderless, shadowless native macOS vibrancy sidebar selection pill.
pub fn nav_frosted_pill() -> View {
    view()
        .w_full()
        .h(px(34.))
        .rounded(px(8.))
        .bg(theme::nav_pill_bg())
}

pub fn nav(
    label: &'static str,
    mark: &'static str,
    selected: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    nav_item(label, mark, false, true, selected, press)
}

pub fn nav_badged(
    label: &'static str,
    mark: &'static str,
    badge: bool,
    selected: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    nav_item(label, mark, badge, false, selected, press)
}

fn nav_item(
    label: &'static str,
    mark: &'static str,
    badge: bool,
    own_pill: bool,
    selected: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let mut btn = button()
        .accessibility_label(label)
        .on_press(press)
        .flex_row()
        .w_full()
        .h(px(34.))
        .px(px(10.))
        .gap(px(9.))
        .items_center()
        .rounded(px(8.))
        .transition_colors()
        .duration(130.)
        .focus_visible(focus_ring)
        .bg(move || {
            if own_pill && selected() {
                theme::nav_pill_bg()
            } else {
                theme::sidebar_bg().opacity(0.)
            }
        })
        .hover(move |s| {
            if selected() {
                s
            } else {
                s.bg(theme::quiet_bg())
            }
        })
        .active(|s| s.opacity(0.78))
        .child(dynamic(move || {
            let fg = if selected() {
                theme::accent()
            } else {
                theme::muted()
            };
            glyph(mark, 17., fg)
        }))
        .child(
            view().flex_1().child(
                text(label)
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || {
                        if selected() {
                            theme::ink()
                        } else {
                            theme::muted()
                        }
                    }),
            ),
        );
    if badge {
        btn = btn.child(
            view()
                .w(px(7.))
                .h(px(7.))
                .rounded(px(4.))
                .bg(theme::accent()),
        );
    }
    btn
}

pub fn choice_menu<T: Copy + PartialEq + 'static, const N: usize>(
    title: &'static str,
    choices: [(&'static str, T); N],
    value: T,
    select: impl Fn(T) + 'static,
) -> impl IntoElement {
    use nsh_core::element::desktop::MenuItem;
    let label = choices
        .iter()
        .find(|(_, v)| *v == value)
        .map_or("—", |(label, _)| *label);
    let select = std::rc::Rc::new(select);
    button()
        .accessibility_label(title)
        .rounded(px(7.))
        .focus_visible(focus_ring)
        .on_press(move || {
            let menu = choices
                .iter()
                .map(|&(name, v)| {
                    let select = select.clone();
                    MenuItem::new(name)
                        .checked(v == value)
                        .on_select(move || select(v))
                })
                .collect();
            open_popup_menu(menu)
        })
        .child(select_pill(label))
}

pub fn icon_button(
    label: &'static str,
    mark: &'static str,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .accessibility_label(label)
        .on_press(press)
        .w(px(30.))
        .h(px(30.))
        .rounded(px(15.))
        .items_center()
        .justify_center()
        .transition_colors()
        .duration(120.)
        .focus_visible(focus_ring)
        .bg(theme::quiet_bg())
        .hover(|s| s.bg(theme::quiet_hover_bg()))
        .active(|s| s.opacity(0.74))
        .child(glyph(mark, 14., theme::ink()))
}

pub fn text_input(
    value: impl Fn() -> String + 'static,
    on_change: impl Fn(&str) + 'static,
    placeholder: impl Into<String>,
) -> impl IntoElement {
    nsh_core::element::input()
        .value(value)
        .on_change(on_change)
        .placeholder(placeholder.into())
        .w_full()
        .min_h(px(34.))
        .px(px(10.))
        .rounded(px(8.))
        .bg(theme::pin_bg())
        .border_1()
        .border_color(theme::card_border())
        .focus_visible(focus_ring)
        .text_color(theme::ink())
        .text_size(px(13.))
}

pub fn modal(title: impl Into<SharedString>, body: View, actions: View) -> View {
    view()
        .absolute()
        .left(px(0.))
        .top(px(-38.))
        .right(px(0.))
        .bottom(px(0.))
        .pt(px(38.))
        .items_center()
        .justify_center()
        .bg(theme::scrim())
        .child(
            view()
                .w(px(400.))
                .max_w(px(440.))
                .rounded(px(14.))
                .bg(theme::modal_bg())
                .border_1()
                .border_color(theme::card_border())
                .shadow_lg()
                .flex_col()
                .gap(px(14.))
                .p(px(20.))
                .child(
                    text(title.into())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::ink())
                        .text_size(px(14.5)),
                )
                .child(scroll().max_h(px(380.)).child(body))
                .child(
                    actions
                        .w_full()
                        .flex_row()
                        .gap(px(8.))
                        .items_center()
                        .justify_end(),
                ),
        )
}

#[allow(dead_code)]
#[derive(Default)]
struct OneshotState {
    result: Option<bool>,
    waker: Option<std::task::Waker>,
}

#[allow(dead_code)]
struct Oneshot(std::rc::Rc<std::cell::RefCell<OneshotState>>);

impl Drop for Oneshot {
    fn drop(&mut self) {
        if self.0.borrow().result.is_none() {
            let slot = nsh_core::element::global::<ModalSlot>();
            if slot
                .get_untracked()
                .0
                .as_ref()
                .is_some_and(|p| std::rc::Rc::ptr_eq(&p.answer, &self.0))
            {
                slot.set(ModalSlot(None));
            }
        }
    }
}

impl std::future::Future for Oneshot {
    type Output = bool;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<bool> {
        let mut s = self.0.borrow_mut();
        if let Some(v) = s.result.take() {
            std::task::Poll::Ready(v)
        } else {
            s.waker = Some(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}

#[derive(Clone)]
struct ModalPrompt {
    title: String,
    message: String,
    confirm_label: &'static str,
    cancel_label: Option<&'static str>,
    confirm_kind: Kind,
    answer: std::rc::Rc<std::cell::RefCell<OneshotState>>,
}

#[derive(Clone, Default)]
struct ModalSlot(Option<ModalPrompt>);

fn resolve_modal(answer: &std::rc::Rc<std::cell::RefCell<OneshotState>>, value: bool) {
    nsh_core::element::global::<ModalSlot>().set(ModalSlot(None));
    let mut s = answer.borrow_mut();
    if s.result.is_none() {
        s.result = Some(value);
        if let Some(w) = s.waker.take() {
            w.wake();
        }
    }
}

/// Present a centered in-app confirmation modal and await the user's choice.
#[allow(dead_code)]
pub async fn confirm_dialog(
    title: String,
    message: String,
    confirm_label: &'static str,
    cancel_label: Option<&'static str>,
    confirm_kind: Kind,
) -> bool {
    let slot = nsh_core::element::global::<ModalSlot>();
    if let Some(prev) = slot.get_untracked().0 {
        resolve_modal(&prev.answer, false);
    }
    let answer = std::rc::Rc::new(std::cell::RefCell::new(OneshotState::default()));
    slot.set(ModalSlot(Some(ModalPrompt {
        title,
        message,
        confirm_label,
        cancel_label,
        confirm_kind,
        answer: answer.clone(),
    })));
    Oneshot(answer).await
}

/// Global in-app modal host mounted at the top of the main window.
pub fn modal_host() -> impl IntoElement {
    dynamic(|| {
        let Some(prompt) = nsh_core::element::global::<ModalSlot>().get().0 else {
            return view();
        };
        let mut actions = view();
        if let Some(cancel) = prompt.cancel_label {
            let answer = prompt.answer.clone();
            actions = actions.child(action(cancel, Kind::Quiet, move || {
                resolve_modal(&answer, false);
            }));
        }
        let answer = prompt.answer.clone();
        actions = actions.child(action(
            prompt.confirm_label,
            prompt.confirm_kind,
            move || {
                resolve_modal(&answer, true);
            },
        ));
        modal(prompt.title, view().child(caption(prompt.message)), actions)
    })
}
