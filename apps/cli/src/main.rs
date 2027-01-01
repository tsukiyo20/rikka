use rikka_ipc::Request;
use std::process::ExitCode;

const HELP: &str = "Usage: rikka <command>

  status                            Show sharing and workspace state
  workspace list                    List saved workspaces and input changes
  workspace switch NAME [--inputs]  Apply a saved workspace (opt in to DDC)
  pause                             Pause all sharing
  resume                            Lift the global pause
  lock-all                          Lock this computer and eligible connected peers

Returns JSON. A queued action may still fail later. Start the rikka desktop app first.";

fn parse(args: &[String]) -> Option<Request> {
    match args {
        [cmd] => match cmd.as_str() {
            "status" => Some(Request::Status),
            "pause" => Some(Request::Pause),
            "resume" => Some(Request::Resume),
            "lock-all" => Some(Request::LockAll),
            _ => None,
        },
        [group, cmd] if group == "workspace" && cmd == "list" => Some(Request::List),
        [group, cmd, name, flags @ ..]
            if group == "workspace"
                && cmd == "switch"
                && !name.trim().is_empty()
                && (flags.is_empty() || flags == ["--inputs"]) =>
        {
            Some(Request::Switch {
                name: name.clone(),
                allow_inputs: !flags.is_empty(),
            })
        }
        _ => None,
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args == ["--version"] {
        println!("rikka {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let Some(command) = parse(&args) else {
        eprintln!("{HELP}");
        return ExitCode::from(2);
    };
    let profile = std::env::var("RIKKA_PROFILE").unwrap_or_else(|_| "app".into());
    if !matches!(profile.as_str(), "app" | "test" | "dev") {
        eprintln!("RIKKA_PROFILE must be app, test or dev");
        return ExitCode::from(2);
    }
    match rikka_ipc::request(&format!("com.rikka.{profile}"), &command) {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", serde_json::json!({"error":error}));
            ExitCode::FAILURE
        }
    }
}

#[test]
fn exact_commands_and_explicit_input_consent() {
    let read = |s: &[&str]| parse(&s.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    assert_eq!(
        read(&["workspace", "switch", "专注 A"]),
        Some(Request::Switch {
            name: "专注 A".into(),
            allow_inputs: false
        })
    );
    assert!(matches!(
        read(&["workspace", "switch", "Work", "--inputs"]),
        Some(Request::Switch {
            allow_inputs: true,
            ..
        })
    ));
    for invalid in [
        &["workspace", "switch"][..],
        &["workspace", "switch", " "],
        &["workspace", "switch", "A", "--force"],
        &["lock-all", "now"],
        &["send"],
    ] {
        assert_eq!(read(invalid), None);
    }
}
