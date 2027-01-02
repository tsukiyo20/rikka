//! Shared Apple-style desktop UI layer built on `nsh-base` primitives.
//!
//! Feature pages compose controls from this module and never import `nsh_base`
//! controls or raw visual literals directly.
mod controls;
mod icons;
mod modal;
mod motion;

pub use controls::{
    Kind, MenuEntry, action, action_button, action_menu, caption, choice_menu, context_menu,
    ghost_button, group, header_menu, heading, icon_button, info_tip, line, menu_icon_trigger,
    menu_picker, nav, nav_badged, nav_frosted_pill, open_popup_menu, page_header, page_shell,
    page_title, pill, pin_code, route_button, section_label, segmented, segmented_named,
    segmented_owned, select_picker, select_pill, setting_row, setting_row_tip, text_input,
    toggle_switch, volume_slider,
};
pub use icons::{
    ACTIVITY, ARROW_RIGHT, BACK, BRAND, CHAT, CHECK, CLIPBOARD, CLOSE, DEVICES, EXT_HANDHELD,
    EXT_HDMI, EXT_LAPTOP, EXT_PLAYSTATION, EXT_SWITCH, EXT_SWITCH2, EXT_TV, EXT_XBOX, FILE_ARCHIVE,
    FILE_DOC, FILE_FOLDER, FILE_IMAGE, FILE_MEDIA, FILES, GITHUB, GLOBE, INFO, ISLAND, ISSUE,
    LAYOUT, LOCK, MONITOR_SWITCH, MORE_HORIZONTAL, PAUSE, PLAY, RADIO, SEND, SHARING, SHELF,
    SLIDERS, STAR, VOLUME, dot, glyph,
};
#[allow(unused_imports)]
pub use modal::{confirm_body, confirm_dialog, modal, modal_host};
pub use motion::{duration_normal, spring_bounce, spring_to};

use nsh_core::prelude::*;
pub fn peer_popover(trigger: View, body: impl Fn() -> View + 'static) -> impl IntoElement {
    let selected = signal(false);
    let trigger = trigger.child(dynamic(move || {
        let ring = view().absolute();
        if !selected.get() {
            return ring;
        }
        let opacity = animated_value(0.);
        motion::spring_bounce(opacity, 0.25, 1., 0.01);
        ring.pointer_events(nsh_core::PointerEvents::None)
            .test_id("peer-selection")
            .bind_opacity(&opacity)
            .bg(crate::theme::accent_tint())
            .left(px(0.))
            .top(px(0.))
            .w_full()
            .h_full()
            .rounded(px(10.))
            .border_2()
            .border_color(crate::theme::accent())
            .child(
                view()
                    .absolute()
                    .top(px(7.))
                    .right(px(7.))
                    .rounded(px(10.))
                    .w(px(20.))
                    .h(px(20.))
                    .items_center()
                    .justify_center()
                    .bg(crate::theme::primary_bg())
                    .child(glyph(CHECK, 13., crate::theme::primary_fg())),
            )
    }));
    let popup = nsh_base::popover();
    let popup = if nsh_core::element::reduce_motion() {
        popup
    } else {
        popup
            .popup_style(|s| s.transition_opacity().duration(motion::DURATION_FAST))
            .popup_starting_style(|s| s.opacity(0.0))
            .popup_ending_style(|s| s.opacity(0.0))
    };
    popup
        .on_open(move || selected.set(true))
        .on_close(move || selected.set(false))
        .placement(Placement::Left)
        .offset(px(10.))
        .margin(px(12.))
        .trigger(trigger)
        .child(dynamic(body))
}
