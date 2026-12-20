//! Named layouts, keyboard shortcuts, window restore and scene actions shared with the tray.
use crate::{
    i18n,
    pages::devices::Dispatcher,
    theme,
    ui::{Kind, action},
};
use nsh_core::prelude::*;
use orvyn_session::{Command, Snapshot};

pub(crate) fn key_label(slot: u8) -> String {
    if cfg!(target_os = "macos") {
        format!("⌃⌥⇧{slot}")
    } else {
        format!("Ctrl+Alt+Shift+{slot}")
    }
}

pub(crate) fn window_items(
    s: &Snapshot,
    t: &i18n::Strings,
    dispatch: Dispatcher,
) -> Vec<nsh_core::element::desktop::MenuItem> {
    use nsh_core::element::desktop::MenuItem;
    use orvyn_session::WindowAction::*;
    let busy = s.switch_status == orvyn_session::SwitchStatus::Pending
        || s.window_status == orvyn_session::WindowStatus::Busy;
    s.presets
        .iter()
        .map(|name| {
            let count = s.remembered.get(name).copied().unwrap_or_default();
            let item = |label: &str, action| {
                let cmd = Command::Windows(name.clone(), action);
                let send = dispatch.clone();
                MenuItem::new(label.to_string()).on_select(move || send(cmd.clone()))
            };
            let mut children = vec![item(
                if count == 0 {
                    t.window_remember
                } else {
                    t.window_replace
                },
                Remember,
            )];
            let mut label = name.clone();
            if count > 0 {
                label = format!("{name} · {count}");
                children.push(item(t.window_restore, Restore));
                children.push(MenuItem::separator());
                children.push(item(t.window_forget, Forget));
            }
            MenuItem::submenu(label, children).disabled(busy)
        })
        .collect()
}
pub(crate) fn window_message(s: &Snapshot, t: &i18n::Strings) -> Option<String> {
    use orvyn_session::WindowStatus::*;
    Some(match s.window_status {
        Idle => return None,
        Busy => t.window_busy.into(),
        Permission => t.window_permission.into(),
        Cancelled => t.window_cancelled.into(),
        Unavailable => t.window_unavailable.into(),
        Saved(n) => format!("{} · {n}", t.window_saved),
        Restored { matched, total } => format!("{} · {matched}/{total}", t.window_matched),
    })
}
fn shortcut_items(
    s: &Snapshot,
    t: &i18n::Strings,
    dispatch: Dispatcher,
) -> Vec<nsh_core::element::desktop::MenuItem> {
    use nsh_core::element::desktop::MenuItem;
    s.presets
        .iter()
        .map(|name| {
            let selected = s.shortcuts.get(name).copied().unwrap_or_default();
            let label = if selected == 0 {
                name.clone()
            } else {
                format!("{}  {}", name, key_label(selected))
            };
            MenuItem::submenu(
                label,
                (0..=9).map(|slot| {
                    let used =
                        slot != 0 && slot != selected && s.shortcuts.values().any(|v| *v == slot);
                    let label = if slot == 0 {
                        t.relay_off.to_string()
                    } else {
                        key_label(slot)
                    };
                    let cmd = Command::BindPreset(name.clone(), slot);
                    let send = dispatch.clone();
                    MenuItem::new(label)
                        .checked(slot == selected)
                        .disabled(used)
                        .on_select(move || send(cmd.clone()))
                }),
            )
        })
        .collect()
}
pub(crate) fn scene_items(
    s: &Snapshot,
    t: &i18n::Strings,
    dispatch: Dispatcher,
) -> Vec<nsh_core::element::desktop::MenuItem> {
    use nsh_core::element::desktop::MenuItem;
    let mut items = Vec::new();
    for name in &s.presets {
        let item = if let Some(scene) = s.scenes.get(name) {
            let scene = scene.clone();
            let send = dispatch.clone();
            let shortcut = s
                .shortcuts
                .get(name)
                .map(|slot| format!("  {}", key_label(*slot)))
                .unwrap_or_default();
            MenuItem::new(format!("{name} · {} × DDC{shortcut}", scene.count()))
                .on_select(move || send(Command::SwitchPreset(scene.clone())))
        } else {
            MenuItem::new(name.clone()).disabled(true)
        };
        items.push(item);
    }
    if s.scenes.len() < s.presets.len() {
        items.push(MenuItem::separator());
        items.push(MenuItem::new(t.scene_wait).disabled(true));
    }
    items
}
pub(crate) fn switch_message(s: &Snapshot, t: &i18n::Strings) -> Option<String> {
    use orvyn_session::SwitchStatus::*;
    if let Some(p) = &s.progress {
        let status = if p.recovering {
            t.scene_restore
        } else {
            t.busy_ddc
        };
        return Some(format!("{} · {}/{} · {status}", p.name, p.index, p.total));
    }
    Some(
        match s.switch_status {
            Idle => return None,
            Pending => t.busy_ddc,
            Verified => t.verified_ddc,
            Failed => t.failed_ddc,
            Restored => t.restored_ddc,
            CheckMonitor => t.manual_ddc,
        }
        .into(),
    )
}

pub(super) fn preset_row(
    s: &Snapshot,
    t: &'static i18n::Strings,
    draft: Signal<String>,
    dispatch: Dispatcher,
) -> impl IntoElement {
    use nsh_core::element::desktop::{MenuItem, popup_menu};
    let names = s.presets.clone();
    let scenes = scene_items(s, t, dispatch.clone());
    let keys = shortcut_items(s, t, dispatch.clone());
    let windows = window_items(s, t, dispatch.clone());
    let save = dispatch.clone();
    let mut row = view()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(
            nsh_core::element::input()
                .value(move || draft.get())
                .on_change(move |v: &str| draft.set(v.to_owned()))
                .placeholder(t.preset_name.to_owned())
                .flex_1()
                .min_h(px(30.))
                .px(px(10.))
                .rounded(px(7.))
                .bg(theme::surface())
                .text_size(px(13.))
                .text_color(theme::ink()),
        )
        .child(action(t.preset_save, Kind::Quiet, move || {
            save(Command::SavePreset(draft.get_untracked()));
        }));
    if !names.is_empty() {
        row = row.child(action(t.preset_apply, Kind::Quiet, move || {
            let choice = |name: &String, delete: bool| {
                let cmd = if delete {
                    Command::DeletePreset(name.clone())
                } else {
                    Command::ApplyPreset(name.clone())
                };
                let send = dispatch.clone();
                MenuItem::new(name.clone()).on_select(move || send(cmd.clone()))
            };
            let mut menu: Vec<_> = names.iter().map(|n| choice(n, false)).collect();
            menu.push(MenuItem::separator());
            menu.push(MenuItem::submenu(t.scene_apply, scenes.clone()));
            menu.push(MenuItem::submenu(t.scene_keys, keys.clone()));
            menu.push(MenuItem::submenu(t.window_positions, windows.clone()));
            menu.push(MenuItem::submenu(
                t.preset_delete,
                names.iter().map(|n| choice(n, true)),
            ));
            drop(popup_menu(menu));
        }));
    }
    row
}
