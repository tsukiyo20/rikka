//! Shared Apple-style desktop UI layer built on `nsh-base` primitives.
//!
//! Feature pages compose controls from this module and never import `nsh_base`
//! controls or raw visual literals directly.
mod controls;
mod icons;
mod modal;
mod motion;

pub use controls::{
    Kind, action, action_button, caption, choice_menu, compact_icon_button, ghost_button, group,
    header_menu_button, heading, icon_button, info_tip, line, menu_picker, nav, nav_badged,
    nav_frosted_pill, open_popup_menu, page_header, page_shell, page_title, pill, pin_code,
    section_label, segmented, segmented_owned, setting_row, setting_row_tip, text_input,
    toggle_switch, volume_slider,
};
pub use icons::{
    ACTIVITY, ARROW_RIGHT, BRAND, CHAT, CHECK, CHEVRON_DOWN, CHEVRON_UP, CLIPBOARD, CLOSE, DEVICES,
    EXT_HANDHELD, EXT_HDMI, EXT_LAPTOP, EXT_PLAYSTATION, EXT_SWITCH, EXT_SWITCH2, EXT_TV, EXT_XBOX,
    FILE_ARCHIVE, FILE_DOC, FILE_FOLDER, FILE_IMAGE, FILE_MEDIA, FILES, GITHUB, GLOBE, ISLAND,
    ISSUE, LAYOUT, LOCK, MONITOR_SWITCH, MORE_HORIZONTAL, PAUSE, PLAY, RADIO, SEND, SHARING, SHELF,
    SLIDERS, STAR, VOLUME, dot, glyph,
};
#[allow(unused_imports)]
pub use modal::{confirm_body, confirm_dialog, modal, modal_host};
pub use motion::{spring_bounce, spring_to};
