// SPDX-License-Identifier: MPL-2.0
use alloc::{format, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::nes::prelude::*;
use top_core::{
    System,
    nes::{Nes, NesBootMedia, NesConfig, NesHostEvent, NromCart},
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, EventError, ExecutionPhase, FrameOutputs,
    HostEvent, HostEventKind, PcmBatch, RunControl, RunOutcome, StateContext, StateError, Time,
    VideoOut,
};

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
    session.capture_rewind_for_worker().unwrap().unwrap();
    session.run_frame().unwrap();
    let second = session.state_hash().unwrap();
    // The host keeps the field, and the worker gets those bytes.
    let capture = session.capture_rewind_for_worker().unwrap().unwrap();
    assert_eq!(session.rewind_available(), 2);
    if let Some(result) = capture.compress() {
        assert!(session.accept_rewind(result));
    }

    session.rewind(1).unwrap();
    assert_eq!(session.state_hash().unwrap(), first);
    assert_eq!(session.system().peek_cpu(0x6000), 0);
    assert_eq!(session.confirmed_save().unwrap()[0], 0x42);
    session.run_frame().unwrap();
    assert_eq!(session.state_hash().unwrap(), second);
}

/// Counts fields in RAM and shows the count as the backdrop colour.
fn counting_backdrop_session() -> NesSession {
    let program = [
        0x2c, 0x02, 0x20, 0x10, 0xfb, // $C000: BIT $2002; BPL: wait for VBlank
        0xe6, 0x10, // INC $10
        0xa9, 0x3f, 0x8d, 0x06, 0x20, 0xa9, 0x00, 0x8d, 0x06, 0x20, // PPUADDR = $3F00
        0xa5, 0x10, 0x8d, 0x07, 0x20, // PPUDATA = count
        0xa9, 0x3f, 0x8d, 0x06, 0x20, 0xa9, 0x00, 0x8d, 0x06, 0x20, // PPUADDR = $3F00
        0x4c, 0x00, 0xc0, // JMP $C000
    ];
    let mut image = vec![0xea; 16 + 0x4000];
    image[..16].fill(0);
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = 1;
    image[16..16 + program.len()].copy_from_slice(&program);
    image[16 + 0x3ffa..].copy_from_slice(&[0x00, 0xc0, 0x00, 0xc0, 0x00, 0xc0]);
    NesSession::boot(NesConfig::ntsc(), &image, NonZeroU64::MIN).unwrap()
}

fn host_frame(session: &mut NesSession) {
    struct Discard;
    impl AudioSink for Discard {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }
    impl EffectSink for Discard {
        fn stage(&mut self, _: Effect) {}
    }
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Discard,
        effects: &mut Discard,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let outcome = CoreSession::run_frame(session, control, &mut out);
    assert_eq!(outcome, RunOutcome::FrameDone);
}

#[test]
fn a_rewind_shows_the_picture_of_its_cut_and_leaves_the_machine_alone() {
    let mut session = counting_backdrop_session();
    // Without a history no picture is stored, so this one is the reference.
    let mut plain = counting_backdrop_session();
    session.configure_rewind(16 << 20, 8).unwrap();
    let state = |session: &mut NesSession| {
        (
            session.cut(),
            session.save_bytes(StateContext::SameBinary).unwrap(),
            session.state_hash().unwrap(),
        )
    };
    let pixels = |session: &NesSession| session.retained_picture().unwrap().pixels.to_vec();
    let mut cuts = Vec::new();
    for field in 0..6 {
        host_frame(&mut session);
        host_frame(&mut plain);
        let at = state(&mut session);
        assert_eq!(at, state(&mut plain));
        assert_eq!(pixels(&session), pixels(&plain));
        cuts.push((at, pixels(&session)));
        // Half of the history stays raw, as with a busy worker.
        let job = session.capture_rewind_for_worker().unwrap().unwrap();
        if field % 2 == 1 {
            let before = session.rewind_storage().1;
            assert!(session.accept_rewind(job.compress().unwrap()));
            assert!(before - session.rewind_storage().1 > 256 * 224 * 3);
        }
    }
    assert!(cuts[2..].windows(2).all(|pair| pair[0].1 != pair[1].1));

    // Cut 3 is packed, cut 2 is raw.
    for (back, target) in [(2, 3), (1, 2)] {
        session.rewind(back).unwrap();
        assert_eq!(state(&mut session), cuts[target].0);
        let shown = session.retained_picture().unwrap();
        assert_eq!(shown.field.unwrap().end, cuts[target].0.0);
        assert_eq!(shown.pixels, cuts[target].1.as_slice());
    }
    for cut in &cuts[3..] {
        host_frame(&mut session);
        assert_eq!((state(&mut session), pixels(&session)), *cut);
    }
    // The cut at power-on has no picture.
    session.rewind(session.rewind_available()).unwrap();
    assert!(session.retained_picture().is_none());
}

#[test]
fn a_file_state_keeps_pending_input_and_the_order_of_events_at_one_time() {
    let event_at = Time::nes(300);
    let pad = |port, buttons| NesHostEvent::Pad { port, buttons };
    let attach = |connected| NesHostEvent::Attach { port: 0, connected };
    let mut writer = session();
    writer
        .push_port_event(Some(event_at), pad(1, 0xff))
        .unwrap();
    let start = writer.save_bytes(StateContext::File).unwrap();
    let mut reader = session();
    reader.load_bytes(StateContext::File, &start).unwrap();
    let hashes = [&mut writer, &mut reader].map(|session| {
        session
            .push_event(HostEvent {
                at: Some(event_at),
                kind: HostEventKind::Pad {
                    port: 0,
                    buttons: 1 << 8,
                },
            })
            .unwrap();
        for event in [
            attach(false),
            NesHostEvent::Reset,
            attach(true),
            pad(0, 0x55),
        ] {
            session.push_port_event(Some(event_at), event).unwrap();
        }
        assert!(!session.advance_to(Time::nes(100)).unwrap());
        assert_eq!(
            session.push_port_event(Some(Time::nes(99)), NesHostEvent::Reset),
            Err(EventError::Past)
        );
        session
            .push_port_event(Some(event_at), pad(1, 0x43))
            .unwrap();
        assert!(!session.advance_to(Time::nes(1200)).unwrap());
        session.state_hash().unwrap()
    });
    assert_eq!(hashes[0], hashes[1]);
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
                    tape: None,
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
fn claims_gate_user_load_rewind_and_prediction() {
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

fn cheat_test_rom(prg_ram: bool) -> Vec<u8> {
    let mut image = vec![0xea; 16 + 0x4000];
    image[..16].fill(0);
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = 1;
    if prg_ram {
        image[6] = 2;
        image[7] = 8;
        image[10] = 0x70;
        image[11] = 7;
    }
    // Wait for VBlank, read $8100 into $0010, overwrite $0020 with $01, loop at $C010.
    let code: [u8; 19] = [
        0x2c, 0x02, 0x20, 0x10, 0xfb, // $C000: BIT $2002; BPL $C000
        0xad, 0x00, 0x81, 0x8d, 0x10, 0x00, // $C005: LDA $8100; STA $0010
        0xa9, 0x01, 0x8d, 0x20, 0x00, // $C00B: LDA #$01; STA $0020
        0x4c, 0x10, 0xc0, // $C010: JMP $C010
    ];
    image[16..16 + code.len()].copy_from_slice(&code);
    image[16 + 0x0100] = 0x33;
    image[16 + 0x3ffa..16 + 0x4000].copy_from_slice(&[0x10, 0xc0, 0x00, 0xc0, 0x10, 0xc0]);
    image
}

#[test]
fn nes_session_cheats_apply_game_genie_par_ram_and_index_hash_checks() {
    let rom = cheat_test_rom(true);
    let mut session = NesSession::boot(NesConfig::ntsc(), &rom, NonZeroU64::MIN).unwrap();
    let rom_sha1 = session.rom_sha1().unwrap();
    assert_ne!(rom_sha1, [0; 20]);

    let gg8 = top_cheats::nes_encode_game_genie_8(0x8100, 0x77, 0x33).unwrap();
    let gg_text = core::str::from_utf8(&gg8).unwrap();
    let codes = [gg_text];
    let wrong_entry = top_cheats::IndexEntry {
        served_for: [0x11; 20],
        validated: Some([0x11; 20]),
        kind: "game-genie",
        codes: &codes,
    };
    assert_eq!(
        session.set_index_cheats(&wrong_entry),
        Err(super::NesCheatError::Admit(
            top_cheats::AdmitError::HashMismatch
        ))
    );

    let good_entry = top_cheats::IndexEntry {
        served_for: rom_sha1,
        validated: Some(rom_sha1),
        kind: "game-genie",
        codes: &codes,
    };
    assert_eq!(
        session.set_index_cheats(&good_entry),
        Ok(top_cheats::Support::FULL)
    );

    let par_wram =
        top_cheats::decode(top_cheats::System::Nes, top_cheats::Kind::Par, "00002099").unwrap();
    let par_prg =
        top_cheats::decode(top_cheats::System::Nes, top_cheats::Kind::Par, "00600455").unwrap();
    let gg_patch = top_cheats::decode(
        top_cheats::System::Nes,
        top_cheats::Kind::GameGenie,
        gg_text,
    )
    .unwrap();
    let patches = top_cheats::Patches::from_patches([gg_patch, par_wram, par_prg]);
    assert_eq!(
        session.set_cheats_checked(patches),
        Ok(top_cheats::Support::FULL)
    );

    // Frame 1 ends just before VBlank; Frame 2 reads $8100 (patched to $77) and overwrites $0020 to $01.
    // Frame 3 reapplies PAR ($0020 = $99) before the guest runs in its $C010 idle loop.
    session.run_frame().unwrap();
    session.run_frame().unwrap();
    assert_eq!(session.system().peek_cpu(0x0010), 0x77);
    assert_eq!(session.system().peek_cpu(0x8100), 0x33);
    assert_eq!(session.system().peek_cpu(0x0020), 0x01);
    assert_eq!(session.system().peek_cpu(0x6004), 0x55);
    session.run_frame().unwrap();
    assert_eq!(session.system().peek_cpu(0x0020), 0x99);
    assert_eq!(session.system().peek_cpu(0x6004), 0x55);

    // PRG-RAM cheat is refused on a PRG-RAM-less cartridge.
    let no_ram_rom = cheat_test_rom(false);
    let mut no_ram = NesSession::boot(NesConfig::ntsc(), &no_ram_rom, NonZeroU64::MIN).unwrap();
    assert_eq!(
        no_ram.set_cheats_checked(top_cheats::Patches::from_patches([par_prg])),
        Err(super::NesCheatError::NoPrgRam)
    );
}

#[test]
fn nes_session_cheats_track_outside_writes_and_respect_integrity_claims() {
    let rom = cheat_test_rom(false);
    let gg = top_cheats::decode(
        top_cheats::System::Nes,
        top_cheats::Kind::GameGenie,
        "SXIOPO",
    )
    .unwrap();
    let rom_only = top_cheats::Patches::from_patches([gg]);

    // Installing even a ROM-only Game Genie set taints cold boot via outside_writes.
    let mut tainted = NesSession::boot(NesConfig::ntsc(), &rom, NonZeroU64::MIN).unwrap();
    assert_eq!(
        tainted.set_cheats_checked(rom_only.clone()),
        Ok(top_cheats::Support::FULL)
    );
    assert_eq!(
        tainted.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(top_host_api::DebugError::IntegrityOption(
            "NES cheats are enabled."
        ))
    );
    assert_eq!(
        tainted.set_cheats_checked(top_cheats::Patches::new()),
        Ok(top_cheats::Support::FULL)
    );
    // Even after clearing cheats at cut 0, the recorded outside write blocks claims.
    assert_eq!(
        tainted.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(top_host_api::DebugError::IntegrityRequiresColdBoot)
    );

    // Active integrity claims refuse cheat installation atomically.
    let mut claimed = NesSession::boot(NesConfig::ntsc(), &rom, NonZeroU64::MIN).unwrap();
    claimed
        .enter_integrity_claim(IntegrityClaim::Verify)
        .unwrap();
    assert_eq!(
        claimed.set_cheats_checked(rom_only.clone()),
        Err(super::NesCheatError::RefusedByClaim)
    );
    assert_eq!(claimed.set_cheats(rom_only), top_cheats::Support::NONE);
    assert!(claimed.cheats().is_empty());
}

fn banked_board_rom(mapper: u8, prg_ram_byte: u8) -> Vec<u8> {
    const PRG_LEN: usize = 32 * 1024;
    let mut image = vec![0; 16 + PRG_LEN];
    image[..4].copy_from_slice(b"NES\x1a");
    image[4] = 2; // 32 KiB PRG (top 8 KiB fixed at $E000..=$FFFF on MMC1 and FME-7)
    image[6] = ((mapper & 0x0f) << 4) | 0x02;
    image[7] = (mapper & 0xf0) | 0x08;
    image[10] = prg_ram_byte;
    image[11] = 0x07;
    // $E000: BIT $2002; BPL $E000; LDA $E100; STA $0010; JMP $E00B
    let code: [u8; 14] = [
        0x2c, 0x02, 0x20, 0x10, 0xfb, 0xad, 0x00, 0xe1, 0x8d, 0x10, 0x00, 0x4c, 0x0b, 0xe0,
    ];
    let fixed = 16 + 0x6000;
    image[fixed..fixed + code.len()].copy_from_slice(&code);
    image[fixed + 0x0100] = 0x44;
    image[16 + PRG_LEN - 6..16 + PRG_LEN].copy_from_slice(&[0x0b, 0xe0, 0x00, 0xe0, 0x0b, 0xe0]);
    image
}

#[test]
fn nes_session_refuses_banked_prg_ram_cheats_on_sorom_sxrom_and_fme7() {
    let gg8 = top_cheats::nes_encode_game_genie_8(0xe100, 0xbb, 0x44).unwrap();
    let gg_patch = top_cheats::decode(
        top_cheats::System::Nes,
        top_cheats::Kind::GameGenie,
        core::str::from_utf8(&gg8).unwrap(),
    )
    .unwrap();
    let par_wram =
        top_cheats::decode(top_cheats::System::Nes, top_cheats::Kind::Par, "000020AA").unwrap();
    let prg_byte =
        top_cheats::decode(top_cheats::System::Nes, top_cheats::Kind::Par, "006005CC").unwrap();
    let prg_word =
        top_cheats::decode(top_cheats::System::Nes, top_cheats::Kind::Ram, "6004:1234").unwrap();

    // SOROM (mapper 1, 8 KiB NVRAM + 8 KiB RAM), SXROM (mapper 1, 32 KiB NVRAM),
    // and FME-7 (mapper 69, 32 KiB NVRAM).
    for (mapper, ram_byte) in [(1, 0x77), (1, 0x90), (69, 0x90)] {
        let rom = banked_board_rom(mapper, ram_byte);
        let system =
            System::<Nes>::nes_power_on_ines(NesConfig::ntsc(), &rom, NonZeroU64::MIN).unwrap();
        let mut session = NesSession::from_system(system);

        assert!(matches!(
            session.set_cheats_checked(top_cheats::Patches::from_patches([prg_byte])),
            Err(super::NesCheatError::UnsupportedTarget {
                address: 0x6005,
                ..
            })
        ));
        assert!(matches!(
            session.set_cheats_checked(top_cheats::Patches::from_patches([prg_word])),
            Err(super::NesCheatError::UnsupportedTarget {
                address: 0x6004,
                ..
            })
        ));
        assert!(
            session
                .system()
                .nes_battery_ram()
                .unwrap()
                .iter()
                .all(|&byte| byte == 0)
        );

        // Infallible setter filters out the banked PRG-RAM code while keeping Game Genie + WRAM.
        assert_eq!(
            session.set_cheats(top_cheats::Patches::from_patches([
                gg_patch, par_wram, prg_byte
            ])),
            top_cheats::Support::FULL
        );
        session.run_frame().unwrap();
        session.run_frame().unwrap();
        assert_eq!(session.system().peek_cpu(0x0010), 0xbb);
        assert_eq!(session.system().peek_cpu(0x0020), 0xaa);
        assert!(
            session
                .system()
                .nes_battery_ram()
                .unwrap()
                .iter()
                .all(|&byte| byte == 0)
        );
    }
}

struct TestAudio(Vec<[i16; 2]>);

impl top_host_api::AudioSink for TestAudio {
    fn push(&mut self, batch: top_host_api::PcmBatch<'_>) {
        self.0.extend_from_slice(batch.frames);
    }
}

struct TestEffects;

impl top_host_api::EffectSink for TestEffects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

fn push_opt(session: &mut NesSession, key: &str, value: &str) -> Result<(), EventError> {
    top_host_api::CoreSession::push_event(
        session,
        HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: key.into(),
                value: value.into(),
            },
        },
    )
}

fn shutter_session(toggle: u8) -> NesSession {
    let mut rom = vec![0xea; 16 + 0x4000];
    rom[..16].fill(0);
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 1;
    // Keep enabling NMI until PPU warm-up releases $2000 writes.
    rom[16..24].copy_from_slice(&[0xa9, 0x80, 0x8d, 0x00, 0x20, 0x4c, 0x02, 0xc0]);
    let nmi = [
        0x48, // PHA
        0xa5, 0x00, 0x49, toggle, 0x85, 0x00, 0x8d, 0x16, 0x40, // Update OUT1.
        0xa9, 0x3f, 0x8d, 0x06, 0x20, 0xa9, 0x00, 0x8d, 0x06, 0x20, // Set $3F00.
        0xa5, 0x00, 0x0a, 0x0a, 0x0a, 0x09, 0x0c, 0x8d, 0x07, 0x20, // $0C or $1C.
        0xa9, 0x00, 0x8d, 0x06, 0x20, 0x8d, 0x06, 0x20, // Return VRAM address to $0000.
        0x68, 0x40, // PLA; RTI
    ];
    rom[16 + 0x100..16 + 0x100 + nmi.len()].copy_from_slice(&nmi);
    rom[16 + 0x3ffa..].copy_from_slice(&[0x00, 0xc1, 0x00, 0xc0, 0x02, 0xc0]);
    let config = NesConfig::new(top_core::nes::NesConsoleProfile::FamicomRf);
    NesSession::boot(config, &rom, NonZeroU64::MIN).unwrap()
}

fn shutter_frame(
    session: &mut NesSession,
    phase: top_host_api::ExecutionPhase,
) -> (u32, top_host_api::Ratio, Vec<u8>) {
    use top_host_api::{CoreSession, FrameOutputs, RunControl, RunOutcome, VideoOut};
    let mut audio = TestAudio(Vec::new());
    let mut effects = TestEffects;
    let mut outputs = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    let ctl = RunControl {
        video: true,
        audio: false,
        audio_never_needed: false,
        phase,
    };
    assert_eq!(
        CoreSession::run_frame(session, ctl, &mut outputs),
        RunOutcome::FrameDone
    );
    let VideoOut::Software(frame) = outputs.video else {
        panic!("expected software video");
    };
    assert_eq!(frame.pitch, frame.width * 4);
    (frame.width, frame.aspect, frame.pixels.to_vec())
}

#[test]
fn famicom_3d_maps_each_eye_to_anaglyph_channels_and_side_by_side_rows() {
    use top_core::sms::ShutterEye::{Left, Right};
    use top_host_api::ExecutionPhase::Retained;

    let mut off = shutter_session(2);
    let mut anaglyph = shutter_session(2);
    let mut side = shutter_session(2);
    push_opt(&mut anaglyph, super::NES_3D_KEY, "anaglyph-red-cyan").unwrap();
    push_opt(&mut side, super::NES_3D_KEY, "side-by-side").unwrap();

    let mut left = Vec::new();
    let mut right = Vec::new();
    for field in 0..6 {
        let (_, _, raw) = shutter_frame(&mut off, Retained);
        let (ana_width, _, composed) = shutter_frame(&mut anaglyph, Retained);
        let (side_width, aspect, stereo) = shutter_frame(&mut side, Retained);
        match off.system().nes_picture_shutter().0 {
            Some(Left) => left = raw,
            Some(Right) => right = raw,
            None => (),
        }
        if field < 4 {
            continue;
        }
        assert_eq!((ana_width, side_width), (256, 512));
        assert_eq!((aspect.numerator, aspect.denominator.get()), (128, 49));
        assert_ne!(left, right);
        assert_eq!(composed.len(), left.len());
        assert_eq!(composed.len(), right.len());
        assert_eq!(stereo.len(), 2 * composed.len());
        for ((target, l), r) in composed
            .chunks_exact(4)
            .zip(left.chunks_exact(4))
            .zip(right.chunks_exact(4))
        {
            let l = u32::from_le_bytes(l.try_into().unwrap());
            let r = u32::from_le_bytes(r.try_into().unwrap());
            assert_eq!(
                target,
                ((l & 0x00ff_0000) | (r & 0x0000_ffff)).to_ne_bytes()
            );
        }
        for ((row, l), r) in stereo
            .chunks_exact(2048)
            .zip(left.chunks_exact(1024))
            .zip(right.chunks_exact(1024))
        {
            assert_eq!(&row[..1024], l);
            assert_eq!(&row[1024..], r);
        }
        assert_eq!(off.state_hash().unwrap(), side.state_hash().unwrap());
        assert!(
            off.retained_output()
                .video()
                .eq(anaglyph.retained_output().video())
        );
    }

    push_opt(&mut side, super::NES_3D_KEY, "off").unwrap();
    assert_eq!(
        shutter_frame(&mut side, Retained),
        shutter_frame(&mut off, Retained)
    );
}

#[test]
fn famicom_3d_static_out1_passes_through_raw_video() {
    use top_host_api::ExecutionPhase::Retained;

    let mut off = shutter_session(0);
    let mut side = shutter_session(0);
    push_opt(&mut side, super::NES_3D_KEY, "side-by-side").unwrap();
    for _ in 0..7 {
        assert_eq!(
            shutter_frame(&mut side, Retained),
            shutter_frame(&mut off, Retained)
        );
    }
}

#[test]
fn famicom_3d_history_skips_speculation_and_rebuilds_after_load() {
    use top_host_api::ExecutionPhase::{Retained, Speculative};

    let mut session = shutter_session(2);
    for _ in 0..4 {
        shutter_frame(&mut session, Retained);
    }
    push_opt(&mut session, super::NES_3D_KEY, "side-by-side").unwrap();
    assert_eq!(shutter_frame(&mut session, Speculative).0, 256);
    assert_eq!(shutter_frame(&mut session, Retained).0, 256);
    assert_eq!(shutter_frame(&mut session, Retained).0, 512);

    let snapshot = session.save_bytes(StateContext::File).unwrap();
    session.load_bytes(StateContext::File, &snapshot).unwrap();
    assert_eq!(shutter_frame(&mut session, Retained).0, 256);
    assert_eq!(shutter_frame(&mut session, Retained).0, 512);

    session.push_port_event(None, NesHostEvent::Reset).unwrap();
    assert_eq!(shutter_frame(&mut session, Retained).0, 256);
}

fn boot_desktop_session(
    rom: &[u8],
    config: NesConfig,
    opts: super::NesBootOptions,
    claim: Option<IntegrityClaim>,
) -> Result<NesSession, super::NesBootError> {
    let explicit = top_core::cartridge::nes::container::HardwareFields::default();
    let top_core::cartridge::nes::loader::Load::Cartridge(cart) =
        top_core::cartridge::nes::loader::load(rom, &explicit).expect("valid synthetic ROM")
    else {
        panic!("expected cartridge");
    };
    NesSession::boot_resolved(
        config,
        &cart,
        alloc::boxed::Box::from(rom),
        explicit,
        NesBootMedia {
            patch_digests: &[],
            battery_ram: None,
            tape: None,
        },
        opts,
        claim,
        NonZeroU64::MIN,
    )
}

#[test]
fn desktop_guest_faults_respect_integrity_claims() {
    use top_host_api::DebugError;

    let mut session = session();
    session.set_nes_faults(true).unwrap();
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Verify),
        Err(DebugError::IntegrityOption(
            "NES guest-fault detectors are enabled."
        ))
    );
    session.set_nes_faults(false).unwrap();
    session
        .enter_integrity_claim(IntegrityClaim::Verify)
        .unwrap();
    assert_eq!(session.set_nes_faults(true), Err(DebugError::Refused));
    assert!(!session.nes_faults_enabled());
}

/// The debugger page reaches the detectors through the probe. A new session has them off, and
/// stopping them returns it to the unobserved run.
#[test]
fn debugger_guest_faults_are_off_until_asked_for() {
    use top_host_api::{CoreSession, DebugError, guest::GuestDiagnosticKind};

    let boot = || {
        let mut rom = battery_rom();
        rom[16..21].copy_from_slice(&[0x8b, 0xff, 0x4c, 0x02, 0xc0]);
        boot_desktop_session(
            &rom,
            NesConfig::ntsc(),
            super::NesBootOptions::default(),
            None,
        )
        .unwrap()
    };
    let mut plain = boot();
    let mut watched = boot();
    let probe = watched.probe().unwrap();
    let nes = probe.nes_ext_mut().unwrap();
    assert!(!nes.nes_faults_tracking());
    assert_eq!(nes.nes_faults_view(), Err(DebugError::Unavailable));
    assert_eq!(nes.clear_nes_faults(), Err(DebugError::Unavailable));

    nes.set_nes_faults(true).unwrap();
    plain.run_frame().unwrap();
    watched.run_frame().unwrap();
    assert_eq!(plain.state_hash().unwrap(), watched.state_hash().unwrap());
    let unstable = GuestDiagnosticKind::NesUnstableOpcode;
    let taken = CoreSession::take_guest_diagnostics(&mut watched);
    assert_eq!(taken[0].kind, unstable);

    let probe = watched.probe().unwrap();
    let nes = probe.nes_ext_mut().unwrap();
    let found = nes.nes_faults_view().unwrap().found;
    assert_eq!(found[0].kind, unstable, "delivery keeps the page's list");
    nes.clear_nes_faults().unwrap();
    assert!(nes.nes_faults_view().unwrap().found.is_empty());

    nes.set_nes_faults(false).unwrap();
    assert!(!nes.nes_faults_tracking());
    assert!(CoreSession::take_guest_diagnostics(&mut plain).is_empty());
}

#[test]
fn desktop_guest_faults_report_retained_frames_and_restart_on_cold_boot() {
    use top_host_api::{
        CoreSession, ExecutionPhase, FrameOutputs, RunControl, VideoOut, guest::GuestDiagnosticKind,
    };

    let mut rom = battery_rom();
    rom[16..21].copy_from_slice(&[0x8b, 0xff, 0x4c, 0x02, 0xc0]);
    let mut session = boot_desktop_session(
        &rom,
        NesConfig::ntsc(),
        super::NesBootOptions::default(),
        None,
    )
    .unwrap();
    session.set_nes_faults(true).unwrap();
    let checkpoint = session.save_bytes(StateContext::SameBinary).unwrap();
    for phase in [ExecutionPhase::Speculative, ExecutionPhase::Retained] {
        let mut audio = TestAudio(Vec::new());
        let mut effects = TestEffects;
        let mut outputs = FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        };
        let outcome = CoreSession::run_frame(
            &mut session,
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: false,
                phase,
            },
            &mut outputs,
        );
        assert_eq!(outcome, top_host_api::RunOutcome::FrameDone);
        let found = CoreSession::take_guest_diagnostics(&mut session);
        if phase == ExecutionPhase::Speculative {
            assert!(found.is_empty());
            assert!(!session.nes_faults_view().unwrap().ram_armed);
            session
                .load_bytes(StateContext::SameBinary, &checkpoint)
                .unwrap();
        } else {
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].kind, GuestDiagnosticKind::NesUnstableOpcode);
        }
    }

    assert_eq!(session.nes_faults_view().unwrap().found.len(), 1);
    push_opt(&mut session, super::NES_POWER_ON_RAM_KEY, "all-ff").unwrap();
    let view = session.nes_faults_view().unwrap();
    assert!(view.found.is_empty());
    assert!(view.ram_armed);
}

#[test]
fn desktop_core_session_defaults_to_8_line_crop_and_live_presentation() {
    use top_host_api::{
        CoreSession, ExecutionPhase, FrameOutputs, OptionSet, RunControl, VideoOut,
    };

    let rom = battery_rom();
    let mut session = boot_desktop_session(
        &rom,
        NesConfig::ntsc(),
        super::NesBootOptions::default(),
        None,
    )
    .unwrap();

    // Default overscan crop is 8 lines top and bottom (256x224) with 8:7 NTSC PAR -> 64:49 DAR.
    let av = session.av_info();
    assert_eq!((av.width, av.height), (256, 224));
    assert_eq!((av.max_width, av.max_height), (256, 240));
    assert_eq!(av.aspect.numerator, 64);
    assert_eq!(av.aspect.denominator.get(), 49);
    assert_eq!(av.fps.numerator, 39_375_000);
    assert_eq!(av.fps.denominator.get(), 655_171);
    assert_eq!(session.ticks_per_second_ratio().numerator, 472_500_000);
    assert_eq!(session.ticks_per_second_ratio().denominator.get(), 11);
    assert_eq!(session.value(super::NES_OVERSCAN_CROP_KEY), Some("ntsc-8"));

    // Run one field via CoreSession::run_frame and verify XRGB8888 256x224 + 48 kHz PCM.
    let mut audio = TestAudio(Vec::new());
    let mut effects = TestEffects;
    let mut outputs = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    let outcome = CoreSession::run_frame(
        &mut session,
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut outputs,
    );
    assert_eq!(outcome, top_host_api::RunOutcome::FrameDone);
    match outputs.video {
        VideoOut::Software(frame) => {
            assert_eq!((frame.width, frame.height), (256, 224));
            assert_eq!(frame.pixels.len(), 256 * 224 * 4);
        }
        _ => panic!("expected software video output"),
    }
    assert!(!audio.0.is_empty());

    // Live overscan crop toggle (no restart): full 256x240 and 8 px all sides 240x224.
    push_opt(&mut session, super::NES_OVERSCAN_CROP_KEY, "off").unwrap();
    assert_eq!(
        (session.av_info().width, session.av_info().height),
        (256, 240)
    );
    assert_eq!(session.retained_picture().unwrap().height, 240);

    push_opt(&mut session, super::NES_OVERSCAN_CROP_KEY, "all-8").unwrap();
    assert_eq!(
        (session.av_info().width, session.av_info().height),
        (240, 224)
    );

    // Live NTSC composite filter toggle and 192-byte .pal import (rejecting invalid lengths).
    push_opt(&mut session, super::NES_NTSC_FILTER_KEY, "composite").unwrap();
    assert_eq!(
        session.presentation().filter,
        crate::nes_video::NtscFilter::Composite
    );
    let pal192 = [0x33u8; crate::nes_video::PAL_BASE_BYTES];
    push_opt(
        &mut session,
        super::NES_PALETTE_DATA_KEY,
        &super::encode_pal_hex(&pal192),
    )
    .unwrap();
    assert_eq!(session.value(super::NES_PALETTE_KEY), Some("custom"));
    assert_eq!(
        push_opt(
            &mut session,
            super::NES_PALETTE_DATA_KEY,
            &super::encode_pal_hex(&[0u8; 10]),
        ),
        Err(EventError::Unsupported)
    );
}

#[test]
fn desktop_core_session_live_region_power_on_ram_and_famicom_mic() {
    use top_core::nes::{NesConsoleProfile, PowerOnRamPattern};
    use top_host_api::CoreSession;

    let rom = battery_rom();
    let mut session = boot_desktop_session(
        &rom,
        NesConfig::ntsc(),
        super::NesBootOptions::default(),
        None,
    )
    .unwrap();

    // Live region switch updates console profile and exact PAL tick/FPS ratios.
    push_opt(&mut session, super::NES_REGION_KEY, "pal").unwrap();
    assert_eq!(
        session.system().nes_config().profile,
        NesConsoleProfile::PalNes
    );
    assert_eq!(session.ticks_per_second_ratio().numerator, 53_203_425);
    assert_eq!(session.ticks_per_second_ratio().denominator.get(), 1);
    assert_eq!(session.av_info().fps.numerator, 322_445);
    assert_eq!(session.av_info().fps.denominator.get(), 6_448);

    // Live power-on RAM policy switch reboots WRAM with the requested pattern.
    push_opt(&mut session, super::NES_POWER_ON_RAM_KEY, "all-ff").unwrap();
    assert_eq!(
        session.system().nes_config().ram_pattern,
        PowerOnRamPattern::AllFf
    );
    assert_eq!(session.system().peek_cpu(0x0000), 0xff);
    assert_eq!(session.system().peek_cpu(0x07ff), 0xff);

    // Live input mapping (standard pad + Famicom RF controller-2 microphone).
    push_opt(&mut session, super::NES_CONSOLE_KEY, "famicom").unwrap();
    assert!(
        CoreSession::push_event(
            &mut session,
            HostEvent {
                at: None,
                kind: HostEventKind::Pad {
                    port: 1,
                    buttons: 1 << 9,
                },
            },
        )
        .is_ok()
    );
}

#[test]
fn integrity_gate_refuses_nes_specific_non_stock_options_and_admits_presentation() {
    use top_core::nes::{ExpansionAudioRouting, NromPrgRamPolicy};
    use top_host_api::DebugError;

    let rom = battery_rom();
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        // 1. Non-stock NES-001 expansion audio mod refused at boot.
        let mod_cfg =
            NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod);
        assert!(matches!(
            boot_desktop_session(&rom, mod_cfg, super::NesBootOptions::default(), Some(claim)),
            Err(super::NesBootError::Integrity(DebugError::IntegrityOption(
                _
            )))
        ));

        // 2. Non-stock NROM PRG-RAM Always8KiB override refused at boot.
        let mut ram_cfg = NesConfig::ntsc();
        ram_cfg.nrom_prg_ram = NromPrgRamPolicy::Always8KiB;
        assert!(matches!(
            boot_desktop_session(&rom, ram_cfg, super::NesBootOptions::default(), Some(claim)),
            Err(super::NesBootError::Integrity(DebugError::IntegrityOption(
                _
            )))
        ));

        // 3. Conflicting board override & machine-altering options refused at boot.
        let conflict_opts = super::NesBootOptions {
            conflicting_board_override: true,
            ..super::NesBootOptions::default()
        };
        assert!(matches!(
            boot_desktop_session(&rom, NesConfig::ntsc(), conflict_opts, Some(claim)),
            Err(super::NesBootError::Integrity(DebugError::IntegrityOption(
                _
            )))
        ));
        let hack_opts = super::NesBootOptions {
            machine_altering_options: vec![super::NES_SPRITE_LIMIT_KEY.into()],
            ..super::NesBootOptions::default()
        };
        assert!(matches!(
            boot_desktop_session(&rom, NesConfig::ntsc(), hack_opts, Some(claim)),
            Err(super::NesBootError::Integrity(DebugError::IntegrityOption(
                _
            )))
        ));

        // 4. Clean stock session admits presentation options, refuses non-stock options.
        let mut session = boot_desktop_session(
            &rom,
            NesConfig::ntsc(),
            super::NesBootOptions::default(),
            Some(claim),
        )
        .unwrap();
        assert_eq!(session.active_integrity_claim(), Some(claim));
        for (key, value) in [
            (super::NES_EXPANSION_AUDIO_MOD_KEY, "nes001-mod"),
            (super::NES_SPRITE_LIMIT_KEY, "on"),
            (super::NES_RUN_AHEAD_KEY, "1"),
            (super::NES_REGION_KEY, "pal"),
            (super::NES_CONSOLE_KEY, "famicom"),
            (super::NES_POWER_ON_RAM_KEY, "all-ff"),
        ] {
            assert_eq!(
                push_opt(&mut session, key, value),
                Err(EventError::Refused),
                "claim={claim:?} must refuse {key}={value}"
            );
        }
        for (key, value) in [
            (super::NES_PALETTE_KEY, "pal-v1"),
            (super::NES_OVERSCAN_CROP_KEY, "off"),
            (super::NES_NTSC_FILTER_KEY, "composite"),
            (super::NES_ASPECT_KEY, "square"),
        ] {
            assert!(
                push_opt(&mut session, key, value).is_ok(),
                "claim={claim:?} must admit presentation {key}={value}"
            );
        }
    }
}

#[test]
fn sprite_limit_option_reaches_the_machine_and_survives_a_reboot() {
    use top_host_api::OptionSet;

    let mut session = boot_desktop_session(
        &battery_rom(),
        NesConfig::ntsc(),
        super::NesBootOptions {
            machine_altering_options: vec![super::NES_SPRITE_LIMIT_KEY.into()],
            ..super::NesBootOptions::default()
        },
        None,
    )
    .unwrap();
    assert!(session.system().nes_shows_extra_sprites());
    push_opt(&mut session, super::NES_REGION_KEY, "pal").unwrap();
    assert!(session.system().nes_shows_extra_sprites());
    push_opt(&mut session, super::NES_SPRITE_LIMIT_KEY, "off").unwrap();
    assert!(!session.system().nes_shows_extra_sprites());
    push_opt(&mut session, super::NES_SPRITE_LIMIT_KEY, "on").unwrap();
    assert!(session.system().nes_shows_extra_sprites());
    assert_eq!(session.value(super::NES_SPRITE_LIMIT_KEY), Some("on"));
    assert_eq!(
        push_opt(&mut session, "nes.cpu_overclock", "on"),
        Err(EventError::Unsupported)
    );
}

#[test]
fn nes_session_zapper_hot_plug_crop_aiming_and_savestate_sync() {
    use top_core::nes::{NesPortDevice, ZapperTrigger};
    use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, GunInput, PortSet, RunControl};

    let rom = battery_rom();
    let mut session = boot_desktop_session(
        &rom,
        NesConfig::ntsc(),
        super::NesBootOptions::default(),
        None,
    )
    .unwrap();

    // Run one frame so retained picture & gun_geometry exist under default ntsc-8 crop (256x224).
    let mut audio = TestAudio(Vec::new());
    let mut effects = TestEffects;
    let mut out = FrameOutputs {
        video: top_host_api::VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    let _ = CoreSession::run_frame(
        &mut session,
        RunControl {
            video: true,
            audio: false,
            audio_never_needed: true,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    );
    let geom = session.gun_geometry().expect("retained NES gun_geometry");
    assert_eq!(geom.source, [256, 224]);
    assert_eq!(geom.beam, [256, 224]);

    // Hot-plug Zapper onto Port 2 live via option without restarting the session.
    let cut_before = session.cut();
    push_opt(&mut session, super::NES_PORT2_KEY, "zapper").unwrap();
    assert_eq!(PortSet::device(&session, 1), Some(super::NES_ZAPPER));
    assert_eq!(session.cut(), cut_before);

    // Send a Gun input at presented (40, 100) under ntsc-8 crop (top=8) -> PPU aperture (40, 108).
    CoreSession::push_event(
        &mut session,
        HostEvent {
            at: None,
            kind: HostEventKind::Gun {
                port: 1,
                secondary: false,
                input: GunInput {
                    x: 40,
                    y: 100,
                    offscreen: false,
                    buttons: 1,
                },
            },
        },
    )
    .unwrap();
    session.run_frame().unwrap();
    assert_eq!(session.system().nes_port_device(1), NesPortDevice::Zapper);
    let zapper = session.system().nes_zapper_state(1).unwrap();
    assert_eq!(
        (zapper.aim_x, zapper.aim_y, zapper.offscreen),
        (40, 108, false)
    );
    assert_eq!(zapper.trigger_pos, ZapperTrigger::Half);
    assert!(zapper.trigger_asserted());

    // Save with Zapper attached, switch back to Pad, then load snapshot -> port syncs back.
    let saved = session.save_bytes(StateContext::File).unwrap();
    PortSet::set_device(&mut session, 1, super::NES_JOYPAD).unwrap();
    assert_eq!(PortSet::device(&session, 1), Some(super::NES_JOYPAD));
    session.run_frame().unwrap();
    assert_eq!(
        session.system().nes_port_device(1),
        NesPortDevice::StandardPad
    );

    session.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(PortSet::device(&session, 1), Some(super::NES_ZAPPER));
    assert_eq!(session.system().nes_port_device(1), NesPortDevice::Zapper);
}

#[test]
fn family_basic_export_follows_confirmed_fields_through_prediction_and_load() {
    use top_core::nes::{CassetteKey, NesConsoleProfile};

    let mut config = NesConfig::new(NesConsoleProfile::FamicomRf);
    config.family_basic = true;
    let mut session = NesSession::boot(config, &battery_rom(), NonZeroU64::MIN).unwrap();
    let first = session.system().next_frame_cut();
    session
        .push_port_event(
            Some(first),
            NesHostEvent::FamilyBasicTape(CassetteKey::Record),
        )
        .unwrap();
    session.set_run_ahead(1).unwrap();
    assert!(session.confirmed_tape_image().is_none());

    session.run_frame().unwrap();
    assert_eq!(session.cut(), first);
    assert_eq!(session.confirmed_tape_image().unwrap().packed().1, 0);
    session.run_frame().unwrap();
    let tape = session.confirmed_tape_image().unwrap();
    assert!(tape.packed().1 > 0);
    let bytes = session.save_bytes(StateContext::SameBinary).unwrap();
    session
        .load_bytes(StateContext::SameBinary, &bytes)
        .unwrap();
    assert!(session.confirmed_tape_image().is_none());
    session.run_frame().unwrap();
    assert!(session.confirmed_tape_image().unwrap().packed().1 > tape.packed().1);
}

#[test]
fn desktop_port_catalogs_respect_profile_and_family_basic_da15_exclusion() {
    use top_core::nes::NesConsoleProfile;
    use top_host_api::PortSet;

    let rom = battery_rom();

    // 1. Nes001 exposes NES jack peripherals (Four Score, Vaus, Power Pad, SNES Mouse), no Hori/Trainer.
    let nes = boot_desktop_session(
        &rom,
        NesConfig::ntsc(),
        super::NesBootOptions::default(),
        None,
    )
    .unwrap();
    let nes_p1: Vec<_> = PortSet::devices(&nes, 0).iter().map(|d| d.id).collect();
    let nes_p2: Vec<_> = PortSet::devices(&nes, 1).iter().map(|d| d.id).collect();
    assert!(nes_p1.contains(&super::NES_FOUR_SCORE));
    assert!(nes_p1.contains(&super::NES_VAUS));
    assert!(nes_p1.contains(&super::NES_POWER_PAD_B));
    assert!(nes_p1.contains(&super::NES_SNES_MOUSE));
    assert!(!nes_p2.contains(&super::NES_HORI_4P));
    assert!(!nes_p2.contains(&super::NES_FAMILY_TRAINER_B));

    // 2. AvFamicom exposes Four Score + SNES Mouse on J1, and DA-15 devices (Hori, Vaus, Trainer, Mouse) on P2.
    let av = boot_desktop_session(
        &rom,
        NesConfig::new(NesConsoleProfile::AvFamicom),
        super::NesBootOptions::default(),
        None,
    )
    .unwrap();
    let av_p1: Vec<_> = PortSet::devices(&av, 0).iter().map(|d| d.id).collect();
    let av_p2: Vec<_> = PortSet::devices(&av, 1).iter().map(|d| d.id).collect();
    assert!(av_p1.contains(&super::NES_FOUR_SCORE));
    assert!(av_p1.contains(&super::NES_SNES_MOUSE));
    assert!(!av_p1.contains(&super::NES_VAUS));
    assert!(!av_p1.contains(&super::NES_POWER_PAD_B));
    assert!(av_p2.contains(&super::NES_HORI_4P));
    assert!(av_p2.contains(&super::NES_VAUS));
    assert!(av_p2.contains(&super::NES_FAMILY_TRAINER_B));
    assert!(av_p2.contains(&super::NES_SNES_MOUSE));

    // 3. FamicomRf with Family BASIC reserves DA-15: only StandardPad remains on both ports.
    let mut fb_cfg = NesConfig::new(NesConsoleProfile::FamicomRf);
    fb_cfg.family_basic = true;
    let fb = boot_desktop_session(&rom, fb_cfg, super::NesBootOptions::default(), None).unwrap();
    assert_eq!(PortSet::devices(&fb, 0).len(), 1);
    assert_eq!(PortSet::devices(&fb, 1).len(), 1);
}

#[test]
fn desktop_nes_jack_multitap_vaus_power_pad_and_mouse_mapping() {
    use top_core::nes::NesPortDevice;
    use top_host_api::{CoreSession, PortSet};

    let rom = battery_rom();
    let mut nes = boot_desktop_session(
        &rom,
        NesConfig::ntsc(),
        super::NesBootOptions::default(),
        None,
    )
    .unwrap();

    // 1. Four Score atomic PortSet attach + TapPad sockets 0..4.
    PortSet::set_device(&mut nes, 0, super::NES_FOUR_SCORE).unwrap();
    assert_eq!(PortSet::device(&nes, 0), Some(super::NES_FOUR_SCORE));
    assert_eq!(PortSet::device(&nes, 1), Some(super::NES_FOUR_SCORE));
    CoreSession::push_event(
        &mut nes,
        HostEvent {
            at: None,
            kind: HostEventKind::TapPad {
                ea: true,
                port: 0,
                socket: 2,
                buttons: 1 << 8, // Button::A -> NES A (0x01) on socket 2
            },
        },
    )
    .unwrap();
    nes.run_frame().unwrap();
    assert_eq!(nes.system().nes_port_device(0), NesPortDevice::FourScore);
    assert_eq!(nes.system().nes_four_score_state().unwrap().pads_live[2], 1);

    // 2. Arkanoid Vaus on J2 via Paddle event.
    PortSet::set_device(&mut nes, 1, super::NES_VAUS).unwrap();
    CoreSession::push_event(
        &mut nes,
        HostEvent {
            at: None,
            kind: HostEventKind::Paddle {
                port: 1,
                position: 0x80,
                fire: true,
            },
        },
    )
    .unwrap();
    nes.run_frame().unwrap();
    assert_eq!(nes.system().nes_port_device(1), NesPortDevice::Vaus);
    let vaus = nes.system().nes_vaus_state(1).unwrap();
    assert!(vaus.fire);
    assert!(vaus.position >= top_core::nes::VAUS_MIN_POS);
    assert!(vaus.position <= top_core::nes::VAUS_MAX_POS);

    // 3. Power Pad Side B on J2 via 12-bit Pad event.
    PortSet::set_device(&mut nes, 1, super::NES_POWER_PAD_B).unwrap();
    CoreSession::push_event(
        &mut nes,
        HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 1,
                buttons: 0x05a5,
            },
        },
    )
    .unwrap();
    nes.run_frame().unwrap();
    assert_eq!(
        nes.system().nes_power_pad_state(1).unwrap().contacts,
        0x05a5
    );

    // 4. SNES Mouse on J1: Mouse (+Y up) negates to SNES Mouse (+Y down).
    PortSet::set_device(&mut nes, 0, super::NES_SNES_MOUSE).unwrap();
    CoreSession::push_event(
        &mut nes,
        HostEvent {
            at: None,
            kind: HostEventKind::Mouse {
                port: 0,
                dx: 5,
                dy: 4, // +4 up -> dy = -4 in SnesMouseState
                buttons: 0x03,
            },
        },
    )
    .unwrap();
    nes.run_frame().unwrap();
    let mouse = nes.system().nes_mouse_state(0).unwrap();
    assert_eq!((mouse.accum_x, mouse.accum_y, mouse.buttons), (5, -4, 0x03));
}

#[test]
fn desktop_famicom_hori_and_family_trainer_mapping_and_savestate_sync() {
    use top_core::nes::{NesConsoleProfile, NesExpansionDevice};
    use top_host_api::{CoreSession, PortSet};

    let rom = battery_rom();
    let mut fc = boot_desktop_session(
        &rom,
        NesConfig::new(NesConsoleProfile::FamicomRf),
        super::NesBootOptions::default(),
        None,
    )
    .unwrap();
    PortSet::set_device(&mut fc, 1, super::NES_HORI_4P).unwrap();
    CoreSession::push_event(
        &mut fc,
        HostEvent {
            at: None,
            kind: HostEventKind::TapPad {
                ea: false,
                port: 1,
                socket: 3,
                buttons: 1 << 0, // Button::B -> NES B (0x02) on socket 3
            },
        },
    )
    .unwrap();
    fc.run_frame().unwrap();
    assert_eq!(
        fc.system().nes_expansion_device(),
        NesExpansionDevice::Hori4Players
    );
    assert_eq!(fc.system().nes_hori_state().unwrap().pads_live[3], 2);

    let saved = fc.save_bytes(StateContext::File).unwrap();
    PortSet::set_device(&mut fc, 1, super::NES_FAMILY_TRAINER_A).unwrap();
    fc.run_frame().unwrap();
    assert_eq!(
        fc.system().nes_expansion_device(),
        NesExpansionDevice::FamilyTrainerSideA
    );
    fc.load_bytes(StateContext::File, &saved).unwrap();
    assert_eq!(PortSet::device(&fc, 1), Some(super::NES_HORI_4P));
    assert_eq!(
        fc.system().nes_expansion_device(),
        NesExpansionDevice::Hori4Players
    );
}

/// A device that was plugged in between two fields waits for the next one. A
/// session that starts from that state gives later input to the same device.
#[test]
fn a_port_change_that_waits_is_in_the_state() {
    use top_core::nes::NesConsoleProfile::{FamicomRf, Nes001};
    use top_host_api::{GunInput, PortSet};

    let gun = HostEventKind::Gun {
        port: 1,
        secondary: false,
        input: GunInput {
            x: 40,
            y: 100,
            offscreen: false,
            buttons: 1,
        },
    };
    let tap = |port| HostEventKind::TapPad {
        ea: port == 0,
        port,
        socket: 3,
        buttons: 1,
    };
    for (profile, port, device, used) in [
        (Nes001, 1, super::NES_ZAPPER, gun.clone()),
        (Nes001, 0, super::NES_FOUR_SCORE, tap(0)),
        (FamicomRf, 1, super::NES_ZAPPER, gun),
        (FamicomRf, 1, super::NES_HORI_4P, tap(1)),
    ] {
        let boot = || {
            let options = super::NesBootOptions::default();
            boot_desktop_session(&battery_rom(), NesConfig::new(profile), options, None).unwrap()
        };
        let devices = |session: &NesSession| [0, 1].map(|port| PortSet::device(session, port));
        let mut writer = boot();
        writer.run_frame().unwrap();
        PortSet::set_device(&mut writer, port, device).unwrap();
        let state = writer.save_bytes(StateContext::File).unwrap();

        let mut reader = boot();
        reader.load_bytes(StateContext::File, &state).unwrap();
        assert_eq!(PortSet::device(&reader, port), Some(device));
        assert_eq!(devices(&reader), devices(&writer));
        let hashes = [&mut writer, &mut reader].map(|session| {
            let kind = used.clone();
            CoreSession::push_event(session, HostEvent { at: None, kind }).unwrap();
            session.run_frame().unwrap();
            session.state_hash().unwrap()
        });
        assert_eq!(hashes[0], hashes[1], "{profile:?}, {device}");
    }
}

/// The devices that a console reports queue the same changes in a new one, and
/// so does a console that starts again.
#[test]
fn the_devices_of_a_start_queue_the_same_changes_again() {
    use super::{
        NES_FOUR_SCORE as FOUR, NES_HORI_4P as HORI, NES_JOYPAD as PAD, NES_POWER_PAD_A as MAT,
        NES_SNES_MOUSE as MOUSE, NES_ZAPPER as ZAPPER,
    };
    use top_core::nes::{
        NesConsoleProfile::{AvFamicom, FamicomRf, Nes001},
        PowerOnRamPattern,
    };
    use top_host_api::PortSet;

    // Without a battery, so that both ways of starting give the same RAM.
    let mut rom = battery_rom();
    rom[6] = 0;
    for (profile, chosen, plugged) in [
        (Nes001, [FOUR, PAD], [FOUR, FOUR]),
        (Nes001, [PAD, FOUR], [FOUR, FOUR]),
        (Nes001, [FOUR, FOUR], [FOUR, FOUR]),
        (Nes001, [ZAPPER, FOUR], [FOUR, FOUR]),
        (Nes001, [FOUR, ZAPPER], [PAD, ZAPPER]),
        (Nes001, [FOUR, HORI], [FOUR, FOUR]),
        (Nes001, [MAT, ZAPPER], [MAT, ZAPPER]),
        (AvFamicom, [FOUR, HORI], [FOUR, HORI]),
        (AvFamicom, [FOUR, ZAPPER], [FOUR, ZAPPER]),
        (AvFamicom, [FOUR, MOUSE], [PAD, MOUSE]),
        (AvFamicom, [MOUSE, FOUR], [FOUR, FOUR]),
        (AvFamicom, [MOUSE, HORI], [MOUSE, HORI]),
        (FamicomRf, [FOUR, HORI], [PAD, HORI]),
        (FamicomRf, [ZAPPER, FOUR], [PAD, PAD]),
    ] {
        let what = format!("{profile:?}, {chosen:?}");
        let boot = |port_devices, ram_pattern| {
            let mut config = NesConfig::new(profile);
            config.ram_pattern = ram_pattern;
            let options = super::NesBootOptions {
                port_devices,
                ..super::NesBootOptions::default()
            };
            boot_desktop_session(&rom, config, options, None).unwrap()
        };
        let devices =
            |session: &NesSession| [0, 1].map(|port| PortSet::device(session, port).unwrap());
        let mut first = boot(chosen, PowerOnRamPattern::AllZero);
        assert_eq!(devices(&first), plugged, "{what}");
        let mut second = boot(plugged, PowerOnRamPattern::AllZero);
        assert_eq!(devices(&second), plugged, "{what}");
        let hash = first.state_hash().unwrap();
        assert_eq!(second.state_hash().unwrap(), hash, "{what}");

        push_opt(&mut first, super::NES_POWER_ON_RAM_KEY, "all-ff").unwrap();
        assert_eq!(devices(&first), plugged, "{what} again");
        let hash = first.state_hash().unwrap();
        let mut other = boot(plugged, PowerOnRamPattern::AllFf);
        assert_eq!(other.state_hash().unwrap(), hash, "{what} again");

        first.run_frame().unwrap();
        assert_eq!(devices(&first), plugged, "{what} after a field");
    }
}

/// An input that needs more than one place in the queue is refused whole.
#[test]
fn an_input_that_finds_the_queue_almost_full_leaves_nothing_in_it() {
    use top_core::nes::NesConsoleProfile::{FamicomRf, Nes001};
    use top_host_api::PortSet;

    let pad = |port, buttons| HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    };
    let fill = |profile, port_devices| {
        let options = super::NesBootOptions {
            port_devices,
            ..super::NesBootOptions::default()
        };
        let config = NesConfig::new(profile);
        let mut session = boot_desktop_session(&battery_rom(), config, options, None).unwrap();
        while session.system().nes_event_room() > 1 {
            session.push_event(pad(0, 0)).unwrap();
        }
        session
    };

    let mut session = fill(FamicomRf, [super::NES_JOYPAD; 2]);
    let hash = session.state_hash().unwrap();
    let microphone = pad(1, 1 << 9);
    assert_eq!(
        CoreSession::push_event(&mut session, microphone.clone()),
        Err(EventError::Full)
    );
    assert_eq!(session.state_hash().unwrap(), hash);
    CoreSession::push_event(&mut session, pad(0, 0)).unwrap();
    session.run_frame().unwrap();
    CoreSession::push_event(&mut session, microphone).unwrap();

    let four_score = [super::NES_FOUR_SCORE; 2];
    let mut session = fill(Nes001, four_score);
    let hash = session.state_hash().unwrap();
    assert!(PortSet::set_device(&mut session, 1, super::NES_ZAPPER).is_err());
    assert_eq!(session.state_hash().unwrap(), hash);
    assert_eq!(PortSet::device(&session, 1), Some(super::NES_FOUR_SCORE));
}

/// The second port of an AV Famicom is a jack and the expansion port. What is
/// chosen for it last is what it has.
#[test]
fn a_device_for_the_jack_takes_the_one_in_the_expansion_port_out() {
    use super::{
        NES_FOUR_SCORE as FOUR, NES_HORI_4P as HORI, NES_JOYPAD as PAD, NES_SNES_MOUSE as MOUSE,
        NES_ZAPPER as ZAPPER,
    };
    use top_core::nes::{NesConsoleProfile::AvFamicom, NesPortDevice};
    use top_host_api::PortSet;

    for (before, port, device, after) in [
        ([PAD, ZAPPER], 1, MOUSE, [PAD, MOUSE]),
        ([PAD, HORI], 1, FOUR, [FOUR, FOUR]),
        ([FOUR, HORI], 1, PAD, [PAD, PAD]),
        ([FOUR, HORI], 1, MOUSE, [PAD, MOUSE]),
        ([PAD, HORI], 0, FOUR, [FOUR, HORI]),
        ([PAD, HORI], 0, MOUSE, [MOUSE, HORI]),
    ] {
        let config = NesConfig::new(AvFamicom);
        let options = super::NesBootOptions {
            port_devices: before,
            ..super::NesBootOptions::default()
        };
        let mut session = boot_desktop_session(&battery_rom(), config, options, None).unwrap();
        session.run_frame().unwrap();
        PortSet::set_device(&mut session, port, device).unwrap();
        for field in 0..2 {
            let devices = [0, 1].map(|port| PortSet::device(&session, port).unwrap());
            assert_eq!(devices, after, "{before:?}, field {field}");
            session.run_frame().unwrap();
        }
        if after[0] == PAD {
            let jack = session.system().nes_port_device(0);
            assert_eq!(jack, NesPortDevice::StandardPad, "{before:?}");
        }
        if after[1] == MOUSE {
            let kind = HostEventKind::Mouse {
                port: 1,
                dx: 5,
                dy: 4,
                buttons: 1,
            };
            CoreSession::push_event(&mut session, HostEvent { at: None, kind }).unwrap();
        }
    }
}

/// Two eyes side by side double the width of the picture.
#[test]
fn the_picture_moves_neither_the_aim_of_a_gun_nor_the_machine() {
    use crate::NtscFilter;
    use top_host_api::ExecutionPhase::Retained;

    let mut plain = shutter_session(2);
    let mut other = shutter_session(2);
    let crop = plain.crop_preset();
    assert_ne!(crop, super::NesCropPreset::Off);
    other.set_picture(&super::NesBootOptions {
        crop: super::NesCropPreset::Off,
        filter: NtscFilter::Composite,
        stereo: super::Nes3dView::SideBySide,
        ..super::NesBootOptions::default()
    });
    for _ in 0..6 {
        shutter_frame(&mut plain, Retained);
        shutter_frame(&mut other, Retained);
    }
    let [flat, wide] = [&plain, &other].map(|session| session.gun_geometry().unwrap());
    assert_eq!(wide.source, [2 * flat.source[0], flat.source[1]]);
    assert_eq!(wide.active, flat.active);
    assert_eq!(wide.beam, flat.beam);
    assert_eq!(other.crop_preset(), crop);
    assert_eq!(plain.state_hash().unwrap(), other.state_hash().unwrap());
}

#[test]
fn a_console_that_starts_again_has_the_confirmed_save_at_power_on() {
    use top_host_api::OptionSet;

    let config = NesConfig::ntsc();
    let options = super::NesBootOptions::default();
    let mut session = boot_desktop_session(&battery_rom(), config, options, None).unwrap();
    assert_eq!(session.power_on_save(), Some(&[0; 0x2000][..]));
    session.run_frame().unwrap();
    session.run_frame().unwrap();
    assert_eq!(session.power_on_save().unwrap()[0], 0);
    push_opt(&mut session, super::NES_REGION_KEY, "pal").unwrap();
    assert_eq!(session.power_on_save().unwrap()[0], 0x42);

    // Without the file of its cartridge this one cannot start again, and it
    // does not say that it is of another region.
    let mut fixed = self::session();
    assert_eq!(
        push_opt(&mut fixed, super::NES_REGION_KEY, "pal"),
        Err(EventError::Unsupported)
    );
    assert_eq!(fixed.value(super::NES_REGION_KEY), Some("auto"));
}
