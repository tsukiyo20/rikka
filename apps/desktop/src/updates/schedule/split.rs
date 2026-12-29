//! The accessory owns the persisted schedule and its only alarm. The child
//! owns install consent, progress and recovery UI. Never mirror the timer.
use super::*;
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct Status {
    enabled: bool,
    failed: bool,
    offer: Option<String>,
    badge: Option<String>,
}
#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Action {
    Toggle(bool),
    Manual(bool),
    Current(bool),
    Later(String),
    Busy(bool),
    Dismiss,
}
#[derive(Clone, Default)]
struct RemoteBusy(bool);
pub(super) fn busy() -> bool {
    global::<RemoteBusy>().get().0
}

pub(super) fn send(a: Action) -> bool {
    if let Some(c) = crate::CLIENT.get() {
        c.action(crate::split::shell::Action::Update(a));
        return true;
    }
    false
}

pub(crate) fn apply(a: Action) {
    match a {
        Action::Toggle(v) => toggle(v),
        Action::Manual(beta) => manual(beta),
        Action::Current(beta) => current(beta),
        Action::Later(v) => later(&v),
        Action::Busy(v) => global::<RemoteBusy>().set(RemoteBusy(v)),
        Action::Dismiss => super::super::recovery::clear_state(),
    }
}

pub(crate) fn status() -> Status {
    let (enabled, failed, offer) = preferences();
    Status {
        enabled,
        failed,
        offer,
        badge: notice(),
    }
}
pub(crate) fn mirror(value: Status) {
    global::<Schedule>().update(|s| {
        s.saved.disabled = !value.enabled;
        s.saved.offer = value.offer;
        s.save_failed = value.failed;
    });
    global::<Badge>().set(Badge(value.badge));
}
pub(crate) fn install_remote() {
    effect(move || {
        send(Action::Busy(super::super::progress::busy().is_some()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[component]
    fn RemoteFixture() -> impl IntoElement {
        let mut armed = Schedule::default();
        armed.observe(false, true, 100);
        global::<Schedule>().set(armed);
        nsh_core::element::desktop::window().id("main").content(|| {
            view()
                .child(crate::ui::action("Pause", crate::ui::Kind::Quiet, || {
                    apply(Action::Busy(true))
                }))
                .child(crate::ui::action("Detach", crate::ui::Kind::Quiet, || {
                    apply(Action::Busy(false))
                }))
                .child(dynamic(|| {
                    let s = global::<Schedule>().get();
                    text(format!(
                        "deadline {:?}",
                        s.deadline(super::super::blocked())
                    ))
                }))
        })
    }
    #[test]
    fn child_install_blocks_and_detach_rearms_original_timer() {
        use nsh_testing::{Headless, windowed_root};
        let mut app = Headless::start(nsh_engine::EngineConfig::new(
            windowed_root::<RemoteFixture>(),
        ))
        .unwrap();
        app.wait_for("deadline Some(130)").unwrap();
        app.press("Pause").unwrap();
        app.wait_for("deadline None").unwrap();
        app.press("Detach").unwrap();
        app.wait_for("deadline Some(130)").unwrap();
    }
}
