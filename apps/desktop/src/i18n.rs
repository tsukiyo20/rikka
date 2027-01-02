//! Multi-language localization with automatic system locale detection.
use nsh_core::{element::locale, platform::Locale};
use rikka_session::{Edge, LanguagePref};

mod en;
mod ja;
mod ko;
mod zh_hans;
mod zh_hant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    ZhHans,
    ZhHant,
    Ja,
    Ko,
}

pub fn resolve(pref: LanguagePref, sys: Locale) -> Lang {
    match pref {
        LanguagePref::En => Lang::En,
        LanguagePref::ZhHans => Lang::ZhHans,
        LanguagePref::ZhHant => Lang::ZhHant,
        LanguagePref::Ja => Lang::Ja,
        LanguagePref::Ko => Lang::Ko,
        LanguagePref::System => {
            let tag = sys.as_str();
            match sys.language() {
                "zh" => {
                    if tag.contains("Hans") {
                        Lang::ZhHans
                    } else if tag.contains("Hant")
                        || tag.ends_with("-TW")
                        || tag.ends_with("-HK")
                        || tag.ends_with("-MO")
                    {
                        Lang::ZhHant
                    } else {
                        Lang::ZhHans
                    }
                }
                "ja" => Lang::Ja,
                "ko" => Lang::Ko,
                _ => Lang::En,
            }
        }
    }
}

pub fn current(pref: LanguagePref) -> Lang {
    resolve(pref, locale())
}

pub fn edge_label(lang: Lang, edge: Edge) -> &'static str {
    let s = strings(lang);
    match edge {
        Edge::Left => s.edge_left,
        Edge::Right => s.edge_right,
        Edge::Top => s.edge_top,
        Edge::Bottom => s.edge_bottom,
    }
}

pub fn edge_short(lang: Lang, edge: Edge) -> &'static str {
    let s = strings(lang);
    match edge {
        Edge::Left => s.edge_left_short,
        Edge::Right => s.edge_right_short,
        Edge::Top => s.edge_top_short,
        Edge::Bottom => s.edge_bottom_short,
    }
}

pub struct Strings {
    pub notice: fn(rikka_session::SessionNotice) -> &'static str,
    // Navigation & sidebar
    pub setup_preferences: &'static str,
    pub setup_permissions: &'static str,
    pub setup_motion: &'static str,
    pub setup_clipboard_hint: &'static str,
    pub setup_next: &'static str,
    pub setup_finish: &'static str,
    pub access_allowed: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_verify: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_install: &'static str,
    pub setup_back: &'static str,
    pub welcome: &'static str,
    pub intro: &'static str,
    pub lan: &'static str,
    pub lan_hint: &'static str,
    pub access: &'static str,
    pub access_hint: &'static str,
    pub access_win: &'static str,
    pub settings: &'static str,
    pub pair_hint: &'static str,
    pub skip: &'static str,
    pub guide: &'static str,
    pub recover: &'static str,
    pub recover_hint: &'static str,
    pub resume_start: &'static str,
    pub network_denied: &'static str,
    pub troubleshoot: &'static str,
    pub diag_export: &'static str,
    pub diag_log: &'static str,
    pub diag_hint: &'static str,
    pub diag_saved: &'static str,
    pub diag_error: &'static str,
    pub cli_title: &'static str,
    pub cli_hint: &'static str,
    pub cli_error: &'static str,
    pub diag_verbose: &'static str,
    pub diag_verbose_hint: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_interrupted: &'static str,
    pub new_release: &'static str,
    #[cfg(feature = "release-updates")]
    pub auto_updates: &'static str,
    #[cfg(feature = "release-updates")]
    pub auto_update_hint: &'static str,
    #[cfg(feature = "release-updates")]
    pub auto_save_error: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_transfer: &'static str,
    pub update_retry: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_later: &'static str,
    pub backup: &'static str,
    pub scope: &'static str,
    pub export: &'static str,
    pub import: &'static str,
    pub apply_backup: &'static str,
    pub restore: &'static str,
    pub saved: &'static str,
    pub restored: &'static str,
    pub backup_error: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_available: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_channel: (&'static str, &'static str, &'static str),
    pub beta_switch_confirm: (&'static str, &'static str, &'static str, &'static str),
    #[cfg(feature = "release-updates")]
    pub return_stable: (&'static str, &'static str, &'static str, &'static str),
    #[cfg(feature = "release-updates")]
    pub update_checking: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_current: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_check_failed: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_confirm: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_question: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_downloading: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_error: &'static str,
    #[cfg(feature = "release-updates")]
    pub update_help: &'static str,
    pub updates: &'static str,
    pub found_count: &'static str,
    pub no_route: &'static str,
    pub nav_workspace: &'static str,
    pub nav_devices: &'static str,
    pub nav_sharing: &'static str,
    pub nav_general: &'static str,
    pub menu_edit: &'static str,
    pub menu_view: &'static str,
    pub menu_window: &'static str,
    pub not_ready: &'static str,

    // Edges
    pub edge_left: &'static str,
    pub edge_right: &'static str,
    pub edge_top: &'static str,
    pub edge_bottom: &'static str,
    pub edge_left_short: &'static str,
    pub edge_right_short: &'static str,
    pub edge_top_short: &'static str,
    pub edge_bottom_short: &'static str,

    // Tray
    pub tray_initializing: &'static str,
    pub pause_all: &'static str,
    pub resume_all: &'static str,
    pub paused_all: &'static str,
    pub paused_hint: &'static str,
    pub grant_hint: &'static str,
    pub unsaved_grants: &'static str,
    pub review_grants: &'static str,
    pub service_stopped: &'static str,
    pub disk_full: &'static str,
    pub tray_pause: &'static str,
    pub tray_resume: &'static str,
    pub tray_open: &'static str,
    pub tray_lock_cursor: &'static str,
    pub tray_lock_all: &'static str,
    pub remote_lock: &'static str,
    pub remote_lock_hint: &'static str,
    pub lock_available: &'static str,
    pub lock_denied: &'static str,
    pub lock_failed: &'static str,
    pub lock_unknown: &'static str,
    pub lock_legacy: &'static str,
    pub lock_pending: &'static str,
    pub sync_lock_title: &'static str,
    pub sync_lock_desc: &'static str,
    pub tray_quit: &'static str,
    pub tray_waiting: &'static str,
    pub input_paused: &'static str,
    pub tray_paused_waiting: &'static str,
    pub input_issues: [&'static str; 8],

    // Workspace page
    pub ws_return: &'static str,
    pub ws_waking: &'static str,
    pub ws_source_note: &'static str,
    pub ws_add: &'static str,
    pub ws_focus: &'static str,
    pub ws_connection: &'static str,
    pub ws_preferences: &'static str,
    pub ws_undo: &'static str,
    pub ws_send: &'static str,
    pub ws_block: &'static str,
    pub ws_lock_scope: &'static str,
    pub ws_listen: &'static str,
    pub ws_direction: [&'static str; 2],
    pub ws_speakers: &'static str,
    pub ws_pin_cursor: [&'static str; 2],
    pub ws_subtitle: &'static str,
    pub ws_section_devices: &'static str,
    pub ws_section_local_displays: &'static str,
    pub ws_section_quick: &'static str,
    pub ws_hide_offline: &'static str,
    pub ws_show_offline: &'static str,
    pub ws_reset_layout: &'static str,
    pub ws_primary_display: &'static str,
    pub ws_secondary_display: &'static str,
    pub ws_no_peers_title: &'static str,
    pub ws_no_peers_desc: &'static str,
    pub ws_go_pair: &'static str,
    pub ws_hide: &'static str,
    pub ws_show: &'static str,
    pub ws_hide_display: &'static str,
    pub ws_show_display: &'static str,
    pub ws_routed: &'static str,
    pub ws_inferred: &'static str,
    pub ws_other_input: &'static str,
    pub ws_shared_unknown: &'static str,
    pub ws_uncertain: &'static str,
    pub ws_excluded: &'static str,
    pub ws_confirm_owner: &'static str,
    pub ws_keep_primary: &'static str,
    pub ports: &'static str,
    pub ws_default: &'static str,
    pub ws_details: &'static str,
    pub ws_done: &'static str,
    pub ws_new: &'static str,
    pub ws_rename: &'static str,
    pub ws_share: &'static str,
    pub ws_confirm: &'static str,
    pub ws_switch: &'static str,
    pub ws_invalid: &'static str,
    pub ws_remove: &'static str,
    pub ws_manual: &'static str,
    pub preset_name: &'static str,
    pub preset_save: &'static str,
    pub window_positions: &'static str,
    pub window_remember: &'static str,
    pub window_replace: &'static str,
    pub window_restore: &'static str,
    pub window_forget: &'static str,
    pub window_busy: &'static str,
    pub window_saved: &'static str,
    pub window_matched: &'static str,
    pub window_permission: &'static str,
    pub window_unavailable: &'static str,
    pub window_cancelled: &'static str,
    pub auto_title: &'static str,
    pub auto_add: &'static str,
    pub auto_hint: &'static str,
    pub auto_app: &'static str,
    pub auto_connected: &'static str,
    pub auto_desktop: &'static str,
    pub auto_enabled: &'static str,
    pub auto_ddc: &'static str,
    pub auto_switch_short: &'static str,
    pub auto_target_layout: &'static str,
    pub auto_remove: &'static str,
    pub auto_pause: &'static str,
    pub auto_resume: &'static str,
    pub auto_applied: &'static str,
    pub auto_blocked: &'static str,
    pub auto_busy: &'static str,
    pub auto_invalid: &'static str,
    pub auto_none: &'static str,
    pub auto_game_mode: &'static str,
    pub auto_game_mode_title: &'static str,
    pub auto_lock_cursor: &'static str,
    pub auto_lock_cursor_title: &'static str,
    pub scene_keys: &'static str,
    pub scene_conflict: &'static str,
    pub scene_apply: &'static str,
    pub scene_wait: &'static str,
    pub scene_restore: &'static str,
    pub preset_delete: &'static str,
    pub relay_target: &'static str,
    pub relay_hint: &'static str,
    pub relay_off: &'static str,
    pub other_device: &'static str,
    pub detected: &'static str,
    pub current_input: &'static str,
    pub switch_input: &'static str,
    pub ext_devices_title: &'static str,
    pub ext_tag_port: &'static str,
    pub ext_clear_tag: &'static str,
    pub displays_unit: &'static str,

    pub allow_ddc: &'static str,
    pub switch_ddc: &'static str,
    pub wait_ddc: &'static str,
    pub busy_ddc: &'static str,
    pub verified_ddc: &'static str,
    pub failed_ddc: &'static str,
    pub restored_ddc: &'static str,
    pub manual_ddc: &'static str,
    pub swap_split: &'static str,
    pub check_input: &'static str,
    pub unassigned: &'static str,
    pub panel_link: &'static str,
    pub panel_here: &'static str,
    pub panel_unlink: &'static str,
    pub panel_match: &'static str,
    pub panel_inactive: &'static str,
    pub shared_monitor_title: &'static str,
    pub shared_monitor_peer: &'static str,
    pub shared_monitor_active: &'static str,
    pub shared_monitor_ports_hint: &'static str,
    pub shared_monitor_noreply_hint: &'static str,
    pub shared_monitor_refresh: &'static str,
    pub shared_monitor_none: &'static str,
    pub shared_monitor_recommended: &'static str,
    pub shared_monitor_banner_setup: &'static str,
    pub shared_monitor_configure: &'static str,
    pub ws_monitor_setup_hint: &'static str,
    pub corners: &'static str,
    pub file_items: &'static str,
    pub file_confirm_title: &'static str,
    pub file_confirm_desc: &'static str,
    pub file_edge_drop_title: &'static str,
    pub file_edge_drop_desc: &'static str,
    pub file_landing: &'static str,
    pub file_destination: &'static str,
    pub file_downloads: &'static str,
    pub file_desktop: &'static str,
    pub file_choose: &'static str,
    pub file_continuous: &'static str,
    pub file_ready_drag: &'static str,
    pub file_pending_drag: &'static str,
    pub file_hold: &'static str,
    pub file_lazy: &'static str,
    pub file_deferred: &'static str,
    pub file_early: &'static str,
    pub file_app: &'static str,
    pub file_stage: &'static str,
    pub file_empty: &'static str,
    pub file_files: &'static str,
    pub file_drop: &'static str,
    pub file_resend: &'static str,
    pub file_pick: &'static str,
    pub file_folder: &'static str,
    pub file_paste: &'static str,
    pub file_accept: &'static str,
    pub file_preparing: &'static str,
    pub file_waiting: &'static str,
    pub file_incoming: &'static str,
    pub file_sending: &'static str,
    pub file_receiving: &'static str,
    pub file_verifying: &'static str,
    pub file_done: &'static str,
    pub file_failed: &'static str,
    pub file_copied: &'static str,
    pub file_copy: &'static str,
    pub file_reveal: &'static str,
    pub file_dismiss: &'static str,
    pub island_title: &'static str,
    pub island_desc: &'static str,
    pub island_enabled_title: &'static str,
    pub island_enabled_desc: &'static str,
    pub island_preview_title: &'static str,
    pub island_preview_desc: &'static str,
    pub island_dest_title: &'static str,
    pub island_show: &'static str,
    pub island_hide: &'static str,
    pub island_no_peers: &'static str,
    pub island_drop_to: &'static str,
    pub island_release_to: &'static str,
    pub island_shortcut_label: &'static str,
    pub island_shortcut_record: &'static str,
    pub island_shortcut_none: &'static str,
    pub island_shortcut_reset: &'static str,
    pub island_shortcut_clear: &'static str,
    pub island_shortcut_conflict: &'static str,
    pub island_audio_here: &'static str,
    pub island_audio_on: &'static str,
    pub island_audio_reset: &'static str,
    pub island_switch_screen: &'static str,
    pub island_lock_all: &'static str,
    pub island_locked_feedback: &'static str,
    pub island_pause: &'static str,
    pub island_resume: &'static str,
    pub island_paused_feedback: &'static str,
    pub island_resumed_feedback: &'static str,
    pub island_screen_switched: &'static str,
    pub island_auto_hide_title: &'static str,
    pub island_auto_hide_desc: &'static str,
    pub island_auto_hide_10s: &'static str,
    pub island_auto_hide_30s: &'static str,
    pub island_auto_hide_60s: &'static str,
    pub island_auto_hide_never: &'static str,
    pub island_audio_live_title: &'static str,
    pub island_audio_live_desc: &'static str,
    pub island_shelf_title: &'static str,
    pub island_shelf_desc: &'static str,
    pub island_shelf_drop: &'static str,
    pub island_shelf_release: &'static str,
    pub island_shelf_empty: &'static str,
    pub island_shelf_clear: &'static str,
    pub island_shelf_send: &'static str,
    pub island_shelf_sent: &'static str,
    pub island_media_play_pause: &'static str,
    pub tip_shared_monitor: &'static str,
    pub tip_kvm_auto_relay: &'static str,
    pub tip_audio_hub: &'static str,
    pub tip_island_audio_live: &'static str,
    pub tip_island_shelf: &'static str,
    pub tip_edge_drag_drop: &'static str,
    pub tip_switch_shortcut: &'static str,
    pub send_input: &'static str,
    pub peer_blocked: &'static str,
    pub send_hint: &'static str,
    pub receive_input: &'static str,
    pub receive_hint: &'static str,
    pub game: &'static str,
    pub game_hint: &'static str,
    pub game_ready: &'static str,
    pub game_wait: &'static str,
    pub peer_share_paused: &'static str,
    pub peer_keyboard_off: &'static str,
    pub playing: &'static str,
    pub corners_hint: &'static str,
    pub fullscreen: &'static str,
    pub fullscreen_hint: &'static str,
    pub gestures_title: &'static str,
    pub gestures_desc: &'static str,
    pub remap_title: &'static str,
    pub remap_desc: &'static str,
    pub remap_open: &'static str,
    pub remap_modal_hint: &'static str,
    pub remap_preset_caps_esc: &'static str,
    pub remap_pick_source: &'static str,
    pub remap_press_target: &'static str,
    pub remap_click_target: &'static str,
    pub remap_unmapped: &'static str,
    pub remap_pick_on_keyboard: &'static str,
    pub remap_clear_key: &'static str,
    pub remap_empty_summary: &'static str,
    pub remap_scope_cross_os: &'static str,
    pub remap_scope_all_peers: &'static str,
    pub remap_sync_hint_mac: &'static str,
    pub remap_sync_hint_win: &'static str,
    pub remap_reset: &'static str,
    pub remap_remove: &'static str,
    pub speed: &'static str,
    pub invert_scroll_title: &'static str,
    pub invert_scroll_desc: &'static str,
    pub clip: &'static str,
    pub clip_hint: &'static str,
    pub wait_reconnect: &'static str,
    pub clip_wait: &'static str,
    pub clip_on: &'static str,
    pub loss: &'static str,
    pub keyboard_hint: &'static str,
    pub ddc_no_reply: &'static str,
    pub ddc_unknown: &'static str,
    pub ddc_unsupported: &'static str,
    pub port_prefix: &'static str,
    pub ws_local_displays_hint: &'static str,
    pub share_status_active: &'static str,
    pub share_status_idle: &'static str,
    pub share_status_paused: &'static str,

    // Devices page
    pub dev_preparing: &'static str,
    pub dev_paired: &'static str,
    pub dev_nearby: &'static str,
    pub dev_searching_title: &'static str,
    pub dev_searching_line1: &'static str,
    pub dev_searching_line2: &'static str,
    pub dev_footer: &'static str,
    pub dev_scan: &'static str,
    pub dev_connect_ip_title: &'static str,
    pub dev_connect_ip_hint: &'static str,
    pub dev_connect_ip_placeholder: &'static str,
    pub dev_connect_ip_btn: &'static str,
    pub dev_status_offline: &'static str,
    pub dev_status_connecting: &'static str,
    pub dev_status_connected: &'static str,
    pub dev_status_confirm: &'static str,
    pub dev_status_waiting: &'static str,
    pub dev_status_reconnecting: &'static str,
    pub dev_status_nearby: &'static str,
    pub dev_status_update_local: &'static str,
    pub dev_status_update_peer: &'static str,
    pub dev_pair: &'static str,
    pub dev_wake: &'static str,
    pub dev_link_title: &'static str,
    pub dev_link_hint: &'static str,
    pub dev_link_action: &'static str,
    pub dev_cancel: &'static str,
    pub dev_codes_match: &'static str,
    pub dev_unpair: &'static str,
    pub dev_unpair_hint: &'static str,
    pub dev_unpair_confirm: &'static str,

    // Sharing page
    pub guide_try: &'static str,
    pub guide_edge: &'static str,
    pub guide_more: &'static str,
    pub remove_rules: &'static str,
    pub choose_peer: &'static str,
    pub copy_now: &'static str,
    pub copy_pointer: &'static str,
    pub more_peer_actions: &'static str,
    pub peer_groups: [&'static str; 3],
    pub directory: [&'static str; 10],
    pub place_peer: &'static str,
    pub history_hint: &'static str,
    pub scope_all: &'static str,
    pub settings_search: &'static str,
    pub no_results: &'static str,
    pub file_active: &'static str,
    pub file_attention: &'static str,
    pub file_finished: &'static str,
    pub sharing_subtitle: &'static str,
    pub sharing_section_input: &'static str,
    pub sharing_section_crossing: &'static str,
    pub sharing_section_sync: &'static str,
    pub sharing_edge_title: &'static str,
    pub sharing_edge_desc: &'static str,
    pub sharing_rate_title: &'static str,
    pub sharing_rate_desc: &'static str,
    pub mac_shortcuts_title: &'static str,
    pub mac_shortcuts_desc: &'static str,
    pub switch_shortcut_title: &'static str,
    pub switch_shortcut_desc: &'static str,
    pub locate_cursor_title: &'static str,
    pub locate_cursor_desc: &'static str,
    pub locate_cursor_shortcut_title: &'static str,
    pub locate_cursor_shortcut_desc: &'static str,
    pub kvm_shortcut_title: &'static str,
    pub kvm_shortcut_desc: &'static str,
    pub kvm_auto_relay_title: &'static str,
    pub kvm_auto_relay_desc: &'static str,
    pub audio_wait_peer: &'static str,
    pub audio_peer_unsupported: &'static str,
    pub audio_volume_title: &'static str,
    pub audio_mute: &'static str,
    pub audio_unmute: &'static str,
    pub audio_send_title: &'static str,
    pub audio_send_desc: &'static str,
    pub audio_sending_active: &'static str,
    pub audio_send_waiting: &'static str,
    pub audio_local_unsupported: &'static str,
    pub audio_error_prefix: &'static str,
    pub audio_mode_title: &'static str,
    pub audio_mode_opus: &'static str,
    pub audio_mode_pcm: &'static str,
    pub audio_ws_this_device: &'static str,
    pub audio_mute_local_title: &'static str,
    pub audio_mute_local_desc: &'static str,
    pub ws_monitors: &'static str,
    pub ws_audio: &'static str,
    pub ws_playing: &'static str,
    pub ws_muted: &'static str,
    pub ws_audio_idle: &'static str,
    pub audio_hub_title: &'static str,
    pub audio_all_here: &'static str,
    pub audio_per_device: &'static str,
    pub audio_reset_all: &'static str,
    pub sharing_kb_title: &'static str,

    // General page
    pub gen_subtitle: &'static str,
    pub gen_section_updates: &'static str,
    pub gen_section_appearance: &'static str,
    pub gen_theme_title: &'static str,
    pub gen_theme_desc: &'static str,
    pub gen_theme_system: &'static str,
    pub gen_theme_light: &'static str,
    pub gen_theme_dark: &'static str,
    pub gen_lang_title: &'static str,
    pub gen_lang_desc: &'static str,
    pub gen_lang_auto: &'static str,
    pub gen_section_startup: &'static str,
    pub gen_login_title: &'static str,
    pub gen_login_desc: &'static str,
    pub gen_login_unavail: &'static str,
    pub gen_service_title: &'static str,
    pub gen_service_desc: &'static str,
    pub gen_service_failed: &'static str,
    pub gen_tray_desc: &'static str,
    pub gen_section_diag: &'static str,
    pub gen_mdns_title: &'static str,
    pub gen_running: &'static str,
    pub gen_devices_title: &'static str,
    pub gen_perm_title: &'static str,
    pub gen_attention: &'static str,
    pub gen_github_title: &'static str,
    pub gen_github_desc: &'static str,
    pub gen_github_star_cta: &'static str,
    pub gen_github_feedback: &'static str,
    pub gen_website: &'static str,
    pub gen_qq_group_title: &'static str,
    pub gen_qq_group_desc: &'static str,
    pub gen_qq_group_copy: &'static str,
    pub gen_qq_group_copied: &'static str,
    pub gen_qq_group_join: &'static str,
    pub clip_mode_title: &'static str,
    pub clip_mode_desc: &'static str,
    pub clip_mode_auto: &'static str,
    pub clip_mode_independent: &'static str,
    pub clip_paste_shortcut_title: &'static str,
    pub clip_paste_shortcut_desc: &'static str,
    pub island_remote_clip: &'static str,
    pub island_clip_copy: &'static str,
    pub island_clip_plain: &'static str,
    pub island_clip_as_file: &'static str,
    pub island_clip_copied: &'static str,
    pub island_clip_image: &'static str,
    pub clip_exclude_title: &'static str,
    pub clip_exclude_desc: &'static str,
    pub clip_exclude_add: &'static str,
    pub clip_exclude_remove: &'static str,
    pub edge_double_bump: &'static str,
    pub edge_delay_title: &'static str,
    pub edge_delay_desc: &'static str,
    pub edge_delay_instant: &'static str,
    pub edge_mod_title: &'static str,
    pub edge_mod_desc: &'static str,
    pub edge_mod_none: &'static str,
    pub fullscreen_allow_title: &'static str,
    pub fullscreen_allow_desc: &'static str,
    pub fullscreen_allow_add: &'static str,
    pub fullscreen_allow_remove: &'static str,
    pub peer_shortcut_title: &'static str,
    pub peer_shortcut_desc: &'static str,
    pub net_chart_title: &'static str,
    pub net_chart_rtt: &'static str,
    pub net_chart_jitter: &'static str,
    pub net_chart_rate: &'static str,
    pub net_chart_retention: &'static str,
    pub net_chart_retain_live: &'static str,
    pub net_chart_retain_1d: &'static str,
    pub net_chart_retain_7d: &'static str,
    pub net_chart_retain_30d: &'static str,
    pub net_chart_range_5m: &'static str,
    pub net_chart_range_1h: &'static str,
    pub net_chart_range_24h: &'static str,
    pub net_chart_range_7d: &'static str,
    pub net_chart_range_30d: &'static str,
    pub net_chart_min: &'static str,
    pub net_chart_avg: &'static str,
    pub net_chart_peak: &'static str,
    pub net_chart_empty: &'static str,
    pub net_chart_clear: &'static str,
    pub net_chart_close: &'static str,
}

pub fn strings(lang: Lang) -> &'static Strings {
    match lang {
        Lang::En => &en::STRINGS,
        Lang::ZhHans => &zh_hans::STRINGS,
        Lang::ZhHant => &zh_hant::STRINGS,
        Lang::Ja => &ja::STRINGS,
        Lang::Ko => &ko::STRINGS,
    }
}

impl Strings {
    pub fn input_issue(&self, stage: &rikka_session::InputFailure) -> &'static str {
        use rikka_session::InputFailure::*;
        self.input_issues[match stage {
            Permission => 0,
            Display => 1,
            Handshake => 2,
            Capture => 3,
            Injection => 4,
            Transport => 5,
            Ended | Worker => 6,
            IncompatibleProtocol => 7,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_system_locales_accurately() {
        assert_eq!(
            resolve(LanguagePref::System, Locale::parse("zh-Hans-CN").unwrap()),
            Lang::ZhHans
        );
        assert_eq!(
            resolve(LanguagePref::System, Locale::parse("zh-Hant-TW").unwrap()),
            Lang::ZhHant
        );
        assert_eq!(
            resolve(LanguagePref::System, Locale::parse("zh-Hans-HK").unwrap()),
            Lang::ZhHans
        );
        assert_eq!(
            resolve(LanguagePref::System, Locale::parse("zh-HK").unwrap()),
            Lang::ZhHant
        );
        assert_eq!(
            resolve(LanguagePref::System, Locale::parse("ja-JP").unwrap()),
            Lang::Ja
        );
        assert_eq!(
            resolve(LanguagePref::System, Locale::parse("ko-KR").unwrap()),
            Lang::Ko
        );
        assert_eq!(
            resolve(LanguagePref::System, Locale::parse("en-US").unwrap()),
            Lang::En
        );
        assert_eq!(
            resolve(LanguagePref::System, Locale::parse("fr-FR").unwrap()),
            Lang::En
        );
        assert_eq!(
            resolve(LanguagePref::Ja, Locale::parse("en-US").unwrap()),
            Lang::Ja
        );
    }

    #[test]
    fn common_failures_have_distinct_translations() {
        use rikka_session::SessionNotice::*;
        for notice in [
            InvalidAddress,
            DirectConnectionFailed,
            PairingEnded,
            WorkspaceNotSaved,
            CliNotSaved,
            DiagnosticsNotSaved,
            LanguageNotSaved,
        ] {
            let mut translations = std::collections::HashSet::new();
            for lang in [Lang::En, Lang::ZhHans, Lang::ZhHant, Lang::Ja, Lang::Ko] {
                let text = (strings(lang).notice)(notice);
                assert!(!text.trim().is_empty(), "empty {notice:?} in {lang:?}");
                assert!(
                    translations.insert(text),
                    "duplicate {notice:?} in {lang:?}"
                );
            }
        }
    }

    #[test]
    fn all_five_locales_provide_non_empty_core_copy() {
        for lang in [Lang::En, Lang::ZhHans, Lang::ZhHant, Lang::Ja, Lang::Ko] {
            let t = strings(lang);
            for label in [
                t.nav_workspace,
                t.nav_devices,
                t.nav_sharing,
                t.nav_general,
                t.tray_open,
                t.tray_quit,
                t.service_stopped,
                t.paused_all,
                t.resume_all,
                t.menu_edit,
                t.menu_view,
                t.menu_window,
                t.cli_title,
                t.cli_hint,
                t.cli_error,
                t.diag_verbose,
                t.diag_verbose_hint,
                t.file_reveal,
            ] {
                assert!(!label.trim().is_empty(), "empty label in {lang:?}");
            }
        }
    }

    #[test]
    fn newer_copy_is_translated_not_copied_from_english() {
        let en = strings(Lang::En);
        for lang in [Lang::ZhHans, Lang::ZhHant, Lang::Ja, Lang::Ko] {
            let t = strings(lang);
            for (name, english, local) in [
                ("menu_edit", en.menu_edit, t.menu_edit),
                ("menu_view", en.menu_view, t.menu_view),
                ("menu_window", en.menu_window, t.menu_window),
                ("cli_title", en.cli_title, t.cli_title),
                ("cli_hint", en.cli_hint, t.cli_hint),
                ("cli_error", en.cli_error, t.cli_error),
                ("diag_verbose", en.diag_verbose, t.diag_verbose),
                (
                    "diag_verbose_hint",
                    en.diag_verbose_hint,
                    t.diag_verbose_hint,
                ),
                ("file_reveal", en.file_reveal, t.file_reveal),
                (
                    "kvm_shortcut_title",
                    en.kvm_shortcut_title,
                    t.kvm_shortcut_title,
                ),
                (
                    "kvm_shortcut_desc",
                    en.kvm_shortcut_desc,
                    t.kvm_shortcut_desc,
                ),
                (
                    "kvm_auto_relay_title",
                    en.kvm_auto_relay_title,
                    t.kvm_auto_relay_title,
                ),
                (
                    "kvm_auto_relay_desc",
                    en.kvm_auto_relay_desc,
                    t.kvm_auto_relay_desc,
                ),
                ("audio_hub_title", en.audio_hub_title, t.audio_hub_title),
                ("audio_all_here", en.audio_all_here, t.audio_all_here),
                ("audio_per_device", en.audio_per_device, t.audio_per_device),
                ("audio_reset_all", en.audio_reset_all, t.audio_reset_all),
                (
                    "setup_permissions",
                    en.setup_permissions,
                    t.setup_permissions,
                ),
                ("current_input", en.current_input, t.current_input),
                ("displays_unit", en.displays_unit, t.displays_unit),
                (
                    "auto_switch_short",
                    en.auto_switch_short,
                    t.auto_switch_short,
                ),
                (
                    "auto_target_layout",
                    en.auto_target_layout,
                    t.auto_target_layout,
                ),
                ("audio_send_title", en.audio_send_title, t.audio_send_title),
                (
                    "audio_volume_title",
                    en.audio_volume_title,
                    t.audio_volume_title,
                ),
                ("audio_mute", en.audio_mute, t.audio_mute),
                ("port_prefix", en.port_prefix, t.port_prefix),
                (
                    "sharing_section_crossing",
                    en.sharing_section_crossing,
                    t.sharing_section_crossing,
                ),
                (
                    "sharing_section_sync",
                    en.sharing_section_sync,
                    t.sharing_section_sync,
                ),
                (
                    "remap_scope_cross_os",
                    en.remap_scope_cross_os,
                    t.remap_scope_cross_os,
                ),
                (
                    "remap_scope_all_peers",
                    en.remap_scope_all_peers,
                    t.remap_scope_all_peers,
                ),
                (
                    "remap_sync_hint_mac",
                    en.remap_sync_hint_mac,
                    t.remap_sync_hint_mac,
                ),
                (
                    "remap_sync_hint_win",
                    en.remap_sync_hint_win,
                    t.remap_sync_hint_win,
                ),
                (
                    "invert_scroll_title",
                    en.invert_scroll_title,
                    t.invert_scroll_title,
                ),
            ] {
                assert_ne!(english, local, "{name} is untranslated in {lang:?}");
            }
        }
    }
}
