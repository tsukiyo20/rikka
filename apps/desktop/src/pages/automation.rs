use crate::{
    i18n::Strings,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action, caption, group, line, setting_row, toggle_switch},
};
use nsh_core::{
    element::{blocking, desktop::MenuItem},
    prelude::*,
};
use rikka_session::{
    AutomationEdit as Edit, AutomationStatus, Command, Desktop, Rule, Snapshot, Trigger,
};

pub fn message(s: &Snapshot, t: &Strings) -> Option<String> {
    use AutomationStatus::*;
    let (what, name) = match &s.automation {
        Idle => return None,
        Invalid => return Some(t.auto_invalid.into()),
        Applied(n) => (t.auto_applied, n),
        Switching(n) => (t.scene_apply, n),
        Blocked(n) => (t.auto_blocked, n),
        Busy(n) => (t.auto_busy, n),
    };
    Some(format!("{name} · {what}"))
}

fn item(label: impl Into<String>, edit: Edit, send: &Dispatcher) -> MenuItem {
    let send = send.clone();
    MenuItem::new(label.into()).on_select(move || send(Command::Automation(edit.clone())))
}
pub fn pause(s: &Snapshot, t: &Strings, send: &Dispatcher) -> MenuItem {
    let paused = s.options.automation_paused;
    item(
        if paused { t.auto_resume } else { t.auto_pause },
        Edit::Pause(!paused),
        send,
    )
}

fn add_menu(s: &Snapshot, t: &'static Strings, send: &Dispatcher) -> Vec<MenuItem> {
    let used = |trigger: &Trigger| s.options.rules.iter().any(|r| r.trigger.same(trigger));
    let mut menu = vec![];
    for preset in &s.presets {
        let add = |label: &str, trigger: Trigger| {
            let taken = used(&trigger);
            item(label, Edit::Add(preset.clone(), trigger), send).disabled(taken)
        };
        let desktop = Trigger::Desktop(Desktop::capture(&s.local_displays));
        let devices = s
            .devices
            .iter()
            .filter(|d| d.trusted)
            .map(|d| add(&d.name, Trigger::Connected(d.id.clone())))
            .collect::<Vec<_>>();
        let apps = {
            let send = send.clone();
            let name = preset.clone();
            let rules = s.options.rules.clone();
            MenuItem::new(format!("{}…", t.auto_app)).on_select(move || {
                let send = send.clone();
                let name = name.clone();
                let rules = rules.clone();
                spawn(async move {
                    let apps = blocking(rikka_session::running_apps)
                        .await
                        .unwrap_or_default();
                    let mut choices = vec![];
                    for app in apps {
                        let label = app.label.clone();
                        let trigger = Trigger::Foreground(app);
                        let taken = rules.iter().any(|r| r.trigger.same(&trigger));
                        choices.push(
                            item(label, Edit::Add(name.clone(), trigger), &send).disabled(taken),
                        );
                    }
                    if choices.is_empty() {
                        choices.push(MenuItem::new(t.auto_none).disabled(true));
                    }
                    crate::ui::open_popup_menu(choices);
                });
            })
        };
        let mut triggers = vec![apps];
        if !devices.is_empty() {
            triggers.push(MenuItem::submenu(t.auto_connected, devices))
        }
        if !s.local_displays.is_empty() {
            triggers.push(add(t.auto_desktop, desktop))
        }
        menu.push(MenuItem::submenu(preset.clone(), triggers));
    }
    menu
}

fn rule_row(s: &Snapshot, t: &'static Strings, rule: &Rule, send: Dispatcher) -> impl IntoElement {
    let description = match &rule.trigger {
        Trigger::Foreground(app) => format!("{} · {}", t.auto_app, app.label),
        Trigger::Connected(id) => format!(
            "{} · {}",
            t.auto_connected,
            s.devices
                .iter()
                .find(|d| d.id == *id)
                .map_or(t.nav_devices, |d| d.name.as_str())
        ),
        Trigger::Desktop(d) => format!("{} · {}", t.auto_desktop, d.description()),
    };
    let subtitle = if rule.hardware {
        format!("{description} · {}", t.auto_switch_short)
    } else {
        description
    };
    let menu = vec![
        MenuItem::submenu(
            t.auto_target_layout,
            s.presets.iter().map(|n| {
                item(n.clone(), Edit::Retarget(rule.clone(), n.clone()), &send)
                    .checked(n == &rule.preset)
                    .disabled(n == &rule.preset)
            }),
        ),
        item(
            t.auto_ddc,
            Edit::Hardware(rule.clone(), !rule.hardware),
            &send,
        )
        .checked(rule.hardware),
        MenuItem::separator(),
        item(t.auto_remove, Edit::Remove(rule.clone()), &send),
    ];
    let rule = rule.clone();
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .py(px(10.))
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .flex_col()
                .gap(px(2.))
                .child(
                    text(rule.preset.clone())
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(13.5))
                        .text_color(theme::ink()),
                )
                .child(caption(subtitle)),
        )
        .child(crate::ui::icon_button(
            t.auto_title,
            crate::ui::MORE_HORIZONTAL,
            move || crate::ui::open_popup_menu(menu.clone()),
        ))
        .child(toggle_switch(t.auto_enabled, rule.enabled, move |on| {
            send(Command::Automation(Edit::Enable(rule.clone(), on)))
        }))
}

pub fn card(s: &Snapshot, t: &'static Strings, dispatch: Dispatcher) -> impl IntoElement {
    let state = s.clone();
    let send = dispatch.clone();
    let mut rows = group().child(setting_row(
        t.auto_title,
        t.auto_hint,
        action(t.auto_add, Kind::Quiet, move || {
            crate::ui::open_popup_menu(add_menu(&state, t, &send))
        }),
    ));
    for rule in &s.options.rules {
        rows = rows
            .child(line())
            .child(rule_row(s, t, rule, dispatch.clone()));
    }
    if !s.options.rules.is_empty() {
        let paused = s.options.automation_paused;
        let send = dispatch.clone();
        rows = rows.child(line()).child(view().py(px(8.)).child(action(
            if paused { t.auto_resume } else { t.auto_pause },
            Kind::Quiet,
            move || send(Command::Automation(Edit::Pause(!paused))),
        )));
    }
    if let Some(msg) = message(s, t) {
        rows = rows.child(view().py(px(8.)).child(caption(msg)));
    }
    rows
}
