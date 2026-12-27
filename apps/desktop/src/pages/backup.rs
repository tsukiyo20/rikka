use super::devices::Dispatcher;
use crate::{i18n::Strings, ui::*};
use nsh_core::{file_dialog::FileDialog, prelude::*};
use rikka_session::{BackupStatus as Status, Command};

pub fn row(t: &'static Strings, status: Status, send: Dispatcher) -> View {
    let buttons = view().flex_row().gap(px(8.));
    let other = send.clone();
    let hint = match status {
        Status::Busy | Status::Confirm => return setting_row(t.backup, t.scope, pill("…")),
        Status::Failed => t.backup_error,
        Status::Restored => t.restored,
        Status::Saved => t.saved,
        _ => t.scope,
    };
    setting_row(
        t.backup,
        hint,
        buttons
            .child(action(t.export, Kind::Quiet, move || {
                let send = other.clone();
                spawn(async move {
                    match FileDialog::new().file_name("Rikka.json").save_file().await {
                        Ok(Some(mut path)) => {
                            if !path
                                .extension()
                                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                            {
                                let mut os = path.into_os_string();
                                os.push(".json");
                                path = std::path::PathBuf::from(os);
                            }
                            send(Command::ExportSettings(path));
                        }
                        Ok(None) => {}
                        Err(err) => {
                            tracing::warn!(error = ?err, "settings export save dialog failed");
                        }
                    }
                });
            }))
            .child(action(t.import, Kind::Quiet, move || {
                let send = send.clone();
                spawn(async move {
                    match FileDialog::new().open_file().await {
                        Ok(Some(path)) => send(Command::ImportSettings(path)),
                        Ok(None) => {}
                        Err(err) => {
                            tracing::warn!(error = ?err, "settings import open dialog failed");
                        }
                    }
                });
            })),
    )
}

pub fn confirm_modal(t: &'static Strings, status: Status, send: Dispatcher) -> Option<AnyElement> {
    if status != Status::Confirm {
        return None;
    }
    let cancel = send.clone();
    let esc_cancel = send.clone();
    Some(modal(
        t.apply_backup,
        view().child(caption(t.scope)),
        view()
            .child(action(t.dev_cancel, Kind::Quiet, move || {
                cancel(Command::ConfirmImport(false))
            }))
            .child(action(t.restore, Kind::Primary, move || {
                send(Command::ConfirmImport(true))
            })),
        move || esc_cancel(Command::ConfirmImport(false)),
    ))
}
