use super::*;
use rikka_audio::protocol::{AudioPacket, AudioPayload, Codec, PACKET_I16_LEN};
use std::sync::atomic::Ordering;

#[tokio::test]
async fn audio_requires_bilateral_consent_prevents_loopback_and_delivers_datagrams() -> Result<()> {
    let mut a = Node::new("MainMac", Vault::new()?)?;
    let mut b = Node::new("SidePC", Vault::new()?)?;
    a.hub.audio.simulated = true;
    b.hub.audio.simulated = true;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();

    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;

    // Disable mock input sharing on A so the standby QUIC datagram reader handles
    // incoming audio datagrams directly (mock_share does not poll read_datagram).
    a.command(Command::SetShareEnabled(false));
    // Selecting A as the desk Audio Output Hub activates B -> A in one click.
    a.command(Command::SetAudioSink(Some(aid.clone())));
    a.command(Command::SetAudioVolume(bid.clone(), 80));
    timeout(Duration::from_secs(3), async {
        while !(a.hub.audio.receiving.contains(&bid) && b.hub.audio.sending.contains(&aid)) {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await??;
    assert_eq!(
        b.hub.audio.active_codec.load(Ordering::Relaxed),
        Codec::Opus as u8,
        "default mode between modern peers should negotiate Opus"
    );

    // Switching mode on A syncs both A and B to LosslessPcm live.
    a.command(Command::SetAudioMode(AudioMode::LosslessPcm));
    timeout(Duration::from_secs(3), async {
        while b.hub.vault.options.audio_mode != AudioMode::LosslessPcm
            || b.hub.audio.active_codec.load(Ordering::Relaxed) != Codec::Pcm16Le as u8
        {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await??;

    // Switching mode back on B (the sender) also syncs A and the live link back to Opus.
    b.command(Command::SetAudioMode(AudioMode::Opus));
    timeout(Duration::from_secs(3), async {
        while a.hub.vault.options.audio_mode != AudioMode::Opus
            || b.hub.audio.active_codec.load(Ordering::Relaxed) != Codec::Opus as u8
        {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await??;

    // Send a real 5 ms PCM datagram over QUIC from B -> A and verify delivery.
    let pkt = AudioPacket {
        epoch: 1,
        seq: 1,
        codec: Codec::Pcm16Le,
        flags: 0,
        payload: AudioPayload::Pcm(vec![1234; PACKET_I16_LEN]),
    };
    let mut wire = Vec::new();
    pkt.encode(&mut wire);
    b.hub.live[&aid]
        .conn
        .send_datagram(wire.into())
        .expect("send audio datagram");
    timeout(Duration::from_secs(3), async {
        while a.hub.audio.received_packets.load(Ordering::Relaxed) == 0 {
            tokio::select! {
                r = a.step() => r?,
                _ = tokio::time::sleep(Duration::from_millis(20)) => {}
            }
        }
        Ok::<_, Error>(())
    })
    .await??;

    // One-click direction reversal from A: select B as the Audio Output Hub.
    // A switches to sending and B switches to receiving cleanly with zero loopback.
    a.command(Command::SetAudioSink(Some(bid.clone())));
    timeout(Duration::from_secs(3), async {
        while !(a.hub.audio.sending.contains(&bid) && b.hub.audio.receiving.contains(&aid)) {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await??;
    assert!(!a.hub.audio.receiving.contains(&bid));
    assert!(!b.hub.audio.sending.contains(&aid));

    // Turning off the Audio Output Hub from B stops both sides immediately.
    b.command(Command::SetAudioSink(None));
    timeout(Duration::from_secs(3), async {
        while !a.hub.audio.sending.is_empty() || !b.hub.audio.receiving.is_empty() {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn audio_crash_guard_disables_persisted_audio_on_startup_after_uncleaned_marker() -> Result<()>
{
    let dir = tempfile::tempdir()?;
    let guard_path = dir.path().join("audio-init.guard");

    let peer_id = Id::from("peer-crash-test");
    let mut vault = Vault::new()?;
    vault.trusted.insert(
        peer_id.clone(),
        crate::store::TrustedDevice {
            name: "Peer".into(),
            os: "windows".into(),
            edge: Edge::Right,
            pos: None,
            hidden: false,
            displays: vec![],
        },
    );
    vault.options.audio_receive.insert(peer_id.clone());

    // Without a stale guard file, startup leaves persisted audio flags intact.
    assert!(!crate::audio::recover_from_crash_guard(
        &guard_path,
        &mut vault
    ));
    assert!(vault.options.audio_receive.contains(&peer_id));
    assert!(!vault.options.audio_block_send.contains(&peer_id));

    // Simulate a previous run that crashed while initializing native audio.
    std::fs::write(&guard_path, b"1")?;
    assert!(crate::audio::recover_from_crash_guard(
        &guard_path,
        &mut vault
    ));
    assert!(
        !guard_path.exists(),
        "guard file must be removed on recovery"
    );
    assert!(vault.options.audio_receive.is_empty());
    assert!(vault.options.audio_block_send.contains(&peer_id));

    // Reconciling with crash_tripped preserves the recovery notice for the UI.
    let mut node = Node::new("RecoveredMac", vault)?;
    node.hub.audio.configure_crash_guard(Some(guard_path), true);
    node.hub.reconcile_audio(&node.local);
    assert_eq!(
        node.hub.audio.last_error.as_deref(),
        Some(crate::audio::AUDIO_CRASH_RECOVERY_NOTICE)
    );
    Ok(())
}

#[test]
fn audio_crash_guard_cleans_up_on_normal_drop() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let guard_path = dir.path().join("audio-init.guard");

    {
        let mut audio = crate::audio::AudioHub::default();
        audio.configure_crash_guard(Some(guard_path.clone()), false);
        audio.arm_guard();
        assert!(guard_path.exists(), "arming guard must create marker file");
    }

    assert!(
        !guard_path.exists(),
        "clean AudioHub drop must remove marker file so normal exit never trips recovery"
    );
    Ok(())
}

#[test]
fn per_device_audio_routes_support_independent_headphone_groups_and_prevent_loops() {
    let mut opts = Options::default();
    let (a, b, c, d): (Id, Id, Id, Id) = ("A".into(), "B".into(), "C".into(), "D".into());

    // Scenario 2 & 3: C -> A and D -> B run simultaneously with zero interference.
    opts.set_audio_route(c.clone(), Some(a.clone()));
    opts.set_audio_route(d.clone(), Some(b.clone()));
    assert_eq!(opts.audio_routes.get(&c), Some(&a));
    assert_eq!(opts.audio_routes.get(&d), Some(&b));
    assert!(!opts.audio_routes.contains_key(&a));
    assert!(!opts.audio_routes.contains_key(&b));

    // Reversing A -> C must automatically clear C -> A (no loopback).
    opts.set_audio_route(a.clone(), Some(c.clone()));
    assert_eq!(opts.audio_routes.get(&a), Some(&c));
    assert!(!opts.audio_routes.contains_key(&c));
    // Independent group D -> B stays intact!
    assert_eq!(opts.audio_routes.get(&d), Some(&b));

    // Attempting to make D forward into A (while A -> C) resets A to local so
    // no 2-hop chain D -> A -> C can ever form.
    opts.set_audio_route(d.clone(), Some(a.clone()));
    assert_eq!(opts.audio_routes.get(&d), Some(&a));
    assert!(!opts.audio_routes.contains_key(&a));
}
