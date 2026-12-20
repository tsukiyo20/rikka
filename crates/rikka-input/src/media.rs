//! macOS NX_SUBTYPE_AUX_CONTROL_BUTTONS events. Ignore all other system events.
use super::mac::Event;
use crate::{Result, keys::MEDIA};
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};

fn decode(data: isize) -> Option<(i32, bool, bool)> {
    let nx = (data >> 16) as u16;
    let nx = match nx {
        19 => 17,
        20 => 18,
        other => other,
    };
    let scan = MEDIA.iter().find(|m| m.2 == nx)?.0;
    let down = match (data >> 8) & 255 {
        10 => true,
        11 => false,
        _ => return None,
    };
    Some((scan, down, data & 1 != 0))
}

pub(super) fn read(event: Event) -> Option<(i32, bool, bool)> {
    autoreleasepool(|_| {
        // SAFETY: borrowed CGEventRef is valid for the synchronous tap callback.
        let ns = NSEvent::eventWithCGEvent(unsafe { &*event.cast() })?;
        if ns.r#type() != NSEventType::SystemDefined || ns.subtype().0 != 8 {
            return None;
        }
        decode(ns.data1())
    })
}

fn with_event<T>(nx: u16, down: bool, repeat: bool, action: impl FnOnce(Event) -> T) -> Result<T> {
    autoreleasepool(|_| {
        let flags = if down { 0xa00 } else { 0xb00 };
        let data = ((nx as isize) << 16) | flags | isize::from(repeat);
        let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::SystemDefined,
            Default::default(),
            NSEventModifierFlags(flags as usize),
            0., 0, None, 8, data, -1,
        )
        .and_then(|n| n.CGEvent())
        .ok_or("cannot create media key event")?;
        Ok(action(std::ptr::from_ref(&*event).cast_mut().cast()))
    })
}
pub(super) fn send(nx: u16, down: bool, repeat: bool) -> Result<()> {
    with_event(nx, down, repeat, super::mac::post_borrowed)
}

#[test]
fn media_round_trip_without_posting() {
    for &(scan, _, nx) in MEDIA {
        for (down, repeat) in [(true, false), (true, true), (false, false)] {
            assert_eq!(
                with_event(nx, down, repeat, read).unwrap(),
                Some((scan, down, repeat))
            );
        }
    }
    assert_eq!(decode((2 << 16) | 0xa00), None);
    assert_eq!(decode((19 << 16) | 0xa00), Some((0x119, true, false)));
    assert_eq!(decode(0x0c00), None);
}
