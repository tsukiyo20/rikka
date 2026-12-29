mod diagnostics;
#[cfg(target_os = "macos")]
mod dock;
pub mod elevated;
mod i18n;
pub mod logging;
mod monitors;
mod pages;
pub mod paste_menu;
mod power;
pub mod service;
mod theme;
mod tray;
mod ui;
pub mod updates;

use nsh_base::title_bar;
use nsh_core::{
    desktop::{
        TitleBarStyle,
        window::{TitleBarOptions, WindowAttributes},
    },
    element::{
        desktop::{self, window as app_window},
        set_color_scheme,
    },
    platform::Appearance,
    prelude::*,
};
#[cfg(all(target_os = "macos", feature = "mac-split"))]
pub mod split;
use rikka_session::DisplayInfo;
use rikka_session::{Command, Snapshot, State, ThemeMode};
#[cfg(all(target_os = "macos", feature = "mac-split"))]
use split::{CORE, Proxy as Client};
use std::sync::{Arc, OnceLock};
use ui::*;
#[cfg(not(all(target_os = "macos", feature = "mac-split")))]
use {CLIENT as CORE, rikka_session::Client};

static CLIENT: OnceLock<Client> = OnceLock::new();

pub fn start_network() {
    #[cfg(target_os = "macos")]
    dock::observe_launch();
    let client = CORE.get_or_init(|| {
        #[cfg(all(target_os = "macos", feature = "release-updates"))]
        let updated = updates::recovery::just_installed();
        #[cfg(not(all(target_os = "macos", feature = "release-updates")))]
        let updated = false;
        rikka_session::Client::with_app_version(monitors::ddc, updated, env!("CARGO_PKG_VERSION"))
    });
    power::init(client);
}

#[cfg(target_os = "macos")]
pub fn probe_idle() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let s = CORE.get().unwrap().snapshot();
        assert!(s.ready && s.discovery_running && !s.service_stopped && s.devices.is_empty());
        eprintln!("P0_READY");
    });
}

pub fn stop_network() {
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    if let Some(c) = CORE.get() {
        split::stop(c);
        return;
    }
    if let Some(c) = CLIENT.get() {
        c.stop()
    }
}

fn make_dispatch(state: Signal<Snapshot>) -> pages::devices::Dispatcher {
    Arc::new(move |command: Command| {
        if let Some(c) = CLIENT.get() {
            c.send(command);
            return;
        }
        #[cfg(all(target_os = "macos", feature = "mac-split"))]
        if let Some(c) = CORE.get() {
            c.send(command);
            return;
        }
        state.update(|s| match command {
            Command::SetThemeMode(mode) => s.theme_mode = mode,
            Command::SetVerboseInput(on) => s.verbose_input = on,
            Command::SetLanguage(lang) => s.language = lang,
            Command::ReportLocalDisplays(displays) => s.local_displays = displays,
            Command::SetAllPaused(v) => s.options.all_paused = v,
            Command::SetShareEnabled(enabled) => s.share_enabled = enabled,
            Command::SetHideOffline(hide) => s.hide_offline = hide,
            Command::SetIslandShortcut(shortcut) => s.options.island_shortcut = shortcut,
            Command::SetKvmShortcut(shortcut) => s.options.kvm_shortcut = shortcut,
            Command::SetKvmAutoRelay(on) => s.options.kvm_auto_relay = on,
            Command::SetAudioReceive(id, true) => {
                s.options.audio_receive.insert(id);
            }
            Command::SetAudioReceive(id, false) => {
                s.options.audio_receive.remove(&id);
            }
            Command::SetAudioAllowSend(id, true) => {
                s.options.audio_allow_send.insert(id);
            }
            Command::SetAudioAllowSend(id, false) => {
                s.options.audio_allow_send.remove(&id);
            }
            Command::SetAudioVolume(id, vol) => {
                s.options.audio_volume.insert(id, vol);
            }
            Command::SetAudioMuted(id, true) => {
                s.options.audio_muted.insert(id);
            }
            Command::SetAudioMuted(id, false) => {
                s.options.audio_muted.remove(&id);
            }
            _ => {}
        });
    })
}

fn main_window_attributes() -> WindowAttributes {
    let mut tb = TitleBarOptions::default();
    tb.style = TitleBarStyle::Hidden;
    tb.height = Some(px(38.));
    let mut attrs = WindowAttributes::default();
    attrs.backdrop = Some(nsh_core::desktop::window::Backdrop::Sidebar);
    attrs.title_bar = Some(tb);
    attrs.min_size = Some(Some(size(px(740.), px(520.))));
    attrs
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Workspace,
    Devices,
    Sharing,
    Files,
    General,
}

impl Tab {
    fn top_index(self) -> Option<usize> {
        match self {
            Self::Workspace => Some(0),
            Self::Devices => Some(1),
            Self::Sharing => Some(2),
            Self::Files => Some(3),
            Self::General => None,
        }
    }
}

#[native_module("rikka/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    let background = owns_background();
    let active_tab = signal(Tab::Workspace);
    let guide_open = signal(false);
    let onboarding = signal(CLIENT.get().is_some());
    let recovery = signal(false);
    #[cfg(target_os = "macos")]
    let initially_open = if cfg!(feature = "mac-split") {
        !background
    } else if option_env!("RIKKA_P0").is_some() {
        std::env::var("P0_MODE").as_deref() == Ok("warm")
    } else {
        !dock::launched_at_login()
    };
    #[cfg(not(target_os = "macos"))]
    let initially_open = true;
    let window_open = signal(initially_open);
    if option_env!("RIKKA_P0").is_some() && !cfg!(feature = "mac-split") {
        eprintln!("P0_NSH");
        if initially_open {
            spawn(async move {
                nsh_core::element::timer(std::time::Duration::from_secs(3)).await;
                window_open.set(false);
                eprintln!("P0_CLOSED");
            });
        }
    }
    #[cfg(target_os = "macos")]
    effect(move || dock::set_visible(window_open.get()));
    let main_window = std::rc::Rc::new(std::cell::RefCell::new(None::<desktop::WindowRef>));
    let state = signal(
        CLIENT
            .get()
            .map(Client::snapshot)
            .or_else(|| CORE.get().map(rikka_session::Client::snapshot))
            .unwrap_or_else(|| Snapshot {
                os: std::env::consts::OS.to_owned(),
                ..Snapshot::default()
            }),
    );
    let dispatch = make_dispatch(state);
    if background {
        pages::files::install_edges(state, dispatch.clone());
    }

    let reopen_window = {
        let main_window = main_window.clone();
        move || {
            #[cfg(all(target_os = "macos", feature = "mac-split"))]
            if background {
                split::shell::show(split::shell::Page::Open);
                return;
            }
            window_open.set(true);
            if let Some(win) = main_window.borrow().as_ref() {
                win.show();
                win.focus();
            }
        }
    };
    let show_files = {
        let reopen_window = reopen_window.clone();
        move || {
            #[cfg(all(target_os = "macos", feature = "mac-split"))]
            if background {
                split::shell::show(split::shell::Page::Files);
                return;
            }
            active_tab.set(Tab::Files);
            reopen_window();
        }
    };
    let show_devices = {
        let reopen_window = reopen_window.clone();
        move || {
            #[cfg(all(target_os = "macos", feature = "mac-split"))]
            if background {
                split::shell::show(split::shell::Page::Devices);
                return;
            }
            active_tab.set(Tab::Devices);
            reopen_window();
        }
    };
    let island = pages::files::install_island(state, dispatch.clone(), show_devices);
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    split::shell::bind(island, active_tab);
    if background {
        {
            let switch_dispatch = dispatch.clone();
            let switch_shortcut =
                computed(move || state.with(|s| s.options.switch_shortcut.clone()));
            effect(move || {
                let binding = switch_shortcut.get();
                if option_env!("RIKKA_P0").is_some() || binding.is_empty() {
                    return;
                }
                let send = switch_dispatch.clone();
                drop(desktop::register_global_shortcut(&binding, move || {
                    send(Command::SwitchNextPeer)
                }));
            });
        }
        {
            let kvm_dispatch = dispatch.clone();
            let kvm_shortcut = computed(move || state.with(|s| s.options.kvm_shortcut.clone()));
            effect(move || {
                let binding = kvm_shortcut.get();
                if option_env!("RIKKA_P0").is_some() || binding.is_empty() {
                    return;
                }
                let send = kvm_dispatch.clone();
                drop(desktop::register_global_shortcut(&binding, move || {
                    send(Command::CycleKvm(None))
                }));
            });
        }
        tray::install(
            state,
            dispatch.clone(),
            island,
            reopen_window.clone(),
            show_files,
            {
                let reopen = reopen_window.clone();
                move || {
                    #[cfg(all(target_os = "macos", feature = "mac-split"))]
                    if background {
                        split::shell::show(split::shell::Page::General);
                        return;
                    }
                    active_tab.set(Tab::General);
                    reopen();
                }
            },
        );
    } else {
        desktop::set_quit_mode(nsh_core::desktop::QuitMode::Explicit);
        desktop::on_reopen(reopen_window.clone());
    }
    desktop::on_quit_request(|| {
        stop_network();
        desktop::quit();
    });

    let last_appearance = std::cell::Cell::new(None);
    effect(move || {
        let (show, rec, appearance) = state.with(|snapshot| {
            diagnostics::observe(snapshot);
            let show =
                (!snapshot.ready && CLIENT.get().is_some()) || pages::setup::first_run(snapshot);
            let appearance = match snapshot.theme_mode {
                ThemeMode::System => Appearance::System,
                ThemeMode::Light => Appearance::Light,
                ThemeMode::Dark => Appearance::Dark,
            };
            (show, snapshot.recovery, appearance)
        });
        if onboarding.get_untracked() != show {
            onboarding.set(show);
        }
        if recovery.get_untracked() != rec {
            recovery.set(rec);
        }
        if last_appearance.get() != Some(appearance) {
            last_appearance.set(Some(appearance));
            set_color_scheme(appearance);
        }
    });

    #[cfg(feature = "release-updates")]
    {
        if background {
            updates::schedule::install(state);
        }
        #[cfg(all(target_os = "macos", feature = "mac-split"))]
        if !background {
            updates::schedule::install_remote();
        }
        let checked = signal(false);
        effect(move || {
            if checked.get_untracked() {
                return;
            }
            let check_info = state.with(|s| s.ready.then_some((s.beta_updates, s.language)));
            if let Some((beta, language)) = check_info {
                checked.set(true);
                if background {
                    updates::check(true, beta, i18n::current(language));
                }
                #[cfg(all(target_os = "macos", feature = "mac-split"))]
                if !background {
                    updates::recovery::interrupted();
                }
            }
        });
    }

    if background {
        let display_dispatch = dispatch.clone();
        effect(move || {
            let displays: Vec<DisplayInfo> = desktop::displays()
                .into_iter()
                .enumerate()
                .map(|(i, d)| DisplayInfo {
                    probe: Default::default(),
                    id: format!("{:?}", d.id),
                    name: if d.name.is_empty() {
                        format!("Display {}", i + 1)
                    } else {
                        d.name
                    },
                    x: d.bounds.origin.x.0.round() as i32,
                    y: d.bounds.origin.y.0.round() as i32,
                    width: d.bounds.size.width.0.round().max(32.0) as i32,
                    height: d.bounds.size.height.0.round().max(32.0) as i32,
                    scale: d.scale_factor,
                    primary: d.primary,
                    hidden: false,
                })
                .collect();
            #[cfg(windows)]
            let displays = {
                let mut physical = displays;
                if !native_windows_bounds(&mut physical) {
                    physical.clear();
                }
                physical
            };
            display_dispatch(Command::ReportLocalDisplays(displays));
            monitors::refresh();
        });
    }
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    let source = split::Source::get();
    #[cfg(not(all(target_os = "macos", feature = "mac-split")))]
    let source = CLIENT.get().cloned();
    if let Some(mut client) = source {
        spawn(async move {
            let mut switching = false;
            let mut seen_incoming = std::collections::BTreeMap::<String, u64>::new();
            let mut active_since =
                std::collections::BTreeMap::<String, (u64, std::time::Instant)>::new();
            while let Some(value) = client.changed().await {
                if !background {
                    state.set(value);
                    continue;
                }
                let pending = value.switch_status == rikka_session::SwitchStatus::Pending;
                let joined = state.with_untracked(|old| {
                    value.diagnostics.iter().any(|(id, d)| {
                        old.diagnostics
                            .get(id)
                            .is_none_or(|previous| previous.generation != d.generation)
                    })
                });
                let ownership_changed = state.with_untracked(|old| {
                    value.panels.iter().any(|(id, plan)| {
                        old.panels.get(id).is_some_and(|prev| {
                            prev.links.len() == plan.links.len()
                                && prev.links.iter().zip(&plan.links).any(|(a, b)| {
                                    a.on_peer != b.on_peer || a.elsewhere != b.elsewhere
                                })
                        })
                    })
                });
                if (switching || joined || ownership_changed) && !pending {
                    monitors::refresh();
                }
                switching = pending;
                if value
                    .devices
                    .iter()
                    .any(|d| matches!(d.state, State::Confirm(..)))
                {
                    #[cfg(all(target_os = "macos", feature = "mac-split"))]
                    if !state.with_untracked(|old| {
                        old.devices
                            .iter()
                            .any(|d| matches!(d.state, State::Confirm(..)))
                    }) {
                        split::shell::show(split::shell::Page::Devices);
                    }
                    #[cfg(not(all(target_os = "macos", feature = "mac-split")))]
                    {
                        active_tab.set(Tab::Devices);
                        reopen_window();
                    }
                }
                let mut open_confirm = false;
                let mut open_received = false;
                seen_incoming.retain(|id, n| {
                    value.transfers.get(id).is_some_and(|f| {
                        f.number == *n
                            && (f.phase == rikka_session::FilePhase::Incoming
                                || (f.phase == rikka_session::FilePhase::Done
                                    && !f.received.is_empty()))
                    })
                });
                for (id, f) in &value.transfers {
                    if !f.native_drop
                        && !f.incoming_copy
                        && seen_incoming.get(id) != Some(&f.number)
                    {
                        if f.phase == rikka_session::FilePhase::Incoming {
                            seen_incoming.insert(id.clone(), f.number);
                            open_confirm = true;
                        } else if f.phase == rikka_session::FilePhase::Done
                            && !f.received.is_empty()
                        {
                            seen_incoming.insert(id.clone(), f.number);
                            open_received = true;
                        }
                    }
                }
                // Track transfers actively moving bytes so large (>2s) transfers
                // surface a progress bar on the island and auto-close when done.
                let now = std::time::Instant::now();
                active_since.retain(|id, (num, _)| {
                    value.transfers.get(id).is_some_and(|f| {
                        f.number == *num
                            && matches!(
                                f.phase,
                                rikka_session::FilePhase::Sending
                                    | rikka_session::FilePhase::Receiving
                            )
                    })
                });
                let mut long_transfer = false;
                for (id, f) in &value.transfers {
                    if matches!(
                        f.phase,
                        rikka_session::FilePhase::Sending | rikka_session::FilePhase::Receiving
                    ) {
                        let entry = active_since.entry(id.clone()).or_insert((f.number, now));
                        if entry.0 != f.number {
                            *entry = (f.number, now);
                        }
                        if now.duration_since(entry.1) >= std::time::Duration::from_secs(2) {
                            long_transfer = true;
                        }
                    }
                }
                if open_confirm {
                    island.open();
                } else if open_received {
                    island.open_auto_dismiss(state);
                } else if long_transfer {
                    island.open_progress();
                } else if active_since.is_empty() {
                    island.close_if_progress();
                }
                if !value.screen_locked
                    && value.lock_results.values().any(|v| {
                        !matches!(
                            v,
                            rikka_session::LockResult::Pending
                                | rikka_session::LockResult::Confirmed
                        )
                    })
                    && state.with_untracked(|old| {
                        old.screen_locked || old.lock_results != value.lock_results
                    })
                {
                    reopen_window();
                }
                #[cfg(all(target_os = "macos", feature = "mac-split"))]
                if value.recovery && !state.with_untracked(|old| old.recovery) {
                    reopen_window();
                }
                if (value.permissions_unsaved || value.review_permissions)
                    && state
                        .with_untracked(|old| !old.permissions_unsaved && !old.review_permissions)
                {
                    reopen_window();
                }
                state.set(value)
            }
            state.update(|s| s.service_stopped = true);
            #[cfg(all(target_os = "macos", feature = "mac-split"))]
            if background {
                reopen_window();
            }
        });
    }

    let main_window_close = main_window.clone();
    let main_window_content = main_window;
    app_window()
        .id("main")
        .default_size(size(px(960.), px(720.)))
        .restore_bounds(true)
        .attributes(main_window_attributes())
        .open(window_open)
        .on_open_change(move |ev| {
            if !ev.open {
                #[cfg(all(target_os = "macos", feature = "mac-split"))]
                if CLIENT.get().is_some() {
                    if !split::can_close() {
                        // Keep consent and installation progress reachable.
                        desktop::main_window().show();
                        return;
                    }
                    split::begin_close();
                    // The entire UI is exiting. Do not also unmount the
                    // window while its native close callback is running.
                    desktop::quit();
                    return;
                }
                *main_window_close.borrow_mut() = None;
            }
            window_open.set(ev.open);
        })
        .content(move || {
            let dispatch = dispatch.clone();
            let win = desktop::current_window();
            *main_window_content.borrow_mut() = Some(win.clone());
            let last_ddc_refresh = std::cell::Cell::new(None::<std::time::Instant>);
            win.on_focus_change(move |focused| {
                if focused
                    && state.with_untracked(|s| {
                        !s.local_displays.is_empty()
                            && s.switch_status != rikka_session::SwitchStatus::Pending
                    })
                {
                    let now = std::time::Instant::now();
                    let due = last_ddc_refresh.get().is_none_or(|prev| {
                        now.duration_since(prev) >= std::time::Duration::from_secs(3)
                    });
                    if due {
                        last_ddc_refresh.set(Some(now));
                        monitors::refresh();
                    }
                }
            });
            let nav_key = computed(move || {
                state.with(|s| (i18n::current(s.language), pages::files::pending(s)))
            });
            let lang_key = computed(move || state.with(|s| i18n::current(s.language)));
            effect(move || {
                use nsh_core::{desktop::MenuRole, element::desktop::MenuItem};
                let t = i18n::strings(lang_key.get());
                let mut app_items = vec![
                    MenuItem::role(MenuRole::About),
                    MenuItem::separator(),
                    MenuItem::new(t.nav_general)
                        .shortcut("cmd+,")
                        .on_select(move || {
                            active_tab.set(Tab::General);
                            desktop::current_window().show();
                            desktop::current_window().focus();
                        }),
                ];
                #[cfg(target_os = "macos")]
                {
                    app_items.push(MenuItem::separator());
                    app_items.push(MenuItem::role(MenuRole::Hide));
                    app_items.push(MenuItem::role(MenuRole::HideOthers));
                    app_items.push(MenuItem::role(MenuRole::ShowAll));
                }
                app_items.push(MenuItem::separator());
                app_items.push(MenuItem::role(MenuRole::Quit));
                desktop::set_application_menu(vec![
                    MenuItem::submenu("Rikka", app_items),
                    MenuItem::submenu(
                        t.menu_edit,
                        vec![
                            MenuItem::role(MenuRole::Undo),
                            MenuItem::role(MenuRole::Redo),
                            MenuItem::separator(),
                            MenuItem::role(MenuRole::Cut),
                            MenuItem::role(MenuRole::Copy),
                            MenuItem::role(MenuRole::Paste),
                            MenuItem::role(MenuRole::SelectAll),
                        ],
                    ),
                    MenuItem::submenu(
                        t.menu_view,
                        vec![
                            MenuItem::new(t.nav_workspace)
                                .shortcut("cmd+1")
                                .on_select(move || active_tab.set(Tab::Workspace)),
                            MenuItem::new(t.nav_devices)
                                .shortcut("cmd+2")
                                .on_select(move || active_tab.set(Tab::Devices)),
                            MenuItem::new(t.nav_sharing)
                                .shortcut("cmd+3")
                                .on_select(move || active_tab.set(Tab::Sharing)),
                            MenuItem::new(t.file_files)
                                .shortcut("cmd+4")
                                .on_select(move || active_tab.set(Tab::Files)),
                            MenuItem::new(t.nav_general)
                                .shortcut("cmd+5")
                                .on_select(move || active_tab.set(Tab::General)),
                        ],
                    ),
                    MenuItem::submenu(
                        t.menu_window,
                        vec![
                            MenuItem::role(MenuRole::Minimize),
                            MenuItem::role(MenuRole::Zoom),
                            MenuItem::separator(),
                            MenuItem::role(MenuRole::Close),
                        ],
                    ),
                ]);
            });
            let access_ok = pages::setup::access_state(dispatch.clone());
            let banner_key = computed(move || {
                state.with(|s| {
                    (
                        i18n::current(s.language),
                        s.ready,
                        s.service_stopped,
                        s.permissions_unsaved,
                        s.review_permissions,
                        s.options.all_paused,
                    )
                })
            });
            let lock_dispatch = dispatch.clone();
            let lock_banner = computed(move || {
                state.with(|s| {
                    let lang = i18n::current(s.language);
                    (
                        lang,
                        crate::tray::lock_messages(s, i18n::strings(lang)),
                        s.lock_results
                            .values()
                            .any(|v| *v == rikka_session::LockResult::Pending),
                    )
                })
            });
            let banner = dispatch.clone();
            let retry_perm_dispatch = dispatch.clone();
            effect(move || {
                let unsaved = state.with(|s| s.permissions_unsaved);
                if unsaved {
                    let send = retry_perm_dispatch.clone();
                    set_timeout(std::time::Duration::from_secs(5), move || {
                        if state.with_untracked(|s| s.permissions_unsaved) {
                            send(Command::RetryPermissions);
                        }
                    });
                }
            });
            let content = dynamic(move || {
                let _ = nsh_core::element::dark();
                let dispatch = dispatch.clone();
                if onboarding.get() && !recovery.get() {
                    return view()
                        .flex_1()
                        .flex_col()
                        .bg(theme::window_bg())
                        .child(title_bar().h(px(38.)))
                        .child(pages::setup::guide(
                            state,
                            dispatch,
                            move || active_tab.set(Tab::Devices),
                            || {},
                        ));
                }
                let pill_y = animated_value(
                    active_tab.get_untracked().top_index().unwrap_or(0) as f32 * 37.,
                );
                let pill_pos =
                    signal(active_tab.get_untracked().top_index().unwrap_or(0) as f32 * 37.);
                let pill_token = signal(0_u64);
                effect(move || {
                    if let Some(idx) = active_tab.get().top_index() {
                        ui::spring_to(pill_y, pill_token, pill_pos, idx as f32 * 37.);
                    }
                });
                let sidebar = view()
                    .w(px(192.))
                    .flex_none()
                    .flex_col()
                    .bg(theme::sidebar_bg())
                    .child(title_bar().h(px(38.)))
                    .child(
                        view()
                            .flex_1()
                            .flex_col()
                            .px(px(12.))
                            .pb(px(14.))
                            .gap(px(5.))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(9.))
                                    .px(px(10.))
                                    .py(px(8.))
                                    .child(glyph(BRAND, 20., theme::ink()))
                                    .child(
                                        text("Rikka")
                                            .text_size(px(17.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme::ink()),
                                    ),
                            )
                            .child(
                                view()
                                    .relative()
                                    .flex_col()
                                    .child(
                                        ui::nav_frosted_pill()
                                            .absolute()
                                            .left(px(0.))
                                            .top(px(0.))
                                            .bind_translate_y(&pill_y)
                                            .transition_opacity()
                                            .duration(140.)
                                            .opacity(move || {
                                                if active_tab.get().top_index().is_some() {
                                                    1.0_f32
                                                } else {
                                                    0.0_f32
                                                }
                                            }),
                                    )
                                    .child(dynamic(move || {
                                        let (lang, pending_files) = nav_key.get();
                                        let t = i18n::strings(lang);
                                        view()
                                            .flex_col()
                                            .gap(px(3.))
                                            .child(nav_badged(
                                                t.nav_workspace,
                                                LAYOUT,
                                                false,
                                                move || active_tab.get() == Tab::Workspace,
                                                move || active_tab.set(Tab::Workspace),
                                            ))
                                            .child(nav_badged(
                                                t.nav_devices,
                                                DEVICES,
                                                false,
                                                move || active_tab.get() == Tab::Devices,
                                                move || active_tab.set(Tab::Devices),
                                            ))
                                            .child(nav_badged(
                                                t.nav_sharing,
                                                SHARING,
                                                false,
                                                move || active_tab.get() == Tab::Sharing,
                                                move || active_tab.set(Tab::Sharing),
                                            ))
                                            .child(nav_badged(
                                                t.file_files,
                                                FILES,
                                                pending_files,
                                                move || active_tab.get() == Tab::Files,
                                                move || active_tab.set(Tab::Files),
                                            ))
                                    })),
                            )
                            .child(view().flex_1())
                            .child(dynamic(move || {
                                let t = i18n::strings(lang_key.get());
                                nav(
                                    t.nav_general,
                                    SLIDERS,
                                    updates::notice().is_some(),
                                    move || active_tab.get() == Tab::General,
                                    move || active_tab.set(Tab::General),
                                )
                            })),
                    );

                let open_devices = move || active_tab.set(Tab::Devices);
                let main_pane = view()
                    .flex_1()
                    .flex_col()
                    .overflow_hidden()
                    .bg(theme::main_pane_bg())
                    .border_l_1()
                    .border_color(theme::main_pane_border())
                    .child(title_bar().h(px(38.)).flex_none())
                    .child(dynamic(move || {
                        if recovery.get() {
                            let s = state.get();
                            return pages::setup::recovery(
                                i18n::strings(i18n::current(s.language)),
                                dispatch.clone(),
                            )
                            .into_element();
                        }
                        match active_tab.get() {
                            Tab::Workspace if guide_open.get() => pages::setup::guide(
                                state,
                                dispatch.clone(),
                                move || {
                                    guide_open.set(false);
                                    open_devices()
                                },
                                move || guide_open.set(false),
                            )
                            .into_element(),
                            Tab::Workspace => {
                                pages::workspace::page(state, dispatch.clone(), open_devices)
                                    .into_element()
                            }
                            Tab::Devices => {
                                pages::devices::page(state, dispatch.clone()).into_element()
                            }
                            Tab::Sharing => {
                                pages::sharing::page(state, dispatch.clone()).into_element()
                            }
                            Tab::Files => pages::files::page(
                                state,
                                dispatch.clone(),
                                Some(island),
                                open_devices,
                                move || active_tab.set(Tab::Sharing),
                            )
                            .into_element(),
                            Tab::General => {
                                pages::general::page(state, dispatch.clone(), move || {
                                    guide_open.set(true);
                                    active_tab.set(Tab::Workspace)
                                })
                                .into_element()
                            }
                        }
                    }));

                view().flex_1().flex_row().child(sidebar).child(main_pane)
            });
            #[cfg(feature = "release-updates")]
            let content = view()
                .flex_1()
                .flex_col()
                .child(content)
                .child(updates::progress::strip())
                .child(updates::recovery::banner(state));
            view()
                .relative()
                .flex_col()
                .flex_1()
                .child(content)
                .child(dynamic(move || {
                    let (
                        lang,
                        ready,
                        service_stopped,
                        permissions_unsaved,
                        review_permissions,
                        all_paused,
                    ) = banner_key.get();
                    let missing_access = cfg!(target_os = "macos") && ready && !access_ok.get();
                    let t = i18n::strings(lang);
                    let dispatch = banner.clone();
                    let mut bar = view()
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .px(px(18.))
                        .py(px(8.))
                        .bg(theme::banner_bg())
                        .border_t_1()
                        .border_color(theme::divider());
                    let message = if service_stopped {
                        t.service_stopped
                    } else if permissions_unsaved {
                        t.unsaved_grants
                    } else if review_permissions {
                        t.review_grants
                    } else if missing_access {
                        t.access_hint
                    } else if all_paused {
                        t.paused_all
                    } else {
                        return view();
                    };
                    bar = bar.child(view().flex_1().child(caption(message)));
                    if service_stopped || review_permissions || permissions_unsaved {
                        bar
                    } else if missing_access {
                        bar.child(action(
                            t.settings,
                            Kind::Primary,
                            pages::setup::open_access_settings,
                        ))
                    } else {
                        bar.child(action(t.resume_all, Kind::Quiet, move || {
                            dispatch(Command::SetAllPaused(false))
                        }))
                    }
                }))
                .child(dynamic(move || {
                    let (lang, messages, pending) = lock_banner.get();
                    if messages.is_empty() {
                        return view();
                    }
                    let mut rows = view().flex_1().flex_col();
                    for msg in messages {
                        rows = rows.child(caption(msg));
                    }
                    let bar = view()
                        .flex_row()
                        .items_center()
                        .px(px(18.))
                        .py(px(8.))
                        .bg(theme::banner_bg())
                        .child(rows);
                    if pending {
                        return bar;
                    }
                    let dismiss = lock_dispatch.clone();
                    bar.child(action(
                        i18n::strings(lang).file_dismiss,
                        Kind::Quiet,
                        move || dismiss(Command::DismissLockResults),
                    ))
                }))
                .child(ui::modal_host())
        })
}

// NSH arranges Win32 displays in logical points. Low-level hooks and the
// virtual desktop use pixels, including negative origins and mixed DPI.
#[cfg(windows)]
fn native_windows_bounds(displays: &mut [DisplayInfo]) -> bool {
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR},
    };
    unsafe extern "system" fn collect(_: HMONITOR, _: HDC, r: *mut RECT, data: isize) -> i32 {
        // SAFETY: EnumDisplayMonitors invokes the callback synchronously with
        // a valid monitor rectangle and our exclusive vector pointer.
        unsafe {
            (*(data as *mut Vec<RECT>)).push(*r);
        }
        1
    }
    let mut rects: Vec<RECT> = Vec::new();
    // SAFETY: the vector outlives enumeration.
    if unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            (&raw mut rects) as isize,
        )
    } == 0
        || rects.len() != displays.len()
    {
        return false;
    }
    // Same primary-first, then left/top ordering as NSH's Windows backend.
    rects.sort_by_key(|r| (r.left != 0 || r.top != 0, r.left, r.top));
    for (d, r) in displays.iter_mut().zip(rects) {
        d.x = r.left;
        d.y = r.top;
        d.width = r.right - r.left;
        d.height = r.bottom - r.top;
        // Preserve Windows scale for motion in logical units.
    }
    true
}

fn owns_background() -> bool {
    #[cfg(all(target_os = "macos", feature = "mac-split"))]
    {
        CLIENT.get().is_none()
    }
    #[cfg(not(all(target_os = "macos", feature = "mac-split")))]
    {
        true
    }
}
