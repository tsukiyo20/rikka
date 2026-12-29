//! Narrow adapter from local automation to ordinary desktop session commands.
use rikka_ipc::{Reply, Request};
use rikka_session::{Client, Command, Snapshot, State, SwitchStatus};
use serde_json::json;

use std::sync::Mutex;

static SERVER: Mutex<Option<rikka_ipc::Server>> = Mutex::new(None);

pub fn stop() {
    if let Some(server) = SERVER.lock().unwrap().take()
        && let Err(error) = server.stop()
    {
        tracing::warn!(%error, "CLI cleanup failed");
    }
}

// Called only on a ready/setting transition. A secondary launch must never
// remove the current owner's credentials.
pub fn reconcile(client: &Client, enabled: Option<bool>) -> bool {
    let Some(enabled) = enabled else {
        stop();
        return false;
    };
    let mut slot = SERVER.lock().unwrap();
    let id = rikka_session::application_id();
    let result = if enabled {
        if slot.is_some() {
            return false;
        }
        let client = client.clone();
        rikka_ipc::Server::start(id, move |req| {
            dispatch(&client.snapshot(), req, |cmd| client.try_send(cmd))
        })
        .map(|server| *slot = Some(server))
    } else if let Some(server) = slot.take() {
        server.stop()
    } else {
        rikka_ipc::clear_stale_endpoint(id)
    };
    if let Err(error) = result {
        tracing::warn!(%error, "Could not update CLI service");
        return true;
    }
    false
}

pub fn desired(s: &Snapshot) -> Option<bool> {
    (s.ready && !s.recovery && !s.service_stopped).then_some(s.cli_enabled)
}

fn dispatch(s: &Snapshot, req: Request, queue: impl FnOnce(Command) -> bool) -> Reply {
    if desired(s) != Some(true) {
        return Err("Session unavailable".into());
    }
    let busy = s.switch_status == SwitchStatus::Pending;
    let command = match req {
        Request::Status => {
            return Ok(json!({
                "workspace":s.current_preset,
                "switching":busy,
                "paused":s.options.all_paused,
                "input_enabled":s.share_enabled,
                "locked":s.screen_locked,
                "connected":s.devices.iter().filter(|d|d.trusted && d.state==State::Connected).count(),
            }));
        }
        Request::List => {
            return Ok(json!(
                s.presets
                    .iter()
                    .map(|name| {
                        let scene = s.scenes.get(name);
                        json!({
                            "name":name,
                            "current":s.current_preset.as_ref()==Some(name),
                            "available":!busy && (scene.is_some() || s.layout_only.contains(name)),
                            "inputs":scene.map(|v|v.destinations(s)).unwrap_or_default()
                        })
                    })
                    .collect::<Vec<_>>()
            ));
        }
        Request::Pause => Command::SetAllPaused(true),
        Request::LockAll => Command::LockAllPeers,
        _ if s.screen_locked || s.review_permissions || s.permissions_unsaved => {
            return Err("Unlock and review permissions in Rikka first".into());
        }
        Request::Resume => Command::SetAllPaused(false),
        Request::Switch { name, allow_inputs } => {
            if busy {
                return Err("A display switch is in progress".into());
            }
            if !s.presets.contains(&name) {
                return Err("Unknown workspace".into());
            }
            if s.devices.iter().any(|d| d.controlling) {
                return Err("Return control to this computer first".into());
            }
            if let Some(scene) = s.scenes.get(&name) {
                if !allow_inputs {
                    return Err(
                        "Review workspace list and pass --inputs to change monitor inputs".into(),
                    );
                }
                Command::SwitchPreset(scene.clone())
            } else if s.layout_only.contains(&name) {
                Command::ActivatePreset(name)
            } else {
                return Err("Workspace unavailable with the current devices or displays".into());
            }
        }
    };
    if !queue(command) {
        return Err("Session stopped or queue full".into());
    }
    Ok(json!({"queued":true}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ready() -> Snapshot {
        Snapshot {
            ready: true,
            cli_enabled: true,
            ..Default::default()
        }
    }
    fn switch() -> Request {
        Request::Switch {
            name: "Focus".into(),
            allow_inputs: false,
        }
    }
    #[test]
    fn disabled_or_inactive_session_rejects_even_authenticated_requests() {
        let mut s = Snapshot::default();
        assert_eq!(desired(&s), None);
        s.ready = true;
        assert_eq!(desired(&s), Some(false));
        for req in [
            Request::Status,
            Request::List,
            Request::LockAll,
            Request::Resume,
            Request::Pause,
            switch(),
        ] {
            assert!(dispatch(&s, req, |_| panic!()).is_err());
        }
        s.cli_enabled = true;
        assert_eq!(desired(&s), Some(true));
        s.recovery = true;
        assert_eq!(desired(&s), None);
        s.recovery = false;
        s.service_stopped = true;
        assert_eq!(desired(&s), None);
    }

    #[test]
    fn queries_do_not_send_commands() {
        let s = ready();
        for cmd in [Request::List, Request::Status] {
            dispatch(&s, cmd, |_| panic!()).unwrap();
        }
    }
    #[test]
    fn switch_requires_an_available_layout() {
        let mut s = ready();
        assert!(dispatch(&s, switch(), |_| panic!()).is_err());
        s.presets.push("Focus".into());
        assert!(dispatch(&s, switch(), |_| panic!()).is_err());
        s.layout_only.insert("Focus".into());
        assert!(
            dispatch(
                &s,
                switch(),
                |cmd| matches!(cmd,Command::ActivatePreset(n) if n=="Focus")
            )
            .is_ok()
        );
        s.switch_status = SwitchStatus::Pending;
        assert!(dispatch(&s, switch(), |_| panic!()).is_err());
    }
    #[test]
    fn pause_resume_lock_and_refusal() {
        let mut s = ready();
        assert!(
            dispatch(&s, Request::Pause, |cmd| matches!(
                cmd,
                Command::SetAllPaused(true)
            ))
            .is_ok()
        );
        assert!(
            dispatch(&s, Request::Resume, |cmd| matches!(
                cmd,
                Command::SetAllPaused(false)
            ))
            .is_ok()
        );
        assert!(
            dispatch(&s, Request::LockAll, |cmd| matches!(
                cmd,
                Command::LockAllPeers
            ))
            .is_ok()
        );
        assert!(dispatch(&s, Request::Pause, |_| false).is_err());
        s.review_permissions = true;
        assert!(dispatch(&s, Request::Resume, |_| panic!()).is_err());
        s.review_permissions = false;
        s.screen_locked = true;
        assert!(dispatch(&s, Request::Resume, |_| panic!()).is_err());
        s.ready = false;
        assert!(dispatch(&s, Request::LockAll, |_| panic!()).is_err());
    }
}
