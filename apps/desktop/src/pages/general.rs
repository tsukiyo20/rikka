use super::sharing::Section;
use crate::{
    i18n,
    pages::devices::Dispatcher,
    ui::{
        caption, dot, group, line, page_shell, pill, section_label, segmented, setting_row,
        toggle_switch,
    },
};
use nsh_core::prelude::*;
use rikka_session::{Command, LanguagePref, ShareState, Snapshot, ThemeMode};

pub fn page(
    state: Signal<Snapshot>,
    allowed: Signal<bool>,
    cli_error: Signal<bool>,
    dispatch: Dispatcher,
    guide: impl Fn() + Copy + 'static,
    section: Option<Section>,
) -> impl IntoElement {
    let login =
        (section.is_none() || section == Some(Section::Appearance)).then(super::setup::Login::new);
    let input_service = (section.is_none() || section == Some(Section::Sync))
        .then(super::setup::InputServiceToggle::new);
    let diag_open = signal(matches!(section, Some(Section::Diagnostics)));
    if section == Some(Section::Diagnostics)
        && let Some(finder) = use_context::<super::sharing::Finder>()
    {
        let lang = computed(move || state.with(|s| i18n::current(s.language)));
        effect(move || {
            if finder.watch_diagnostics(i18n::strings(lang.get())) {
                diag_open.set(true)
            }
        })
    }
    let beta_confirm = signal(false);
    let qq_copied = signal(false);
    let export_status = crate::diagnostics::export_state();
    let modal_dispatch = dispatch.clone();
    let beta_dispatch = dispatch.clone();
    // Ignore 2-second RTT/jitter/loss telemetry ticks for the main General page
    // so buttons (Check for Updates, Export Logs, toggles) are never torn down mid-click.
    let stable_state = computed(move || state.with(super::selectors::general));
    let lang_key = computed(move || state.with(|s| i18n::current(s.language)));
    let content = view().child(dynamic(move || {
        let s = stable_state.get();
        let lang = i18n::current(s.language);
        let t = i18n::strings(lang);
        let cli_dispatch = dispatch.clone();
        let theme_dispatch = dispatch.clone();
        let verbose_dispatch = dispatch.clone();
        let lang_dispatch = dispatch.clone();

        let trusted_count = s.trusted;
        let online_count = s.online;
        let discovering = s.discovering;
        let local_name = if s.name.is_empty() {
            "rikka".to_owned()
        } else {
            s.name.clone()
        };

        let mut list = view().flex_col().gap(px(20.));
        if section.is_none() || section == Some(Section::Updates) {
            list = list.child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.gen_section_updates))
                    .child(group().child(crate::updates::version_row(
                        lang,
                        s.beta_updates,
                        dispatch.clone(),
                        move || beta_confirm.set(true),
                    ))),
            );
        }
        if section.is_none() || section == Some(Section::Appearance) {
            list = list.child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.gen_section_appearance))
                    .child(
                        group()
                            .child(setting_row(
                                t.gen_theme_title,
                                t.gen_theme_desc,
                                segmented(
                                    &[
                                        (t.gen_theme_system, ThemeMode::System),
                                        (t.gen_theme_light, ThemeMode::Light),
                                        (t.gen_theme_dark, ThemeMode::Dark),
                                    ],
                                    s.theme_mode,
                                    move |mode| theme_dispatch(Command::SetThemeMode(mode)),
                                ),
                            ))
                            .child(line())
                            .child(setting_row(t.gen_lang_title, t.gen_lang_desc, {
                                let choices = [
                                    (t.gen_lang_auto, LanguagePref::System),
                                    ("简体中文", LanguagePref::ZhHans),
                                    ("繁體中文", LanguagePref::ZhHant),
                                    ("English", LanguagePref::En),
                                    ("日本語", LanguagePref::Ja),
                                    ("한국어", LanguagePref::Ko),
                                ];
                                crate::ui::choice_menu(
                                    t.gen_lang_title,
                                    choices,
                                    s.language,
                                    move |v| lang_dispatch(Command::SetLanguage(v)),
                                )
                            })),
                    ),
            );
        }
        if let Some(login) = &login {
            list = list.child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label(t.gen_section_startup))
                    .child(group().child(login.row(t)))
                    .child(caption(t.gen_tray_desc)),
            );
        }
        if let Some(service) = &input_service {
            let mut permissions =
                group().child(super::setup::permission(t, allowed, dispatch.clone()));
            if let Some(row) = service.row(t) {
                permissions = permissions.child(line()).child(row);
            }
            list = list.child(permissions);
        }
        if section.is_none() || section == Some(Section::Diagnostics) {
            list = list.child(
                group()
                    .child(super::backup::row(t, s.backup_status, dispatch.clone()))
                    .child(line())
                    .child(setting_row(
                        t.guide,
                        t.intro,
                        crate::ui::action(t.guide, crate::ui::Kind::Quiet, guide),
                    )),
            );
        }
        if section.is_none() || section == Some(Section::Diagnostics) {
            list = list.child(
                view()
                    .flex_col()
                    .gap(px(8.))
                    .child(crate::ui::ghost_button(
                        t.gen_section_diag,
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .child(section_label(t.gen_section_diag))
                            .child(crate::ui::glyph(
                                if diag_open.get() {
                                    crate::ui::CHEVRON_UP
                                } else {
                                    crate::ui::CHEVRON_DOWN
                                },
                                13.,
                                crate::theme::muted(),
                            )),
                        move || diag_open.set(!diag_open.get_untracked()),
                    ))
                    .child(if !diag_open.get() {
                        view()
                    } else {
                        let status_note = if online_count == 0
                            || matches!(s.share_state, ShareState::Unavailable(_))
                            || s.notice.is_some()
                        {
                            let mut rows = view().flex_col().gap(px(5.)).py(px(12.));
                            if online_count == 0 {
                                rows = rows.child(caption(if !discovering {
                                    t.no_route
                                } else {
                                    t.troubleshoot
                                }));
                            }
                            if let ShareState::Unavailable(msg) = &s.share_state {
                                rows = rows.child(caption(t.input_issue(msg)));
                            }
                            if let Some(notice) = s.notice {
                                rows = rows.child(caption((t.notice)(notice)));
                            }
                            Some(rows)
                        } else {
                            None
                        };
                        let mut card = group()
                            .child(setting_row(
                                t.cli_title,
                                if s.notice == Some(rikka_session::SessionNotice::CliNotSaved) {
                                    (t.notice)(rikka_session::SessionNotice::CliNotSaved)
                                } else if cli_error.get() {
                                    t.cli_error
                                } else {
                                    t.cli_hint
                                },
                                toggle_switch(t.cli_title, s.cli_enabled, move |on| {
                                    cli_dispatch(Command::SetCliEnabled(on));
                                }),
                            ))
                            .child(line())
                            .child(setting_row(
                                t.gen_mdns_title,
                                local_name,
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(dot(discovering))
                                    .child(caption(if discovering {
                                        t.gen_running
                                    } else {
                                        t.not_ready
                                    })),
                            ))
                            .child(line())
                            .child(setting_row(
                                t.gen_devices_title,
                                format!("{} · {}", t.found_count, s.found),
                                pill(format!("{online_count} / {trusted_count}")),
                            ))
                            .child(line())
                            .child(setting_row(
                                t.gen_perm_title,
                                match &s.share_state {
                                    ShareState::Active(_) => t.share_status_active,
                                    ShareState::Paused => t.share_status_paused,
                                    ShareState::Idle => t.share_status_idle,
                                    ShareState::Unavailable(_) => t.gen_attention,
                                },
                                dot(!matches!(s.share_state, ShareState::Unavailable(_))),
                            ));
                        if let Some(note) = status_note {
                            card = card.child(line()).child(note);
                        }
                        card.child(line())
                            .child(setting_row(
                                t.diag_verbose,
                                t.diag_verbose_hint,
                                toggle_switch(t.diag_verbose, s.verbose_input, move |on| {
                                    verbose_dispatch(Command::SetVerboseInput(on));
                                }),
                            ))
                            .child(line())
                            .child(crate::diagnostics::row(t, state, export_status))
                    }),
            );
        }
        if section.is_none() || section == Some(Section::Updates) {
            let community = community_hero_card(lang, t, qq_copied);
            list = list.child(
                if let Some(finder) = use_context::<super::sharing::Finder>() {
                    finder.row(t.gen_github_title, view().child(community))
                } else {
                    community
                },
            );
        }
        list
    }));
    let root = if section.is_none() {
        view().flex_1().child(page_shell(content))
    } else {
        content
    };
    root.child(dynamic(move || {
        if section.is_some() && section != Some(Section::Diagnostics) {
            return view().into_element();
        }
        let s = stable_state.get();
        let t = i18n::strings(i18n::current(s.language));
        super::backup::confirm_modal(t, s.backup_status, modal_dispatch.clone())
            .unwrap_or_else(|| view().into_element())
    }))
    .child(dynamic(move || {
        if !beta_confirm.get() {
            return view().into_element();
        }
        let t = i18n::strings(lang_key.get());
        let (title, body, cancel, confirm) = t.beta_switch_confirm;
        let confirm_dispatch = beta_dispatch.clone();
        crate::ui::modal(
            title,
            view().child(caption(body)),
            view()
                .child(crate::ui::action(
                    cancel,
                    crate::ui::Kind::Quiet,
                    move || beta_confirm.set(false),
                ))
                .child(crate::ui::action(
                    confirm,
                    crate::ui::Kind::Delete,
                    move || {
                        beta_confirm.set(false);
                        confirm_dispatch(Command::SetBetaUpdates(true));
                    },
                )),
            move || beta_confirm.set(false),
        )
    }))
}

const QQ_GROUP_ID: &str = "1138524679";
const QQ_GROUP_URL: &str = "https://qun.qq.com/universal-share/share?ac=1&authKey=Uftsx6dNjzu4B5ky5y9GtQoklTC403HMaFFRSCcbjGU1QGzM3YVH%2BKdHOZareDr%2B&busi_data=eyJncm91cENvZGUiOiIxMTM4NTI0Njc5IiwidG9rZW4iOiJ1aEVnRGtWWmR6VHdCTWtFNnJNR05UOE5aZytZUDhneG41RVpIT3duV1djSFNyTHhIWStpamJ0THlFZFZGMEwyIiwidWluIjoiMTY4NzI5MjAwIn0%3D&data=E0KetyuLmuqxPfpv-l7C_DIuJc5njEJlL2Vou3t152T7xbP5hAR62eGdSlhW5k6lz68ORg6ewkitjMxvIYwISg&svctype=4&tempid=h5_group_info";

fn community_hero_card(
    lang: i18n::Lang,
    t: &'static i18n::Strings,
    qq_copied: Signal<bool>,
) -> View {
    let repo_url = "https://github.com/tsukiyolab/rikka";
    let issue_url = "https://github.com/tsukiyolab/rikka/issues/new/choose";
    let site_url = "https://rikka.tsukiyooo.com/";

    let header = view()
        .w_full()
        .py(px(14.))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(14.))
        .child(
            view()
                .flex_1()
                .min_w(px(160.))
                .flex_row()
                .items_center()
                .gap(px(12.))
                .child(
                    view()
                        .w(px(38.))
                        .h(px(38.))
                        .flex_shrink_0()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .rounded(px(10.))
                        .bg(crate::theme::island_bg())
                        .border_1()
                        .border_color(crate::theme::island_border())
                        .child(crate::ui::glyph(
                            crate::ui::GITHUB,
                            20.,
                            crate::theme::island_ink(),
                        )),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(7.))
                                .child(
                                    text(t.gen_github_title)
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(crate::theme::ink()),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(3.))
                                        .px(px(7.))
                                        .py(px(2.))
                                        .rounded(px(999.))
                                        .bg(crate::theme::star_gold_tint())
                                        .child(crate::ui::glyph(
                                            crate::ui::STAR,
                                            10.5,
                                            crate::theme::star_gold(),
                                        ))
                                        .child(
                                            text("GitHub")
                                                .text_size(px(10.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(crate::theme::star_gold()),
                                        ),
                                ),
                        )
                        .child(caption(t.gen_github_desc)),
                ),
        )
        .child(crate::ui::ghost_button(
            t.gen_github_star_cta,
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(13.))
                .py(px(7.))
                .rounded(px(8.))
                .bg(crate::theme::primary_bg())
                .child(crate::ui::glyph(
                    crate::ui::STAR,
                    13.,
                    crate::theme::primary_fg(),
                ))
                .child(
                    text(t.gen_github_star_cta)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(crate::theme::primary_fg()),
                ),
            move || drop(open_url(repo_url)),
        ));

    let links = view()
        .w_full()
        .py(px(9.))
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(crate::ui::ghost_button(
                    t.gen_github_feedback,
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .bg(crate::theme::quiet_bg())
                        .child(crate::ui::glyph(crate::ui::ISSUE, 13., crate::theme::ink()))
                        .child(
                            text(t.gen_github_feedback)
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(crate::theme::ink()),
                        ),
                    move || drop(open_url(issue_url)),
                ))
                .child(crate::ui::ghost_button(
                    t.gen_website,
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(7.))
                        .bg(crate::theme::quiet_bg())
                        .child(crate::ui::glyph(crate::ui::GLOBE, 13., crate::theme::ink()))
                        .child(
                            text(t.gen_website)
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(crate::theme::ink()),
                        ),
                    move || drop(open_url(site_url)),
                )),
        )
        .child(caption("rikka.tsukiyooo.com"));

    let mut card = group().child(header).child(line()).child(links);
    if matches!(lang, i18n::Lang::ZhHans | i18n::Lang::ZhHant) {
        let qq_row = view()
            .w_full()
            .py(px(11.))
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .child(
                view()
                    .flex_1()
                    .min_w(px(160.))
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        view()
                            .w(px(30.))
                            .h(px(30.))
                            .flex_shrink_0()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .bg(crate::theme::quiet_bg())
                            .child(crate::ui::glyph(crate::ui::CHAT, 15., crate::theme::ink())),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                text(t.gen_qq_group_title)
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(crate::theme::ink()),
                            )
                            .child(caption(t.gen_qq_group_desc)),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(dynamic(move || {
                        let copied = qq_copied.get();
                        let label = if copied {
                            t.gen_qq_group_copied
                        } else {
                            t.gen_qq_group_copy
                        };
                        crate::ui::ghost_button(
                            label,
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(5.))
                                .px(px(10.))
                                .py(px(5.))
                                .rounded(px(7.))
                                .bg(crate::theme::quiet_bg())
                                .child(crate::ui::glyph(
                                    if copied {
                                        crate::ui::CHECK
                                    } else {
                                        crate::ui::CLIPBOARD
                                    },
                                    13.,
                                    crate::theme::ink(),
                                ))
                                .child(
                                    text(label)
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(crate::theme::ink()),
                                ),
                            move || {
                                std::thread::spawn(|| {
                                    if let Err(err) =
                                        rikka_session::write_local_text(QQ_GROUP_ID.to_owned())
                                    {
                                        tracing::warn!(error = %err, "failed to copy QQ group id");
                                    }
                                });
                                qq_copied.set(true);
                                set_timeout(std::time::Duration::from_millis(1800), move || {
                                    qq_copied.set(false);
                                });
                            },
                        )
                    }))
                    .child(crate::ui::ghost_button(
                        t.gen_qq_group_join,
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(5.))
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(7.))
                            .bg(crate::theme::quiet_bg())
                            .child(crate::ui::glyph(
                                crate::ui::ARROW_RIGHT,
                                13.,
                                crate::theme::ink(),
                            ))
                            .child(
                                text(t.gen_qq_group_join)
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(crate::theme::ink()),
                            ),
                        move || drop(open_url(QQ_GROUP_URL)),
                    )),
            );
        card = card.child(line()).child(qq_row);
    }
    card
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_core::element::desktop::window as app_window;
    use nsh_engine::EngineConfig;
    use nsh_testing::{Headless, windowed_root};
    use std::sync::{Arc, Mutex, OnceLock};

    static RECORDED: OnceLock<Mutex<Vec<Command>>> = OnceLock::new();

    #[component]
    fn GeneralFixture() -> impl IntoElement {
        let log = RECORDED.get_or_init(|| Mutex::new(Vec::new()));
        log.lock().unwrap().clear();
        let state = signal(Snapshot {
            name: "Mac".into(),
            ready: true,
            language: LanguagePref::ZhHans,
            theme_mode: ThemeMode::System,
            ..Snapshot::default()
        });
        let dispatch: Dispatcher = Arc::new(move |cmd| {
            if let Command::SetCliEnabled(on) = cmd {
                state.update(|s| s.cli_enabled = on);
            }
            if let Command::SetVerboseInput(on) = cmd {
                state.update(|s| s.verbose_input = on);
            }
            if let Some(log) = RECORDED.get() {
                log.lock().unwrap().push(cmd);
            }
        });
        let cli_error = signal(false);
        app_window().id("main").content(move || {
            page(
                state,
                signal(true),
                cli_error,
                dispatch.clone(),
                || {},
                None,
            )
        })
    }

    #[test]
    fn appearance_and_language_controls_dispatch_commands() {
        let mut app = Headless::start({
            let mut config = EngineConfig::new(windowed_root::<GeneralFixture>());
            config.environment.os = nsh_core::platform::Os::MacOs;
            config
        })
        .unwrap();
        app.wait_for("tsukiyolab/rikka").unwrap();
        app.wait_for("前往 Star").unwrap();
        app.wait_for("问题反馈 / 提建议").unwrap();
        app.wait_for("访问官网").unwrap();
        app.wait_for("QQ 交流群").unwrap();
        app.wait_for("复制群号").unwrap();
        app.wait_for("加入群聊").unwrap();
        app.wait_for("外观模式").unwrap();
        app.press("高级与诊断").unwrap();
        app.wait_for("命令行与自动化").unwrap();
        app.press("命令行与自动化").unwrap();
        app.press("命令行与自动化").unwrap();
        app.wait_for("诊断日志").unwrap();
        app.press("详细调试日志").unwrap();
        app.press("详细调试日志").unwrap();
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("report.log");
        app.on_save_dialog(Some(output.clone())).unwrap();
        app.press("导出日志").unwrap();
        app.wait_for("诊断日志已保存").unwrap();
        let log = std::fs::read_to_string(output).unwrap();
        assert!(log.contains("peak_rtt_ms="));
        app.press("深色").unwrap();
        app.press("简体中文").unwrap();
        app.choose_menu_item("日本語").unwrap();
        app.press("简体中文").unwrap();
        app.choose_menu_item("English").unwrap();

        let commands = RECORDED.get().unwrap().lock().unwrap();
        assert!(matches!(
            commands.as_slice(),
            [
                Command::SetCliEnabled(true),
                Command::SetCliEnabled(false),
                Command::SetVerboseInput(true),
                Command::SetVerboseInput(false),
                Command::SetThemeMode(ThemeMode::Dark),
                Command::SetLanguage(LanguagePref::Ja),
                Command::SetLanguage(LanguagePref::En),
            ]
        ));
    }

    #[component]
    fn GeneralEnglishFixture() -> impl IntoElement {
        let state = signal(Snapshot {
            name: "Mac".into(),
            ready: true,
            language: LanguagePref::En,
            theme_mode: ThemeMode::System,
            ..Snapshot::default()
        });
        let dispatch: Dispatcher = Arc::new(|_| {});
        let cli_error = signal(false);
        app_window().id("main").content(move || {
            page(
                state,
                signal(true),
                cli_error,
                dispatch.clone(),
                || {},
                None,
            )
        })
    }

    #[test]
    fn qq_group_row_is_hidden_in_non_chinese_locales() {
        let mut app = Headless::start({
            let mut config = EngineConfig::new(windowed_root::<GeneralEnglishFixture>());
            config.environment.os = nsh_core::platform::Os::MacOs;
            config
        })
        .unwrap();
        app.wait_for("Star on GitHub").unwrap();
        let texts = app.screen().texts();
        assert!(!texts.iter().any(|s| s.contains("1138524679")));
        assert!(!texts.iter().any(|s| s.contains("QQ")));
    }
}
