use super::*;
use crate::{Tab, theme, ui};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    All,
    Peer,
}
#[derive(Clone, Copy)]
pub(crate) struct Preferences {
    tab: Signal<Tab>,
    origin: Signal<Tab>,
    pub(crate) display: Signal<bool>,
    pub(crate) tour: Signal<bool>,
    pub(crate) adding: Signal<bool>,
    settling: Signal<Option<std::time::Instant>>,
    pub(crate) managing: Signal<bool>,
    pub(super) selected: Signal<Option<String>>,
    query: Signal<String>,
    index: Signal<usize>,
    heights: Signal<[f32; 9]>,
    scroller: ElementRef,
    display_target: Signal<Option<&'static str>>,
    peer_target: Signal<Option<&'static str>>,
    target: Signal<Option<&'static str>>,
}
fn offset(h: [f32; 9], index: usize) -> f32 {
    h[..index].iter().sum()
}
fn current(h: [f32; 9], y: f32, remaining: f32) -> usize {
    if y <= 0. {
        return 0;
    }
    if remaining <= 1. {
        return 8;
    }
    let mut top = 0.;
    for (i, height) in h.into_iter().enumerate() {
        top += height;
        if top > y + 32. {
            return i;
        }
    }
    8
}
impl Preferences {
    pub(crate) fn new(tab: Signal<Tab>) -> Self {
        Self {
            tab,
            origin: signal(Tab::Workspace),
            display: signal(false),
            tour: signal(false),
            adding: signal(false),
            settling: signal(None),
            managing: signal(false),
            selected: signal(None),
            query: signal(String::new()),
            index: signal(0),
            heights: signal([0.; 9]),
            scroller: element_ref(),
            display_target: signal(None),
            peer_target: signal(None),
            target: signal(None),
        }
    }
    fn close(self) {
        self.selected.set(None);
        self.managing.set(false)
    }
    pub(crate) fn add(self) {
        self.devices();
        self.adding.set(true)
    }
    pub(crate) fn devices(self) {
        self.adding.set(false);
        self.selected.set(None);
        self.managing.set(true)
    }
    pub(crate) fn try_crossing(self) {
        self.close();
        self.tour.set(true);
        self.tab.set(Tab::Workspace)
    }
    pub(crate) fn general(self) {
        self.open(Tab::General, 0)
    }
    pub(crate) fn security(self) {
        self.open(Tab::General, 7)
    }
    pub(crate) fn files(self) {
        self.open(Tab::General, 5)
    }
    pub(crate) fn global(self) {
        self.open(Tab::Sharing, 2)
    }
    fn open(self, tab: Tab, i: usize) {
        self.close();
        self.query.set(String::new());
        let old = self.tab.get_untracked();
        if matches!(old, Tab::Sharing | Tab::General) {
            self.jump(i);
            return;
        }
        self.origin.set(old);
        self.index.set(i);
        self.tab.set(tab)
    }
    pub(crate) fn take_display_target(self) -> Option<&'static str> {
        let target = self.display_target.get_untracked();
        self.display_target.set(None);
        target
    }
    pub(crate) fn peer(self, id: String) {
        self.peer_target.set(None);
        self.selected.set(Some(id))
    }
    fn jump(self, i: usize) {
        self.query.set(String::new());
        self.target.set(None);
        self.index.set(i);
        self.settling
            .set((!nsh_core::element::reduce_motion()).then(std::time::Instant::now));
        self.scroller.scroll_to(
            point(px(0.), px(offset(self.heights.get_untracked(), i))),
            !nsh_core::element::reduce_motion(),
        );
    }
    pub(crate) fn panels(self, state: Signal<Snapshot>, dispatch: Dispatcher) -> impl IntoElement {
        let lang = computed(move || state.with(|s| i18n::current(s.language)));
        dynamic(move || {
            let peer = self.selected.get().is_some();
            let managing = self.managing.get();
            if !peer && !managing {
                return view().into_element();
            }
            let t = i18n::strings(lang.get());
            let back = peer && managing;
            let close = move || {
                if back {
                    self.selected.set(None)
                } else {
                    self.close()
                }
            };
            let (title, body) = if peer {
                provide_context(Finder {
                    content: element_ref(),
                    scroller: element_ref(),
                    target: self.peer_target,
                });
                (
                    t.ws_preferences,
                    super::body(
                        state,
                        dispatch.clone(),
                        move || self.devices(),
                        Scope::Peer,
                        self.selected,
                        None,
                    )
                    .into_element(),
                )
            } else {
                (
                    if self.adding.get() {
                        t.ws_add
                    } else {
                        t.nav_devices
                    },
                    super::super::devices::page(state, dispatch.clone()).into_element(),
                )
            };
            sheet(
                title,
                t.ws_done,
                body,
                move || self.close(),
                back.then_some(t.setup_back),
                close,
            )
        })
    }
    pub(crate) fn directory(self, state: Signal<Snapshot>) -> impl IntoElement {
        let lang = computed(move || state.with(|s| i18n::current(s.language)));
        let y = animated_value(self.index.get_untracked() as f32 * 37.);
        let position = signal(self.index.get_untracked() as f32 * 37.);
        let token = signal(0u64);
        effect(move || ui::spring_to(y, token, position, self.index.get() as f32 * 37.));
        dynamic(move || {
            let t = i18n::strings(lang.get());
            view()
                .w(px(if lang.get() == i18n::Lang::Ja {
                    212.
                } else {
                    192.
                }))
                .flex_none()
                .flex_col()
                .bg(theme::sidebar_bg())
                .child(nsh_base::title_bar().h(px(38.)))
                .child(
                    view()
                        .flex_col()
                        .flex_1()
                        .px(px(12.))
                        .gap(px(12.))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .child(ui::route_button(t.setup_back, ui::BACK, move || {
                                    self.tab.set(self.origin.get_untracked())
                                }))
                                .child(ui::page_title(t.nav_general)),
                        )
                        .child(ui::text_input(
                            move || self.query.get(),
                            move |q| self.query.set(q.to_owned()),
                            t.settings_search,
                        ))
                        .child(scroll().flex_1().child(dynamic(move || {
                            let q = self.query.get();
                            let mut list = view().relative().flex_col().gap(px(3.)).pb(px(10.));
                            if q.trim().is_empty() {
                                list = list.child(
                                    ui::nav_frosted_pill()
                                        .absolute()
                                        .left(px(0.))
                                        .top(px(0.))
                                        .bind_translate_y(&y),
                                );
                                let icons = ICONS;
                                for (i, icon) in icons.into_iter().enumerate() {
                                    list = list.child(ui::nav_badged(
                                        t.directory[i],
                                        icon,
                                        false,
                                        move || self.index.get() == i,
                                        move || self.jump(i),
                                    ))
                                }
                            } else {
                                list = list.child(ui::action(
                                    t.file_dismiss,
                                    ui::Kind::Quiet,
                                    move || self.query.set(String::new()),
                                ));
                                let hits: Vec<_> = results(t, &q)
                                    .into_iter()
                                    .filter(|(_, label)| {
                                        if *label == t.kvm_shortcut_title {
                                            return state.with_untracked(|s| !s.panels.is_empty());
                                        }
                                        *label != t.mac_shortcuts_title
                                            || state.with_untracked(|s| {
                                                s.devices.iter().any(|d| s.can_map_mac(d))
                                            })
                                    })
                                    .collect();
                                if hits.is_empty() {
                                    list = list.child(ui::caption(t.no_results))
                                }
                                for (key, label) in hits {
                                    if key == Section::Peer {
                                        let peers = state.with_untracked(|s| {
                                            s.devices
                                                .iter()
                                                .filter(|d| {
                                                    d.trusted
                                                        && (label != t.copy_pointer
                                                            || (matches!(
                                                                d.os.as_str(),
                                                                "windows" | "macos" | "linux"
                                                            ) && s.devices.iter().any(|o| {
                                                                o.trusted
                                                                    && o.id != d.id
                                                                    && o.os == d.os
                                                            })))
                                                })
                                                .map(|d| (d.id.clone(), d.name.clone()))
                                                .collect::<Vec<_>>()
                                        });
                                        list = list.child(ui::section_label(label));
                                        if peers.is_empty() {
                                            list = list.child(ui::action(
                                                t.nav_devices,
                                                ui::Kind::Quiet,
                                                move || self.devices(),
                                            ));
                                        }
                                        for (id, name) in peers {
                                            list = list.child(ui::action_button(
                                                name,
                                                ui::Kind::Quiet,
                                                false,
                                                move || {
                                                    self.peer(id.clone());
                                                    self.peer_target.set(
                                                        (label != t.ws_preferences)
                                                            .then_some(label),
                                                    )
                                                },
                                            ))
                                        }
                                    } else {
                                        list = list.child(ui::action(
                                            label,
                                            ui::Kind::Quiet,
                                            move || {
                                                if key == Section::Display {
                                                    self.display_target.set(
                                                        (label != t.ws_details).then_some(label),
                                                    );
                                                    self.display.set(true);
                                                    self.tab.set(Tab::Workspace)
                                                } else {
                                                    let target = state.with_untracked(|s| {
                                                        row_target(t, s, label)
                                                    });
                                                    if t.directory.contains(&label) {
                                                        self.jump(key.index())
                                                    } else {
                                                        self.query.set(String::new());
                                                        self.index.set(key.index());
                                                        self.settling
                                                            .set(Some(std::time::Instant::now()));
                                                        self.target.set(Some(target));
                                                    }
                                                }
                                            },
                                        ))
                                    }
                                }
                            }
                            list
                        }))),
                )
        })
    }
}
fn sheet(
    title: &'static str,
    done: &'static str,
    body: impl IntoElement,
    done_action: impl Fn() + Copy + 'static,
    back: Option<&'static str>,
    close: impl Fn() + Copy + 'static,
) -> AnyElement {
    let lift = animated_value(0.);
    let opacity = animated_value(1.);
    if !nsh_core::element::reduce_motion() {
        ui::spring_bounce(lift, if back.is_some() { 5. } else { 9. }, 0., 0.3);
        ui::spring_bounce(opacity, 0.68, 1., 0.016);
    }
    let mut heading = view().flex_row().gap(px(10.)).items_center();
    if let Some(label) = back {
        heading = heading.child(ui::route_button(label, ui::BACK, close));
    }

    nsh_base::dialog()
        .label(title)
        .close_on_escape(true)
        .on_cancel(close)
        .child(
            view()
                .flex_1()
                .w_full()
                .h_full()
                .items_center()
                .justify_center()
                .p(px(26.))
                .bg(theme::scrim())
                .child(
                    view()
                        .w_full()
                        .bind_translate_y(&lift)
                        .bind_opacity(&opacity)
                        .max_w(px(632.))
                        .h_full()
                        .max_h(px(670.))
                        .rounded(px(18.))
                        .bg(theme::modal_bg())
                        .border_1()
                        .border_color(theme::card_border())
                        .shadow_lg()
                        .overflow_hidden()
                        .flex_col()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px(px(22.))
                                .py(px(14.))
                                .child(heading.child(ui::page_title(title)))
                                .child(ui::action(done, ui::Kind::Quiet, done_action)),
                        )
                        .child(ui::line())
                        .child(body),
                ),
        )
        .into_element()
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    Pause,
    Updates,
    Appearance,
    Startup,
    Backup,
    Diagnostics,
    Community,
    Input,
    Crossing,
    Shortcuts,
    Audio,
    Sync,
    Peer,
    Island,
    Display,
}
fn results(t: &i18n::Strings, query: &str) -> Vec<(Section, &'static str)> {
    use Section::*;
    let q = query.trim().to_lowercase();
    let mut matches = Vec::new();
    if q == "cli" {
        return vec![(Diagnostics, t.cli_title)];
    }
    let mut add = |section, title: &'static str, words: &[&'static str]| {
        if std::iter::once(title)
            .chain(words.iter().copied())
            .any(|s| s.to_lowercase().contains(&q))
        {
            matches.push((section, title))
        }
    };
    for (i, title) in t.directory.iter().enumerate() {
        add(
            [
                Updates,
                Appearance,
                Input,
                Crossing,
                Shortcuts,
                Island,
                Audio,
                Sync,
                Diagnostics,
            ][i],
            title,
            &[],
        );
    }
    add(Island, t.file_edge_drop_title, &[]);
    add(Island, t.island_dest_title, &[]);
    add(
        Updates,
        t.gen_section_updates,
        &[t.updates, "beta version 版本 更新"],
    );
    #[cfg(feature = "release-updates")]
    {
        add(Updates, t.auto_updates, &[]);
        add(Updates, t.update_channel.0, &["beta"]);
    }
    add(
        Appearance,
        t.gen_theme_title,
        &[
            t.gen_subtitle,
            t.gen_theme_dark,
            t.gen_theme_light,
            "theme dark light 外观 主题 主題",
        ],
    );
    add(Appearance, t.gen_lang_title, &["language 语言 語言"]);
    add(Startup, t.gen_login_title, &["launch login 开机 自启 開機"]);
    add(Backup, t.backup, &[t.import, t.export, "backup 備份"]);
    add(Backup, t.guide, &["onboarding 引导"]);
    add(
        Diagnostics,
        t.gen_mdns_title,
        &["network 网络 網路 診断 로그"],
    );
    add(Diagnostics, t.gen_devices_title, &[]);
    add(Diagnostics, t.gen_perm_title, &[]);
    add(
        Community,
        t.gen_github_title,
        &[
            t.gen_github_feedback,
            t.gen_website,
            "github community 官网 反馈",
        ],
    );
    add(
        Pause,
        t.scope_all,
        &[t.pause_all, t.resume_all, t.paused_all],
    );
    add(
        Input,
        t.remap_title,
        &[t.sharing_section_input, t.remap_open, "mapping 映射 對應"],
    );
    add(
        Crossing,
        t.sharing_edge_title,
        &[t.sharing_section_crossing, "穿屏 跨屏"],
    );
    add(
        Crossing,
        t.fullscreen_allow_title,
        &[t.fullscreen_allow_add],
    );
    add(Sync, t.sync_lock_title, &[t.sharing_section_sync]);
    add(Diagnostics, t.diag_log, &["log export"]);
    for label in [
        t.ws_preferences,
        t.clip,
        t.game,
        t.speed,
        t.copy_pointer,
        t.file_confirm_title,
        t.audio_send_title,
        t.peer_shortcut_title,
        t.send_input,
        t.receive_input,
        t.remote_lock,
    ] {
        add(Peer, label, &[])
    }
    add(
        Peer,
        t.invert_scroll_title,
        &["滚轮 滾輪 反向滚动 反向捲動 scroll wheel"],
    );
    add(Island, t.island_shortcut_label, &[]);
    add(Island, t.island_shelf_title, &[]);
    add(Island, t.island_audio_live_title, &[]);
    add(Island, t.island_preview_title, &[]);
    add(
        Display,
        t.ws_details,
        &[
            "显示器 信号源 顯示器 訊號源 monitor display input source ディスプレイ 入力ソース 모니터 입력 소스",
        ],
    );
    add(Display, t.auto_title, &[t.auto_add]);
    add(Display, t.kvm_shortcut_title, &[]);
    add(Display, t.relay_target, &[]);
    add(Shortcuts, t.switch_shortcut_title, &[]);
    add(Shortcuts, t.locate_cursor_title, &[]);
    add(Shortcuts, t.locate_cursor_shortcut_title, &[]);
    add(Audio, t.audio_mute_local_title, &[]);
    add(Island, t.clip_mode_title, &[]);
    add(Island, t.clip_exclude_title, &[t.clip_exclude_add]);
    add(Island, t.clip_paste_shortcut_title, &[]);
    add(
        Input,
        t.sharing_rate_title,
        &["回报率 滑鼠頻率 回報率 鼠标频率 hz polling rate 轮询 ポーリング 폴링"],
    );
    #[cfg(windows)]
    add(Sync, t.gen_service_title, &[]);
    add(Sync, t.access, &["permission 权限 權限"]);
    add(Diagnostics, t.cli_title, &[]);

    add(Diagnostics, t.diag_verbose, &["logs 日志"]);

    add(Input, t.sharing_kb_title, &[]);
    add(Input, t.gestures_title, &[]);
    add(Input, t.mac_shortcuts_title, &[]);
    add(Crossing, t.corners, &[]);
    add(Crossing, t.fullscreen, &[]);
    add(Crossing, t.edge_delay_title, &[]);
    add(Crossing, t.edge_mod_title, &[]);
    add(Island, t.island_enabled_title, &[]);
    add(Island, t.island_auto_hide_title, &[]);
    matches.sort_by_key(|(_, label)| label.to_lowercase() != q);
    matches.dedup();
    matches
}
fn row_target(t: &i18n::Strings, s: &Snapshot, label: &'static str) -> &'static str {
    #[cfg(feature = "release-updates")]
    if (label == t.auto_updates || label == t.update_channel.0)
        && (!crate::updates::available()
            || (label == t.update_channel.0 && !crate::updates::channels()))
    {
        return "rikka";
    }
    if label == t.gen_section_updates {
        "rikka"
    } else if label == t.scope_all && s.options.all_paused {
        t.paused_all
    } else if label == t.fullscreen_allow_title && !s.options.fullscreen {
        t.fullscreen
    } else if label == t.locate_cursor_shortcut_title && !s.options.locate_cursor {
        t.locate_cursor_title
    } else if !s.options.island_enabled
        && [
            t.island_audio_live_title,
            t.island_preview_title,
            t.island_auto_hide_title,
            t.island_shortcut_label,
        ]
        .contains(&label)
    {
        t.island_enabled_title
    } else {
        label
    }
}
const ICONS: [&str; 9] = [
    ui::INFO,
    ui::SLIDERS,
    ui::DEVICES,
    ui::SHARING,
    ui::LAYOUT,
    ui::ISLAND,
    ui::VOLUME,
    ui::LOCK,
    ui::ACTIVITY,
];
pub(super) fn heading(title: &'static str, icon: &'static str) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .pt(px(4.))
        .child(ui::glyph(icon, 15., theme::accent()))
        .child(ui::section_label(title))
}

#[derive(Clone, Copy)]
pub(crate) struct General {
    pub allowed: Signal<bool>,
    pub cli_error: Signal<bool>,
    pub guide_open: Signal<bool>,
}
impl Section {
    fn index(self) -> usize {
        match self {
            Self::Updates | Self::Community => 0,
            Self::Appearance | Self::Startup => 1,
            Self::Input => 2,
            Self::Crossing => 3,
            Self::Shortcuts => 4,
            Self::Island => 5,
            Self::Audio => 6,
            Self::Sync | Self::Pause => 7,
            Self::Diagnostics | Self::Backup => 8,
            Self::Peer | Self::Display => unreachable!(),
        }
    }
}
#[derive(Clone, Copy)]
pub(super) struct Deck {
    prefs: Preferences,
    pub island: super::super::files::IslandController,
    g: General,
}
impl Deck {
    pub(super) fn chapter(
        self,
        t: &'static i18n::Strings,
        i: usize,
        content: impl IntoElement,
    ) -> View {
        view()
            .flex_col()
            .gap(px(14.))
            .pt(px(8.))
            .pb(px(22.))
            .on_layout(move |b: &Bounds<Points>| {
                let heights = self.prefs.heights;
                if heights.get_untracked()[i] != b.size.height.0 {
                    heights.update(|h| h[i] = b.size.height.0)
                }
            })
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        view()
                            .w(px(29.))
                            .h(px(29.))
                            .rounded(px(9.))
                            .bg(theme::accent_tint())
                            .items_center()
                            .justify_center()
                            .child(ui::glyph(ICONS[i], 17., theme::accent())),
                    )
                    .child(ui::page_title(t.directory[i])),
            )
            .child(content)
    }
    pub(super) fn general(
        self,
        state: Signal<Snapshot>,
        dispatch: Dispatcher,
        key: Section,
    ) -> impl IntoElement {
        super::super::general::page(
            state,
            self.g.allowed,
            self.g.cli_error,
            dispatch,
            move || {
                self.g.guide_open.set(true);
                self.prefs.tab.set(Tab::Workspace)
            },
            Some(key),
        )
    }
}
pub(crate) fn settings(
    state: Signal<Snapshot>,
    dispatch: Dispatcher,
    open_devices: impl Fn() + Clone + 'static,
    prefs: Preferences,
    island: super::super::files::IslandController,
    g: General,
) -> impl IntoElement {
    let deck = Deck { prefs, island, g };
    let scroller = prefs.scroller;
    let content = element_ref();
    prefs.target.set(None);
    provide_context(Finder {
        content,
        scroller,
        target: prefs.target,
    });
    let lang = computed(move || state.with(|s| i18n::current(s.language)));
    prefs.heights.set([0.; 9]);
    let ready = signal(false);
    effect(move || {
        if !ready.get_untracked() && prefs.heights.get().iter().all(|h| *h > 0.) {
            ready.set(true);
            prefs.jump(prefs.index.get_untracked());
        }
    });
    watch_scroll(
        move || scroller.node(),
        move |e| {
            if ready.get_untracked() {
                let i = current(
                    prefs.heights.get_untracked(),
                    e.offset.y.0,
                    e.content_size.height.0 - e.size.height.0 - e.offset.y.0,
                );
                // During animated jumps, skip the intermediate chapters.
                if let Some(start) = prefs.settling.get_untracked() {
                    if start.elapsed().as_millis() < 420 && i != prefs.index.get_untracked() {
                        return;
                    }
                    prefs.settling.set(None);
                }
                if prefs.index.get_untracked() != i {
                    prefs.index.set(i)
                }
            }
        },
    );
    scroll().element_ref(&scroller).flex_1().child(
        view().element_ref(&content).w_full().items_center().child(
            view()
                .w_full()
                .max_w(px(760.))
                .px(px(22.))
                .flex_col()
                .child(dynamic(move || {
                    let t = i18n::strings(lang.get());
                    view()
                        .flex_col()
                        .child(deck.chapter(
                            t,
                            0,
                            deck.general(state, dispatch.clone(), Section::Updates),
                        ))
                        .child(deck.chapter(
                            t,
                            1,
                            deck.general(state, dispatch.clone(), Section::Appearance),
                        ))
                        .child(super::body(
                            state,
                            dispatch.clone(),
                            open_devices.clone(),
                            Scope::All,
                            prefs.selected,
                            Some(deck),
                        ))
                        .child(deck.chapter(
                            t,
                            8,
                            deck.general(state, dispatch.clone(), Section::Diagnostics),
                        ))
                })),
        ),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_routes_aliases_to_the_correct_scope() {
        let t = i18n::strings(i18n::Lang::ZhHans);
        for (word, target) in [
            ("语言", Section::Appearance),
            ("自启", Section::Startup),
            ("CLI", Section::Diagnostics),
            ("beta", Section::Updates),
            ("滚轮", Section::Peer),
            ("反向滚动", Section::Peer),
            ("回报率", Section::Input),
            (" Hz ", Section::Input),
            ("显示器", Section::Display),
            ("信号源", Section::Display),
        ] {
            assert!(results(t, word).iter().any(|(k, _)| *k == target));
        }
        assert!(results(t, "no-such-preference").is_empty());
    }
}

/// Measure the requested row once, in the same coordinate space as the
/// content root. No row subscribes to scroll events.
#[derive(Clone, Copy)]
pub(crate) struct Finder {
    content: ElementRef,
    scroller: ElementRef,
    target: Signal<Option<&'static str>>,
}
impl Finder {
    pub(crate) fn mounted(target: Signal<Option<&'static str>>) -> Self {
        let finder = Self {
            target,
            content: element_ref(),
            scroller: element_ref(),
        };
        provide_context(finder);
        finder
    }
    pub(crate) fn display_page(self, content: View) -> AnyElement {
        scroll()
            .element_ref(&self.scroller)
            .flex_1()
            .child(
                view()
                    .element_ref(&self.content)
                    .w_full()
                    .items_center()
                    .child(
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
            .into_element()
    }
    pub(crate) fn watch_diagnostics(self, t: &i18n::Strings) -> bool {
        self.target.get().is_some_and(|v| {
            [
                t.cli_title,
                t.diag_log,
                t.diag_verbose,
                t.gen_mdns_title,
                t.gen_devices_title,
                t.gen_perm_title,
            ]
            .contains(&v)
        })
    }

    pub(super) fn peer_page(self, content: View) -> View {
        view().flex_1().child(
            scroll().element_ref(&self.scroller).flex_1().child(
                content
                    .element_ref(&self.content)
                    .w_full()
                    .px(px(22.))
                    .pt(px(10.))
                    .pb(px(24.)),
            ),
        )
    }
    pub(crate) fn row(self, title: &'static str, row: View) -> View {
        let node = element_ref();
        let active = computed(move || self.target.get() == Some(title));
        effect(move || {
            if !active.get() {
                return;
            }
            spawn(async move {
                next_frame().await;
                let root = self.content.measure();
                let item = node.measure();
                if let (Some(root), Some(item)) = (root.await, item.await)
                    && self.target.get_untracked() == Some(title)
                {
                    let y = (item.page.y.0 - root.page.y.0 - 48.).max(0.);
                    self.scroller
                        .scroll_to(point(px(0.), px(y)), !nsh_core::element::reduce_motion());
                }
            });
            set_timeout(std::time::Duration::from_millis(1350), move || {
                if self.target.get_untracked() == Some(title) {
                    self.target.set(None)
                }
            });
        });
        row.element_ref(&node)
            .transition_colors()
            .duration(if nsh_core::element::reduce_motion() {
                0.
            } else {
                160.
            })
            .bg(move || {
                if active.get() {
                    theme::accent_tint()
                } else {
                    theme::clear()
                }
            })
    }
}

#[cfg(test)]
mod scroll_tests {
    use super::*;
    #[test]
    fn follows_measured_chapters_and_clamped_end() {
        let mut h = [100.; 9];
        h[0] = 235.;
        h[3] = 350.;
        for i in 0..9 {
            assert_eq!(current(h, offset(h, i), 100.), i);
        }
        assert_eq!(current(h, -10., 300.), 0);
        assert_eq!(current(h, 400., 0.), 8);
        assert_eq!(current(h, 201., 100.), 0);
        assert_eq!(current(h, 205., 100.), 1);
    }
    #[test]
    fn localized_directory_routes() {
        for lang in [
            i18n::Lang::En,
            i18n::Lang::ZhHans,
            i18n::Lang::ZhHant,
            i18n::Lang::Ja,
            i18n::Lang::Ko,
        ] {
            let t = i18n::strings(lang);
            assert!(t.directory[0].contains("rikka"));
            for (i, label) in t.directory.iter().enumerate() {
                assert!(!label.is_empty());
                assert!(
                    results(t, label)
                        .iter()
                        .any(|(key, name)| name == label && key.index() == i)
                )
            }
            assert!(results(t, "CLI") == vec![(Section::Diagnostics, t.cli_title)]);
            for (label, key) in [
                (t.audio_mute_local_title, 6),
                (t.file_edge_drop_title, 5),
                (t.switch_shortcut_title, 4),
                (t.sharing_rate_title, 2),
            ] {
                assert!(results(t, label).iter().any(|(k, n)| *n == label
                    && !matches!(k, Section::Peer | Section::Display)
                    && k.index() == key))
            }
        }
    }
}

#[cfg(test)]
mod precise_search_tests {
    use super::*;
    #[test]
    fn localized_item_names_do_not_collapse_into_categories() {
        for lang in [
            i18n::Lang::En,
            i18n::Lang::ZhHans,
            i18n::Lang::ZhHant,
            i18n::Lang::Ja,
            i18n::Lang::Ko,
        ] {
            let t = i18n::strings(lang);
            for (key, title) in [
                (Section::Display, t.auto_title),
                (Section::Display, t.kvm_shortcut_title),
                (Section::Display, t.relay_target),
                (Section::Peer, t.speed),
                (Section::Peer, t.invert_scroll_title),
                (Section::Peer, t.file_confirm_title),
                (Section::Peer, t.audio_send_title),
                (Section::Peer, t.peer_shortcut_title),
                (Section::Backup, t.guide),
                (Section::Input, t.remap_title),
                (Section::Sync, t.access),
                (Section::Diagnostics, t.diag_log),
                (Section::Island, t.island_dest_title),
                (Section::Island, t.clip_exclude_title),
                (Section::Crossing, t.fullscreen_allow_title),
            ] {
                let hits = results(t, title);
                assert_eq!(hits[0].1, title);
                assert!(hits.contains(&(key, title)), "{title}");
            }
        }
    }
    #[test]
    fn hidden_rows_resolve_to_the_control_that_reveals_them() {
        let t = i18n::strings(i18n::Lang::En);
        let mut s = Snapshot::default();
        s.options.all_paused = true;
        assert_eq!(row_target(t, &s, t.scope_all), t.paused_all);
        for enabled in [false, true] {
            s.options.fullscreen = enabled;
            s.options.island_enabled = enabled;
            s.options.locate_cursor = enabled;
            for (child, parent) in [
                (t.fullscreen_allow_title, t.fullscreen),
                (t.island_shortcut_label, t.island_enabled_title),
                (t.island_audio_live_title, t.island_enabled_title),
                (t.locate_cursor_shortcut_title, t.locate_cursor_title),
            ] {
                assert_eq!(
                    row_target(t, &s, child),
                    if enabled { child } else { parent }
                );
            }
        }
    }
}
