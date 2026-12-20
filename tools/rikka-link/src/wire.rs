//! Fixed-width v1 test records. No native input APIs or user-supplied key data.
use rikka_core::Motion;
use rikka_core::pointer::{Button, Snapshot, Source};
use std::io::{Error, ErrorKind};

pub const COUNT: u64 = 1000;
pub const SIZE: usize = 32;

pub fn encode(s: Snapshot) -> [u8; SIZE] {
    let mut bytes = [0; SIZE];
    for (dst, n) in bytes.as_chunks_mut::<8>().0.iter_mut().zip([
        s.motion.seq,
        s.motion.x as u64,
        s.motion.y as u64,
        s.after,
    ]) {
        dst.copy_from_slice(&n.to_be_bytes());
    }
    bytes
}

pub fn decode(bytes: &[u8]) -> std::io::Result<Snapshot> {
    if bytes.len() != SIZE {
        return Err(Error::from(ErrorKind::InvalidData));
    }
    let word = |i: usize| u64::from_be_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap());
    // A new QUIC connection scopes the epoch. One incoming trace per connection.
    Ok(Snapshot {
        motion: Motion {
            seq: word(0),
            x: word(1) as i64,
            y: word(2) as i64,
            epoch: 0,
        },
        after: word(3),
    })
}

#[derive(Clone, Copy)]
pub struct Frame {
    pub position: Snapshot,
    pub button: Option<Button>,
    pub key: Option<bool>,
}

pub fn trace(count: u64) -> Vec<Frame> {
    let mut source = Source::default();
    (1..=count)
        .map(|i| {
            let position = source
                .sample(
                    if i % 160 < 80 { 4 } else { -3 },
                    if i % 200 < 100 { 2 } else { -2 },
                )
                .unwrap();
            let button = match i % 250 {
                75 | 175 => Some(Button {
                    usage: 1,
                    down: i % 250 == 75,
                }),
                _ => None,
            };
            if let Some(b) = button {
                source.button(b).unwrap();
            }
            let key = match i % 250 {
                50 => Some(true),
                200 => Some(false),
                _ => None,
            };
            Frame {
                position,
                button,
                key,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        for f in trace(COUNT) {
            assert_eq!(decode(&encode(f.position)).unwrap(), f.position);
        }
        assert!(decode(&[0; 31]).is_err());
        assert!(decode(&[0; 33]).is_err());
    }
}
