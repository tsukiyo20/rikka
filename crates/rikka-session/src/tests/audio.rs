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
    // Receiver opts in alone: nothing streams until sender also consents.
    a.command(Command::SetAudioReceive(bid.clone(), true));
    a.command(Command::SetAudioVolume(bid.clone(), 80));
    timeout(Duration::from_secs(3), async {
        while !b.hub.live.get(&aid).is_some_and(|l| l.audio_want) {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await??;
    assert!(!a.hub.audio.receiving.contains(&bid));
    assert!(!b.hub.audio.sending.contains(&aid));

    // Sender grants permission -> both sides activate in default Opus mode.
    b.command(Command::SetAudioAllowSend(aid.clone(), true));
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

    // Switching receiver preference to LosslessPcm updates sender codec live.
    a.command(Command::SetAudioMode(AudioMode::LosslessPcm));
    timeout(Duration::from_secs(3), async {
        while b.hub.audio.active_codec.load(Ordering::Relaxed) != Codec::Pcm16Le as u8 {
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

    // Anti-loopback: enabling reverse direction simultaneously must break ties
    // so both peers never send to each other at the same time.
    a.command(Command::SetAudioAllowSend(bid.clone(), true));
    b.command(Command::SetAudioReceive(aid.clone(), true));
    timeout(Duration::from_secs(3), async {
        while !(a.hub.live[&bid].audio_want && b.hub.live[&aid].audio_allow) {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await??;
    let a_sending = a.hub.audio.sending.contains(&bid);
    let b_sending = b.hub.audio.sending.contains(&aid);
    assert!(
        a_sending ^ b_sending,
        "exactly one direction must be active to prevent loopback: a={a_sending} b={b_sending}"
    );

    // Revoking on sender stops both sides immediately.
    b.command(Command::SetAudioAllowSend(aid.clone(), false));
    a.command(Command::SetAudioAllowSend(bid.clone(), false));
    timeout(Duration::from_secs(3), async {
        while !a.hub.audio.receiving.is_empty() || !b.hub.audio.receiving.is_empty() {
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
    vault.options.audio_receive.insert(peer_id.clone());
    vault.options.audio_allow_send.insert(peer_id.clone());

    // Without a stale guard file, startup leaves persisted audio flags intact.
    assert!(!crate::audio::recover_from_crash_guard(
        &guard_path,
        &mut vault
    ));
    assert!(vault.options.audio_receive.contains(&peer_id));
    assert!(vault.options.audio_allow_send.contains(&peer_id));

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
    assert!(vault.options.audio_allow_send.is_empty());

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
