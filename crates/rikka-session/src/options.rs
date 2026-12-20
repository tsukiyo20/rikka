//! Per-peer grants and sharing preferences. Revocations take effect even on write failure.
use super::*;

#[derive(Clone, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    // Earlier builds marked this complete simply by pairing.
    #[serde(rename = "guided_setup_done")]
    pub setup_done: bool,
    pub drop_destinations: BTreeMap<Id, DropDestination>,
    pub direct_files: Option<Id>,
    pub rules: Vec<Rule>,
    pub automation_paused: bool,
    pub corners: bool,
    pub fullscreen: bool,
    pub speed: BTreeMap<Id, u16>,
    pub game: BTreeSet<Id>,
    pub block_send: BTreeSet<Id>,
    pub block_receive: BTreeSet<Id>,
    pub clipboard: BTreeSet<Id>,
}

impl Hub {
    pub(super) fn update_options(&mut self, cmd: Command) -> bool {
        let mut next = self.vault.clone();
        match cmd {
            Command::SetupDone(v) => next.options.setup_done = v,
            Command::SetCorners(v) => next.options.corners = v,
            Command::SetFullscreen(v) => next.options.fullscreen = v,
            Command::SetSendInput(id, enabled) if next.trusted.contains_key(&id) => {
                if enabled {
                    next.options.block_send.remove(&id);
                } else {
                    self.vault.options.block_send.insert(id.clone());
                    next.options.block_send.insert(id);
                }
            }
            Command::SetReceiveInput(id, enabled) if next.trusted.contains_key(&id) => {
                if enabled {
                    next.options.block_receive.remove(&id);
                } else {
                    self.vault.options.block_receive.insert(id.clone());
                    next.options.block_receive.insert(id);
                }
            }
            Command::SetSpeed(id, v)
                if next.trusted.contains_key(&id) && (50..=200).contains(&v) =>
            {
                next.options.speed.insert(id, v);
            }
            Command::SetGame(id, true) if next.trusted.contains_key(&id) => {
                next.options.game.insert(id);
            }
            Command::SetGame(id, false) => {
                self.vault.options.game.remove(&id);
                next.options.game.remove(&id);
            }
            Command::SetDropDestination(id, dest) if next.trusted.contains_key(&id) => {
                if matches!(&dest, DropDestination::Folder(p) if !p.is_absolute() || p.to_str().is_none())
                {
                    return false;
                }
                next.options.drop_destinations.insert(id, dest);
            }
            Command::SetDirectFiles(id, true) if next.trusted.contains_key(&id) => {
                next.options.direct_files = Some(id)
            }
            Command::SetDirectFiles(id, false)
                if next.options.direct_files.as_ref() == Some(&id) =>
            {
                self.vault.options.direct_files = None;
                next.options.direct_files = None;
            }
            Command::SetClipboard(id, true) if next.trusted.contains_key(&id) => {
                next.options.clipboard.insert(id);
            }
            Command::SetClipboard(id, false) => {
                self.vault.options.clipboard.remove(&id);
                next.options.clipboard.remove(&id);
            }
            _ => return false,
        }
        if self.persist(next).is_err() {
            self.notice = "无法保存协同设置。".into();
        }
        true
    }
}
