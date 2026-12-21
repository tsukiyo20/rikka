use super::devices::Dispatcher;
use crate::{i18n::Strings, ui::*};
use nsh_core::{
    element::{pick_paths, pick_save_path},
    file_dialog::{OpenDialog, SaveDialog},
    prelude::*,
};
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
                    if let Ok(Some(path)) =
                        pick_save_path(SaveDialog::new().file_name("Rikka.json")).await
                    {
                        send(Command::ExportSettings(path));
                    }
                });
            }))
            .child(action(t.import, Kind::Quiet, move || {
                let send = send.clone();
                spawn(async move {
                    if let Ok(Some(mut paths)) = pick_paths(OpenDialog::files()).await
                        && let Some(path) = paths.pop()
                    {
                        send(Command::ImportSettings(path));
                    }
                });
            })),
    )
}

pub fn confirm_modal(t: &'static Strings, status: Status, send: Dispatcher) -> Option<View> {
    if status != Status::Confirm {
        return None;
    }
    let cancel = send.clone();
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
    ))
}
