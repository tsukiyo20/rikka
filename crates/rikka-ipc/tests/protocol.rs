//! Pin the control-v1 wire format independently of both applications.
use rikka_ipc::{Reply, Request};
use serde_json::json;

#[test]
fn request_names_and_input_consent_are_stable() {
    for (request, wire) in [
        (Request::Status, json!("status")),
        (Request::List, json!("list")),
        (Request::Pause, json!("pause")),
        (Request::Resume, json!("resume")),
        (Request::LockAll, json!("lock_all")),
        (
            Request::Switch {
                name: "工作 A".into(),
                allow_inputs: false,
            },
            json!({"switch":{"name":"工作 A","allow_inputs":false}}),
        ),
        (
            Request::Switch {
                name: "Studio".into(),
                allow_inputs: true,
            },
            json!({"switch":{"name":"Studio","allow_inputs":true}}),
        ),
    ] {
        assert_eq!(serde_json::to_value(&request).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Request>(wire).unwrap(), request);
    }
}

#[test]
fn unknown_actions_and_ambiguous_consent_are_rejected() {
    for wire in [
        json!("shutdown"),
        json!({"switch":{"name":"Studio"}}),
        json!({"switch":{"name":"Studio","allow_inputs":"true"}}),
        json!({"switch":{"name":"Studio","allow_inputs":false,"force":true}}),
    ] {
        assert!(serde_json::from_value::<Request>(wire).is_err());
    }
}

#[test]
fn rejection_is_distinct_from_a_successful_json_payload() {
    for (reply, wire) in [
        (Ok(json!({"queued":true})), json!({"Ok":{"queued":true}})),
        (Err("busy".to_owned()), json!({"Err":"busy"})),
    ] {
        assert_eq!(serde_json::to_value(&reply).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Reply>(wire).unwrap(), reply);
    }
}
