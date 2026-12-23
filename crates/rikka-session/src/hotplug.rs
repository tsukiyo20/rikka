//! Coalesce OS hotplug bursts before publishing topology to peers or automation.
use super::*;
use tokio::time::{Instant, sleep_until};

#[derive(Default)]
pub(super) struct Hotplug {
    published: Option<Vec<DisplayInfo>>,
    pending: Option<(Instant, Vec<DisplayInfo>)>,
    probes: Vec<(String, Probe)>,
}
impl Hotplug {
    pub fn filter(&mut self, cmd: Command) -> Option<Command> {
        match cmd {
            Command::ReportLocalDisplays(list) => {
                if !layout::valid_displays(&list) {
                    return None;
                }
                if self.published.is_none() {
                    self.published = Some(list.clone());
                    return Some(Command::ReportLocalDisplays(list));
                }
                if self.published.as_ref() == Some(&list) {
                    self.pending = None;
                } else if !self.pending.as_ref().is_some_and(|(_, v)| *v == list) {
                    self.pending = Some((Instant::now() + Duration::from_millis(1500), list));
                }
                None
            }
            Command::ProbeResults(ref probes) => {
                self.probes.clone_from(probes);
                Some(cmd)
            }
            _ => Some(cmd),
        }
    }
    pub async fn settled(&mut self) -> Command {
        let Some((deadline, _)) = &self.pending else {
            return std::future::pending().await;
        };
        sleep_until(*deadline).await;
        let (_, mut list) = self.pending.take().unwrap();
        self.published = Some(list.clone());
        // A hardware probe may finish before the new screen has been committed.
        for display in &mut list {
            if let Some((_, p)) = self.probes.iter().find(|(id, _)| *id == display.id) {
                display.probe = p.clone();
                display.resolve_name();
            }
        }
        Command::ReportLocalDisplays(list)
    }
}
