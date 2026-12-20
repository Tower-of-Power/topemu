// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    System,
    nes::{Nes, NesBootMedia, NesConfig, NesHostEvent, NromCart},
};
use top_host_api::{EventError, HostEvent, HostEventKind, StateContext, StateError, Time};

use super::NesSession;
use crate::{IntegrityClaim, WriteAck};

fn battery_rom() -> Vec<u8> {
    let mut image = vec![0xea; 16 + 0x4000];
    image[..16].fill(0);
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = 1;
    image[6] = 2;
    image[8] = 1;
    // BIT $2002; BPL wait; LDA #$42; STA $6000; JMP self.
    image[16..29].copy_from_slice(&[
        0x2c, 0x02, 0x20, 0x10, 0xfb, 0xa9, 0x42, 0x8d, 0x00, 0x60, 0x4c, 0x0a, 0xc0,
    ]);
    image[16 + 0x3ffa..].copy_from_slice(&[0x0a, 0xc0, 0x00, 0xc0, 0x0a, 0xc0]);
    image
}

fn session() -> NesSession {
    NesSession::boot(NesConfig::ntsc(), &battery_rom(), NonZeroU64::MIN).unwrap()
}

#[test]
fn predicted_battery_write_only_reaches_disk_queue_after_confirmed_frame() {
    let mut session = session();
    session.set_run_ahead(1).unwrap();
    session.run_frame().unwrap();
    assert_eq!(session.system().peek_cpu(0x6000), 0);
    assert_eq!(session.confirmed_save().unwrap()[0], 0);
    assert!(session.take_save_write().is_none());
    assert!(session.presented_output().video().next().is_some());
    assert!(session.presented_output().pcm().is_none());
    assert!(session.retained_output().pcm().is_some());

    session.run_frame().unwrap();
    assert_eq!(session.system().peek_cpu(0x6000), 0x42);
    let write = session.take_save_write().unwrap();
    assert_eq!(write.bytes()[0], 0x42);
    assert!(session.acknowledge_save(write.id(), WriteAck::Incomplete));
    let retry = session.take_save_write().unwrap();
    assert_eq!(retry.id(), write.id());
    assert_eq!(retry.bytes(), write.bytes());
}

#[test]
fn rewind_restores_machine_and_preserves_confirmed_save() {
    let mut session = session();
    session.configure_rewind(1 << 20, 8).unwrap();
    session.run_frame().unwrap();
    let first = session.state_hash().unwrap();
    session.run_frame().unwrap();
    let second = session.state_hash().unwrap();
    assert_eq!(session.rewind_available(), 2);

    session.rewind(1).unwrap();
    assert_eq!(session.state_hash().unwrap(), first);
    assert_eq!(session.system().peek_cpu(0x6000), 0);
    assert_eq!(session.confirmed_save().unwrap()[0], 0x42);
    session.run_frame().unwrap();
    assert_eq!(session.state_hash().unwrap(), second);
}

#[test]
fn movie_replays_pending_inputs_and_same_tick_attach_reset_and_pad_order() {
    let mut writer = session();
    let event_at = Time::nes(300);
    writer
        .push_port_event(
            Some(event_at),
            NesHostEvent::Pad {
                port: 1,
                buttons: 0xff,
            },
        )
        .unwrap();
    writer.begin_movie().unwrap();
    writer
        .push_event(HostEvent {
            at: Some(event_at),
            kind: HostEventKind::Pad {
                port: 0,
                buttons: 1 << 8,
            },
        })
        .unwrap();
    writer
        .push_port_event(
            Some(event_at),
            NesHostEvent::Attach {
                port: 0,
                connected: false,
            },
        )
        .unwrap();
    writer
        .push_port_event(Some(event_at), NesHostEvent::Reset)
        .unwrap();
    writer
        .push_port_event(
            Some(event_at),
            NesHostEvent::Attach {
                port: 0,
                connected: true,
            },
        )
        .unwrap();
    writer
        .push_port_event(
            Some(event_at),
            NesHostEvent::Pad {
                port: 0,
                buttons: 0x55,
            },
        )
        .unwrap();
    assert!(!writer.advance_to(Time::nes(100)).unwrap());
    assert_eq!(
        writer.push_port_event(Some(Time::nes(99)), NesHostEvent::Reset),
        Err(EventError::Past)
    );
    writer
        .push_port_event(
            Some(event_at),
            NesHostEvent::Pad {
                port: 1,
                buttons: 0x43,
            },
        )
        .unwrap();
    assert!(!writer.advance_to(Time::nes(1200)).unwrap());

    let movie = writer.finish_movie().unwrap();
    assert_eq!(movie.entries.len(), 6);
    let mut reader = session();
    movie.restore_start(&mut reader).unwrap();
    let mut cursor = 0;
    movie.replay_due(&mut reader, &mut cursor).unwrap();
    assert_eq!(cursor, 5);
    assert!(!reader.advance_to(Time::nes(100)).unwrap());
    movie.replay_due(&mut reader, &mut cursor).unwrap();
    assert_eq!(cursor, 6);
    assert!(!reader.advance_to(Time::nes(1200)).unwrap());
    assert_eq!(reader.state_hash().unwrap(), writer.state_hash().unwrap());
}

#[test]
fn peer_identity_binds_patch_order_and_initial_battery_bytes() {
    let boot = |digests, battery| {
        let config = NesConfig::ntsc();
        let cart = NromCart::from_ines(&battery_rom(), config.nrom_prg_ram).unwrap();
        NesSession::from_system(
            System::<Nes>::nes_power_on_media(
                config,
                cart,
                NesBootMedia {
                    patch_digests: digests,
                    battery_ram: battery,
                },
                NonZeroU64::MIN,
            )
            .unwrap(),
        )
    };
    let patches = [[1; 32], [2; 32]];
    let base = boot(&patches, None).peer_identity();
    assert_ne!(base, boot(&[[2; 32], [1; 32]], None).peer_identity());
    assert_ne!(base, boot(&patches, Some(&[1; 8192])).peer_identity());
}

#[test]
fn claims_gate_user_load_rewind_prediction_and_movie_dispatch() {
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut session = session();
        let image = session.save_bytes(StateContext::File).unwrap();
        session.set_run_ahead(1).unwrap();
        assert!(session.enter_integrity_claim(claim).is_err());
        assert_eq!(session.active_integrity_claim(), None);
        session.set_run_ahead(0).unwrap();
        session.enter_integrity_claim(claim).unwrap();
        assert_eq!(
            session.load_bytes(StateContext::File, &image),
            Err(StateError::Refused)
        );
        assert_eq!(
            session.configure_rewind(1 << 20, 10),
            Err(StateError::Refused)
        );
        assert_eq!(session.set_run_ahead(1), Err(EventError::Refused));
        assert_eq!(session.begin_movie(), Err(StateError::Refused));
        assert!(
            session
                .push_port_event(
                    None,
                    NesHostEvent::Pad {
                        port: 0,
                        buttons: 1
                    }
                )
                .is_ok()
        );
    }
}

#[test]
fn refused_load_keeps_output_queue_and_confirmed_memory() {
    let mut session = session();
    session.run_frame().unwrap();
    session.run_frame().unwrap();
    let retained_samples = session.retained_output().pcm().unwrap().1.to_vec();
    let confirmed = session.confirmed_save().unwrap().to_vec();
    let hash = session.state_hash().unwrap();
    let mut image = session.save_bytes(StateContext::File).unwrap();
    image[0] = 0;
    assert!(session.load_bytes(StateContext::File, &image).is_err());
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(session.confirmed_save().unwrap(), confirmed);
    assert_eq!(session.retained_output().pcm().unwrap().1, retained_samples);
    assert_eq!(session.take_save_write().unwrap().bytes(), confirmed);
}
