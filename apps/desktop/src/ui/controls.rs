//! Shared styled controls, layout primitives, and navigation components.
use super::{
    icons::{CHEVRON_DOWN, INFO, glyph},
    motion::{duration_fast, duration_normal},
};
use crate::theme;
use nsh_base::{button, switch};
use nsh_core::prelude::*;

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
                .pb(px(56.))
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

/// Subtle muted `ⓘ` icon that opens a native top-layer hover tooltip overlay
/// above all sibling cards and scroll regions without requiring a click.
pub fn info_tip(tip: &'static str) -> impl IntoElement {
    let icon = view()
        .w(px(18.))
        .h(px(18.))
        .flex_row()
        .items_center()
        .justify_center()
        .rounded(px(999.))
        .cursor(Cursor::Help)
        .child(glyph(INFO, 13.5, theme::muted()));
    with_hint(icon, tip)
}

pub fn route_button(label: &'static str, icon: &'static str, press: impl Fn() + 'static) -> View {
    with_hint(
        view().child(
            button()
                .accessibility_label(label)
                .w(px(30.))
                .h(px(30.))
                .rounded(px(8.))
                .items_center()
                .justify_center()
                .focus_visible(focus_ring)
                .hover(|v| v.bg(theme::quiet_hover_bg()))
                .active(|v| v.opacity(0.65))
                .on_press(press)
                .child(glyph(icon, 18., theme::muted())),
        ),
        label,
    )
}

fn with_hint(anchor: View, tip: &'static str) -> View {
    anchor.tooltip(
        nsh_base::tooltip()
            .placement(Placement::Top)
            .delay(140.0)
            .offset(px(6.))
            .max_w(px(280.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(9.))
            .bg(theme::island_bg())
            .border_1()
            .border_color(theme::island_border())
            .shadow_md()
            .child(
                text(tip)
                    .text_size(px(11.5))
                    .text_color(theme::island_ink()),
            ),
    )
}

pub fn setting_row(
    title: &'static str,
    subtitle: impl Into<SharedString>,
    control: impl IntoElement,
) -> View {
    setting_row_inner(title, subtitle, None, control)
}

pub fn setting_row_tip(
    title: &'static str,
    subtitle: impl Into<SharedString>,
    tip: &'static str,
    control: impl IntoElement,
) -> View {
    setting_row_inner(title, subtitle, Some(tip), control)
}

fn setting_row_inner(
    title: &'static str,
    subtitle: impl Into<SharedString>,
    tip: Option<&'static str>,
    control: impl IntoElement,
) -> View {
    let mut title_row = view().flex_row().items_center().gap(px(5.)).child(
        text(title)
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme::ink()),
    );
    if let Some(tip_text) = tip {
        title_row = title_row.child(info_tip(tip_text));
    }
    let mut left = view()
        .flex_1()
        .min_w(px(140.))
        .flex_col()
        .gap(px(2.))
        .child(title_row);
    let sub: SharedString = subtitle.into();
    if !sub.is_empty() {
        left = left.child(caption(sub));
    }
    let row = view()
        .w_full()
        .min_h(px(48.))
        .py(px(10.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .child(left)
        .child(control);
    if let Some(finder) = use_context::<crate::pages::sharing::Finder>() {
        finder.row(title, row)
    } else {
        row
    }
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
        .style_when(checked, |s| s.justify_end())
        .transition_colors()
        .duration(duration_normal())
        .focus_visible(focus_ring)
        .bg(if checked {
            theme::switch_on()
        } else {
            theme::switch_off()
        })
        .child(
            view()
                .w(px(20.))
                .h(px(20.))
                .rounded(px(10.))
                .bg(theme::primary_fg())
                .shadow_sm(),
        )
}

pub fn volume_slider(
    label: &'static str,
    value: impl Fn() -> u16 + 'static,
    on_change: impl Fn(u16) + 'static,
) -> impl IntoElement {
    nsh_base::slider()
        .accessibility_label(label)
        .value(move || nsh_base::SliderValue::Single(f64::from(value().min(100))))
        .min(0.0)
        .max(100.0)
        .step(1.0)
        .track_style(|s| s.w(px(140.)).h(px(24.)).justify_center())
        .indicator_style(|s| s.h(px(5.)).rounded(px(3.)).bg(theme::switch_off()))
        .range_style(|s| s.rounded(px(3.)).bg(theme::switch_on()))
        .thumb_style(|s| {
            s.w(px(16.))
                .h(px(16.))
                .rounded(px(8.))
                .bg(theme::primary_fg())
                .border_1()
                .border_color(theme::card_border())
                .shadow_sm()
        })
        .on_change(move |next: &nsh_base::SliderValue| {
            let v = match *next {
                nsh_base::SliderValue::Single(n) | nsh_base::SliderValue::Range(_, n) => n,
            };
            on_change(v.round().clamp(0.0, 100.0) as u16);
        })
}

pub fn segmented<T: Copy + PartialEq + 'static>(
    items: &[(&'static str, T)],
    selected: T,
    on_select: impl Fn(T) + Clone + 'static,
) -> View {
    let owned: Vec<(SharedString, T)> = items.iter().map(|&(l, v)| (l.into(), v)).collect();
    segmented_owned(&owned, selected, on_select)
}

pub fn segmented_owned<T: Copy + PartialEq + 'static>(
    items: &[(SharedString, T)],
    selected: T,
    on_select: impl Fn(T) + Clone + 'static,
) -> View {
    let named: Vec<(SharedString, SharedString, T)> = items
        .iter()
        .map(|(l, v)| (l.clone(), l.clone(), *v))
        .collect();
    segmented_named(&named, selected, 0., on_select)
}

pub fn segmented_named<T: Copy + PartialEq + 'static>(
    items: &[(SharedString, SharedString, T)],
    selected: T,
    min_width: f32,
    on_select: impl Fn(T) + Clone + 'static,
) -> View {
    let mut track = view()
        .flex_row()
        .items_center()
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(8.))
        .bg(theme::segment_track());
    for (label, a11y, value) in items {
        let value = *value;
        let is_active = value == selected;
        let on_select = on_select.clone();
        let mut item = button()
            .accessibility_label(a11y.clone())
            .min_w(px(min_width))
            .on_press(move || on_select(value))
            .h(px(26.))
            .px(px(11.))
            .rounded(px(6.))
            .items_center()
            .justify_center()
            .transition_colors()
            .duration(duration_fast())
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
                text(label.clone())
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
    action_button(label, kind, false, press)
}

pub fn action_button(
    label: impl Into<SharedString>,
    kind: Kind,
    disabled: bool,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let label = label.into();
    let (fill, fg) = match kind {
        Kind::Primary => (theme::primary_bg(), theme::primary_fg()),
        Kind::Quiet => (theme::quiet_bg(), theme::ink()),
        Kind::Delete => (theme::delete_bg(), theme::delete_fg()),
    };
    let mut btn = button()
        .accessibility_label(label.clone())
        .on_press(move || {
            if !disabled {
                press();
            }
        })
        .flex_none()
        .min_h(px(30.))
        .px(px(13.))
        .rounded(px(8.))
        .items_center()
        .justify_center()
        .transition_colors()
        .duration(duration_fast())
        .focus_visible(focus_ring)
        .bg(fill)
        .child(
            text(label)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.5))
                .text_color(fg),
        );
    if disabled {
        btn = btn.opacity(0.45);
    } else {
        btn = btn.active(|s| s.opacity(0.76));
        btn = match kind {
            Kind::Quiet => btn.hover(|s| s.bg(theme::quiet_hover_bg())),
            Kind::Primary => btn.hover(|s| s.opacity(0.88)),
            Kind::Delete => btn.hover(|s| s.opacity(0.86)),
        };
    }
    btn
}

/// Borderless inline button with consistent hover opacity and keyboard focus ring.
pub fn ghost_button(
    a11y_label: impl Into<SharedString>,
    content: impl IntoElement,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .accessibility_label(a11y_label.into())
        .on_press(press)
        .rounded(px(6.))
        .focus_visible(focus_ring)
        .hover(|s| s.opacity(0.8))
        .active(|s| s.opacity(0.72))
        .child(content)
}

/// Prominent workspace/preset header dropdown trigger with chevron icon.
/// Workspace header dropdown menu backed by `nsh_base::menu()`.
pub fn header_menu(title: impl Into<SharedString>, entries: Vec<MenuEntry>) -> impl IntoElement {
    let title = title.into();
    let trigger = view()
        .accessible(true)
        .label(title.clone())
        .flex_row()
        .items_center()
        .gap(px(7.))
        .h(px(34.))
        .px(px(6.))
        .rounded(px(8.))
        .transition_colors()
        .duration(duration_fast())
        .hover(|s| s.bg(theme::quiet_bg()))
        .child(
            text(title)
                .max_w(px(200.))
                .truncate()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::ink()),
        )
        .child(glyph(CHEVRON_DOWN, 14., theme::muted()));
    action_menu(trigger, Align::Start, entries)
}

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

/// Visual trigger pill for `action_menu` icon buttons (`•••`).
pub fn menu_icon_trigger(label: &'static str, mark: &'static str) -> impl IntoElement {
    view()
        .accessible(true)
        .label(label)
        .w(px(30.))
        .h(px(30.))
        .rounded(px(15.))
        .items_center()
        .justify_center()
        .transition_colors()
        .duration(duration_fast())
        .hover(|s| s.bg(theme::quiet_hover_bg()))
        .child(glyph(mark, 16., theme::muted()))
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

/// Cross-platform self-drawn dropdown powered by `nsh_base::select()`.
/// Looks and behaves identically on macOS and Windows with full keyboard navigation.
pub fn select_picker<T: Clone + PartialEq + 'static>(
    a11y_label: impl Into<SharedString>,
    items: Vec<(String, T, bool)>,
    selected: T,
    on_select: impl Fn(T) + 'static,
) -> impl IntoElement {
    let selected_idx = items.iter().position(|(_, v, _)| v == &selected);
    let current_label = selected_idx
        .map(|i| items[i].0.clone())
        .unwrap_or_else(|| "—".to_owned());
    let select_items: Vec<nsh_base::SelectItem> = items
        .iter()
        .enumerate()
        .map(|(i, (title, _, disabled))| {
            nsh_base::SelectItem::new(i.to_string(), title.clone()).disabled(*disabled)
        })
        .collect();
    let values: Vec<T> = items.into_iter().map(|(_, v, _)| v).collect();
    let value = nsh_base::SelectValue::Controlled(selected_idx.map(|i| i.to_string().into()));
    let mut s = nsh_base::select()
        .accessibility_label(a11y_label.into())
        .items(select_items)
        .value(value)
        .placement(Placement::Bottom)
        .align(Align::End)
        .offset(px(4.))
        .margin(px(10.))
        .cover(false)
        .popup_style(|st| {
            st.min_w(px(140.))
                .max_h(px(280.))
                .rounded(px(10.))
                .bg(theme::modal_bg())
                .border_1()
                .border_color(theme::card_border())
                .shadow_lg()
                .p(px(4.))
                .transition_opacity()
                .duration(duration_fast())
        })
        .item_class("focus:bg-accent/15 selected:font-semibold disabled:opacity-45")
        .item_style(|st| {
            st.rounded(px(7.))
                .px(px(10.))
                .py(px(6.))
                .text_size(px(13.))
                .text_color(theme::ink())
        })
        .trigger(select_pill(current_label))
        .on_change(move |chosen: &Option<SharedString>| {
            if let Some(raw) = chosen
                && let Ok(idx) = raw.parse::<usize>()
                && let Some(val) = values.get(idx)
            {
                on_select(val.clone());
            }
        });
    if !nsh_core::element::reduce_motion() {
        s = s.popup_starting_style(|st| st.opacity(0.0));
    }
    s
}

/// Declarative item for cross-platform self-drawn `nsh_base::menu()` and `context_menu()`.
#[derive(Clone)]
pub enum MenuEntry {
    Item {
        label: String,
        checked: Option<bool>,
        disabled: bool,
        destructive: bool,
        on_select: std::rc::Rc<dyn Fn()>,
    },
    Submenu {
        label: String,
        disabled: bool,
        items: Vec<MenuEntry>,
    },
    Separator,
}

impl MenuEntry {
    pub fn item(label: impl Into<String>, on_select: impl Fn() + 'static) -> Self {
        Self::Item {
            label: label.into(),
            checked: None,
            disabled: false,
            destructive: false,
            on_select: std::rc::Rc::new(on_select),
        }
    }

    pub fn label(text: impl Into<String>) -> Self {
        Self::Item {
            label: text.into(),
            checked: None,
            disabled: true,
            destructive: false,
            on_select: std::rc::Rc::new(|| {}),
        }
    }

    pub fn submenu(label: impl Into<String>, items: Vec<MenuEntry>) -> Self {
        Self::Submenu {
            label: label.into(),
            disabled: false,
            items,
        }
    }

    pub fn separator() -> Self {
        Self::Separator
    }

    pub fn checked(mut self, value: bool) -> Self {
        if let Self::Item { checked, .. } = &mut self {
            *checked = Some(value);
        }
        self
    }

    pub fn disabled(mut self, value: bool) -> Self {
        match &mut self {
            Self::Item { disabled, .. } | Self::Submenu { disabled, .. } => *disabled = value,
            Self::Separator => {}
        }
        self
    }

    pub fn destructive(mut self, value: bool) -> Self {
        if let Self::Item { destructive, .. } = &mut self {
            *destructive = value;
        }
        self
    }
}

fn render_menu_entries(entries: Vec<MenuEntry>) -> Vec<AnyElement> {
    entries
        .into_iter()
        .map(|entry| match entry {
            MenuEntry::Separator => nsh_base::menu_separator()
                .h(px(1.))
                .my(px(4.))
                .mx(px(6.))
                .bg(theme::divider())
                .into_element(),
            MenuEntry::Item {
                label,
                checked,
                disabled,
                destructive,
                on_select,
            } => {
                let fg = if destructive {
                    theme::delete_fg()
                } else if disabled {
                    theme::muted()
                } else {
                    theme::ink()
                };
                let mut row = view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(7.));
                if let Some(is_checked) = checked {
                    row = row.child(view().w(px(14.)).items_center().justify_center().child(
                        if is_checked {
                            glyph(super::CHECK, 12., theme::accent()).into_element()
                        } else {
                            view().into_element()
                        },
                    ));
                }
                row = row.child(
                    text(label)
                        .flex_1()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(fg),
                );
                let mut item = nsh_base::menu_item()
                    .disabled(disabled)
                    .destructive(destructive)
                    .rounded(px(7.))
                    .hover(move |s| {
                        if disabled {
                            s
                        } else if destructive {
                            s.bg(theme::delete_bg())
                        } else {
                            s.bg(theme::accent_tint())
                        }
                    })
                    .on_select(move || on_select())
                    .child(row);
                if let Some(is_checked) = checked {
                    item = item.checked(is_checked);
                }
                item.into_element()
            }
            MenuEntry::Submenu {
                label,
                disabled,
                items,
            } => {
                let trigger = view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(7.))
                    .hover(move |s| {
                        if disabled {
                            s
                        } else {
                            s.bg(theme::accent_tint())
                        }
                    })
                    .child(
                        text(label)
                            .flex_1()
                            .truncate()
                            .text_size(px(13.))
                            .text_color(if disabled {
                                theme::muted()
                            } else {
                                theme::ink()
                            }),
                    )
                    .child(glyph(super::ARROW_RIGHT, 12., theme::muted()));
                nsh_base::submenu()
                    .disabled(disabled)
                    .offset(px(4.))
                    .trigger(trigger)
                    .children(render_menu_entries(items))
                    .into_element()
            }
        })
        .collect()
}

/// Cross-platform self-drawn popup menu anchored to `trigger`, powered by `nsh_base::menu()`.
pub fn action_menu(
    trigger: impl IntoElement + 'static,
    align: Align,
    entries: Vec<MenuEntry>,
) -> impl IntoElement {
    let mut m = nsh_base::menu()
        .placement(Placement::Bottom)
        .align(align)
        .offset(px(4.))
        .margin(px(10.))
        .popup_style(|st| {
            st.min_w(px(164.))
                .max_w(px(280.))
                .max_h(px(340.))
                .rounded(px(10.))
                .bg(theme::modal_bg())
                .border_1()
                .border_color(theme::card_border())
                .shadow_lg()
                .p(px(4.))
                .transition_opacity()
                .duration(duration_fast())
        })
        .trigger(trigger)
        .children(render_menu_entries(entries));
    if !nsh_core::element::reduce_motion() {
        m = m.popup_starting_style(|st| st.opacity(0.0));
    }
    m
}

/// Cross-platform self-drawn right-click context menu powered by `nsh_base::context_menu()`.
pub fn context_menu(
    trigger: impl IntoElement + 'static,
    entries: Vec<MenuEntry>,
) -> impl IntoElement {
    let mut m = nsh_base::context_menu()
        .margin(px(10.))
        .popup_style(|st| {
            st.min_w(px(164.))
                .max_w(px(280.))
                .max_h(px(340.))
                .rounded(px(10.))
                .bg(theme::modal_bg())
                .border_1()
                .border_color(theme::card_border())
                .shadow_lg()
                .p(px(4.))
                .transition_opacity()
                .duration(duration_fast())
        })
        .trigger(trigger)
        .children(render_menu_entries(entries));
    if !nsh_core::element::reduce_motion() {
        m = m.popup_starting_style(|st| st.opacity(0.0));
    }
    m
}

/// Focusable dropdown trigger button backed by `select_pill`.
pub fn menu_picker(
    a11y_label: impl Into<SharedString>,
    current_label: impl Into<SharedString>,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .accessibility_label(a11y_label.into())
        .rounded(px(7.))
        .focus_visible(focus_ring)
        .on_press(press)
        .child(select_pill(current_label))
}

/// Opens a native popup menu detached from the caller's reactive owner so
/// background `Snapshot` updates (e.g. DDC probe completion) cannot dispose
/// `on_select` callbacks while the menu is open on screen.
pub fn open_popup_menu(items: Vec<nsh_core::element::desktop::MenuItem>) {
    nsh_core::element::Owner::detached().run(|| {
        drop(nsh_core::element::desktop::popup_menu(items));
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
    badge: bool,
    selected: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    nav_item(label, mark, badge, true, selected, press)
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
        .duration(duration_fast())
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
    let items: Vec<(String, T, bool)> = choices
        .into_iter()
        .map(|(name, v)| (name.to_owned(), v, false))
        .collect();
    select_picker(title, items, value, select)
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
        .duration(duration_fast())
        .focus_visible(focus_ring)
        .bg(theme::quiet_bg())
        .hover(|s| s.bg(theme::quiet_hover_bg()))
        .active(|s| s.opacity(0.74))
        .child(glyph(
            mark,
            if mark == super::MORE_HORIZONTAL {
                22.
            } else {
                14.
            },
            theme::ink(),
        ))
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
