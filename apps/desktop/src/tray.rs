//! System tray icon, dynamic status menu, and background lifecycle wiring.
use crate::{pages::devices::Dispatcher, ui::BRAND};
use nsh_core::{
    desktop::QuitMode,
    element::{
        ImageSrc,
        desktop::{self, MenuItem, tray},
    },
    prelude::*,
};
use orvyn_core::{Host, Scene};
use orvyn_session::{Command, Edge, ShareConfig, ShareState, Snapshot, State};

fn status_line(s: &Snapshot) -> String {
    if !s.ready {
        return "Orvyn · 正在初始化…".into();
    }
    match &s.share_state {
        ShareState::Active(peer_id) => {
            let peer_name = s
                .devices
                .iter()
                .find(|d| d.id == *peer_id)
                .map(|d| d.name.as_str())
                .unwrap_or("已配对设备");
            format!("已连接 · {peer_name}（双向共享中）")
        }
        ShareState::Paused => {
            if let Some(peer) = s
                .devices
                .iter()
                .find(|d| matches!(d.state, State::Connected))
            {
                format!("已连接 · {}（共享已暂停）", peer.name)
            } else {
                "共享已暂停 · 等待设备连接".into()
            }
        }
        ShareState::Unavailable(_) => "共享不可用 · 请检查系统权限".into(),
        ShareState::Idle => {
            if let Some(peer) = s
                .devices
                .iter()
                .find(|d| matches!(d.state, State::Connected))
            {
                format!("已连接 · {}", peer.name)
            } else {
                "等待配对设备连接…".into()
            }
        }
    }
}

pub fn install(
    state: Signal<Snapshot>,
    scene: Signal<Scene>,
    window_open: Signal<bool>,
    dispatch: Dispatcher,
) {
    desktop::set_quit_mode(QuitMode::Explicit);
    desktop::on_reopen(move || window_open.set(true));

    effect(move || {
        let s = state.get();
        let current_scene = scene.get();
        let summary = status_line(&s);
        let cfg = s.share_config;

        let toggle_label = if s.share_enabled {
            "暂停鼠标共享 (Esc)"
        } else {
            "恢复鼠标共享"
        };
        let toggle_next = !s.share_enabled;
        let toggle_dispatch = dispatch.clone();

        let edge_item = |label: &str, edge: Edge| {
            let d = dispatch.clone();
            MenuItem::new(label)
                .checked(cfg.edge == edge)
                .on_select(move || d(Command::SetShareConfig(ShareConfig { edge, hz: cfg.hz })))
        };

        let hz_item = |label: &str, hz: u32| {
            let d = dispatch.clone();
            MenuItem::new(label)
                .checked(cfg.hz == hz)
                .on_select(move || d(Command::SetShareConfig(ShareConfig { edge: cfg.edge, hz })))
        };

        let scene_item = |label: &str, target: Scene| {
            MenuItem::new(label)
                .checked(current_scene == target)
                .on_select(move || scene.set(target))
        };

        desktop::set_tray(
            tray()
                .icon(ImageSrc::svg_markup(BRAND))
                .tooltip(format!("Orvyn — {summary}"))
                .menu([
                    MenuItem::new(summary).disabled(true),
                    MenuItem::new(toggle_label)
                        .on_select(move || toggle_dispatch(Command::SetShareEnabled(toggle_next))),
                    MenuItem::separator(),
                    MenuItem::submenu(
                        "工作场景",
                        [
                            scene_item("双机开发（各用一屏）", Scene::Split),
                            scene_item("Mac 办公（Mac 双屏）", Scene::Both(Host::Mac)),
                            scene_item("Windows 游戏（Windows 双屏）", Scene::Both(Host::Windows)),
                        ],
                    ),
                    MenuItem::submenu(
                        "共享边缘",
                        [
                            edge_item("左侧", Edge::Left),
                            edge_item("右侧", Edge::Right),
                        ],
                    ),
                    MenuItem::submenu(
                        "发送频率",
                        [
                            hz_item("250 Hz", 250),
                            hz_item("500 Hz", 500),
                            hz_item("1000 Hz", 1000),
                        ],
                    ),
                    MenuItem::separator(),
                    MenuItem::new("打开 Orvyn…").on_select(move || window_open.set(true)),
                    MenuItem::new("退出 Orvyn").on_select(desktop::quit),
                ]),
        );
    });
}
