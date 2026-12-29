//! Narrow adapter from local automation to ordinary desktop session commands.
use rikka_ipc::{Reply, Request};
use rikka_session::{Client, Command, Snapshot, State, SwitchStatus};
use serde_json::json;

pub async fn start(mut client: Client) {
    // A second launch or a recovery prompt must not replace the active endpoint.
    if !client.snapshot().ready {
        loop {
            let Some(snapshot) = client.changed().await else {
                return;
            };
            if snapshot.ready {
                break;
            }
        }
    }
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(move || {
        if let Err(e) = std::thread::Builder::new()
            .name("rikka-cli".into())
            .spawn(move || {
                if let Err(e) = rikka_ipc::serve(rikka_session::application_id(), |req| {
                    dispatch(&client.snapshot(), req, |cmd| client.try_send(cmd))
                }) {
                    tracing::warn!(error=%e,"CLI unavailable");
                }
            })
        {
            tracing::warn!(error=%e,"CLI thread unavailable");
        }
    });
}

fn dispatch(s: &Snapshot, req: Request, queue: impl FnOnce(Command) -> bool) -> Reply {
    if !s.ready || s.recovery {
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
