//! Permission changes stay ordered even when the regular UI queue is saturated.
use super::*;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
};

impl AutomationEdit {
    pub(super) fn restricts(&self) -> bool {
        matches!(
            self,
            Self::Pause(true) | Self::Hardware(_, false) | Self::Enable(_, false) | Self::Remove(_)
        )
    }
}
impl Command {
    pub(super) fn restricts(&self) -> bool {
        matches!(
            self,
            Self::Forget(_)
                | Self::SetRelay(None)
                | Self::SetKvmAutoRelay(false)
                | Self::SetCliEnabled(false)
                | Self::SetAllPaused(true)
                | Self::SetShareEnabled(false)
                | Self::SetKeyboard(false)
                | Self::SetSendInput(_, false)
                | Self::SetRemoteLock(_, false)
                | Self::SetSyncLock(false)
                | Self::SetReceiveInput(_, false)
                | Self::SetClipboard(_, false)
                | Self::SetClipboardMode(ClipboardMode::LocalFirst)
                | Self::AddClipboardExcludedApp(_)
                | Self::SetAudioRoute { target: None, .. }
                | Self::SetAudioSink(None)
                | Self::SetAudioReceive(_, false)
                | Self::SetAudioAllowSend(_, false)
                | Self::SetAudioMuted(_, true)
                | Self::SetAutoClipboard(false)
                | Self::SetDirectFiles(_, false)
                | Self::SetConfirmFiles(_, true)
                | Self::SetGame(_, false)
        ) || matches!(self, Self::Automation(edit) if edit.restricts())
    }
    pub(super) fn control(&self) -> bool {
        self.restricts()
            || matches!(
                self,
                Self::SetCliEnabled(_)
                    | Self::SetAllPaused(_)
                    | Self::SetRelay(_)
                    | Self::SetKvmAutoRelay(_)
                    | Self::CycleKvm(_)
                    | Self::Automation(_)
                    | Self::Pair(_)
                    | Self::File(_, FileAction::Cancel(_) | FileAction::Accept(_))
                    | Self::Monitor { grant: Some(_), .. }
                    | Self::RetryPermissions
                    | Self::SetShareEnabled(_)
                    | Self::SetKeyboard(_)
                    | Self::SetSendInput(..)
                    | Self::SetRemoteLock(..)
                    | Self::SetSyncLock(_)
                    | Self::LocalScreenLocked
                    | Self::LocalScreenUnlocked
                    | Self::LockAllPeers
                    | Self::SetReceiveInput(..)
                    | Self::SetClipboard(..)
                    | Self::SetClipboardMode(_)
                    | Self::AddClipboardExcludedApp(_)
                    | Self::RemoveClipboardExcludedApp(_)
                    | Self::SetAudioRoute { .. }
                    | Self::SetAudioSink(_)
                    | Self::SetAudioReceive(..)
                    | Self::SetAudioAllowSend(..)
                    | Self::SetAudioVolume(..)
                    | Self::SetAudioMuted(..)
                    | Self::SetAudioMode(_)
                    | Self::SetAudioMuteLocal(_)
                    | Self::SetAutoClipboard(_)
                    | Self::SetDirectFiles(..)
                    | Self::SetGame(..)
                    | Self::Cancel(..)
                    | Self::Allow(..)
                    | Self::ResumeStartup
            )
    }
}

// Overwrite the first byte of the already allocated session marker. A full
// volume may prevent allocating a new sidecar. Do not truncate before writing.
pub(super) fn pending(file: &mut File) -> Result<bool> {
    file.rewind()?;
    let mut byte = [0];
    Ok(file.read(&mut byte)? == 1 && byte[0] == b'!')
}
#[derive(Default)]
pub(super) struct Protection {
    pub marker: Option<File>,
    pub dirty: bool,
    pub review: bool,
}
impl Protection {
    pub fn startup(guard: &mut File, vault: &mut Vault) -> Result<Self> {
        let review = pending(guard)?;
        if review {
            vault.cli_enabled = false;
            vault.options.all_paused = true;
        }
        Ok(Self {
            review,
            marker: Some(guard.try_clone()?),
            dirty: false,
        })
    }
    pub fn mark(&mut self, pending: bool) -> Result<()> {
        if let Some(f) = &mut self.marker {
            f.seek(SeekFrom::Start(0))?;
            if pending {
                f.write_all(b"!")?;
            } else {
                let boot = actor::current_boot_id();
                let bytes = boot.as_deref().unwrap_or("\0").as_bytes();
                f.write_all(bytes)?;
                f.set_len(bytes.len() as u64)?;
            }
            f.sync_data()?;
        }
        Ok(())
    }
}
impl Hub {
    pub(super) fn pause_all(&mut self) {
        self.stop_share();
        self.files.clear();
        self.live.clear();
        self.dialing.clear();
        self.retry.clear();
        self.automation.reset();
    }
    pub(super) fn retry_permissions(&mut self) {
        if self.protection.dirty {
            let _ = self.persist(self.vault.clone());
        }
    }
}
