//! Keep NSH-compatible display identifiers and top-left point coordinates
//! even when no window or graphics engine has ever been created.
use nsh_core::desktop::DisplayId;
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_foundation::{NSNumber, ns_string};
use rikka_session::{Command, DisplayInfo};

pub(super) fn refresh(mtm: MainThreadMarker) {
    let screens = NSScreen::screens(mtm);
    let Some(main) = screens.firstObject() else {
        return;
    };
    let top = main.frame().size.height;
    let displays = screens
        .iter()
        .map(|s| {
            let f = s.frame();
            let id = s
                .deviceDescription()
                .objectForKey(ns_string!("NSScreenNumber"))
                .and_then(|v| v.downcast::<NSNumber>().ok())
                .map(|v| crate::monitors::mac::stable_id(v.unsignedIntValue()))
                .unwrap_or_else(|| format!("{:?}", DisplayId::default()));
            DisplayInfo {
                id,
                name: s.localizedName().to_string(),
                x: f.origin.x.round() as i32,
                y: (top - f.origin.y - f.size.height).round() as i32,
                width: f.size.width.round().max(32.) as i32,
                height: f.size.height.round().max(32.) as i32,
                primary: f.origin.x == 0. && f.origin.y == 0.,
                scale: s.backingScaleFactor() as f32,
                hidden: false,
                probe: Default::default(),
            }
        })
        .collect();
    super::CORE
        .get()
        .unwrap()
        .send(Command::ReportLocalDisplays(displays));
    crate::monitors::refresh();
}
