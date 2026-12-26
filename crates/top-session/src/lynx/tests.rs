// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{LynxSaveStore, WriteAck};
use top_core::cartridge::lynx::{
    Bank, BankKind, Eeprom, EepromChip, EepromOrg, Geometry, ResolveOptions, resolve,
};

const TIMER_PROGRAM: &[u8] = &[
    0xa5, 0x80, // LDA $80
    0xf0, 0xfc, // BEQ $0200
    0xcd, 0x00, 0xfd, // CMP TIM0BKUP
    0xf0, 0xf7, // BEQ $0200
    0x8d, 0x00, 0xfd, // STA TIM0BKUP
    0x80, 0xf2, // BRA $0200
];

fn bll(code: &[u8]) -> Vec<u8> {
    let len = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
    let mut image = vec![0x80, 8, 2, 0, len[0], len[1], b'B', b'S', b'9', b'3'];
    image.extend_from_slice(code);
    image
}

fn session(code: &[u8]) -> LynxSession {
    let image = bll(code);
    let cart = resolve(&image, ResolveOptions::default()).unwrap();
    LynxSession::boot(
        &cart,
        LynxConfig::default(),
        None,
        LynxInitialSaves::default(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[derive(Default)]
struct Output {
    first: Option<u64>,
    next: u64,
    count: u64,
}

impl top_host_api::AudioSink for Output {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, PCM_RATE);
        if self.first.is_none() {
            self.first = Some(batch.first);
            self.next = batch.first;
        }
        assert_eq!(batch.first, self.next);
        let len = batch.frames.len() as u64;
        self.next += len;
        self.count += len;
    }
}

struct Effects;

impl top_host_api::EffectSink for Effects {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

const CONTROL: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn run(session: &mut LynxSession, audio: &mut Output, ctl: RunControl) -> RunOutcome {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio,
        effects: &mut Effects,
    };
    session.run_frame(ctl, &mut out)
}

fn field(session: &mut LynxSession, audio: &mut Output) {
    assert_eq!(run(session, audio, CONTROL), RunOutcome::FrameDone);
}

fn pad(session: &mut LynxSession, buttons: u16) {
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad { port: 0, buttons },
        })
        .unwrap();
}

#[test]
fn lynx_cut_debugger_stop_retains_target_and_prefix() {
    let mut straight = session(TIMER_PROGRAM);
    let mut split = session(TIMER_PROGRAM);
    let (mut pcm_a, mut pcm_b) = (Output::default(), Output::default());
    field(&mut straight, &mut pcm_a);
    field(&mut split, &mut pcm_b);
    let opening = split.cut().edge;
    let target = split.system.next_frame_cut();
    split.attach_debugger(0x80).unwrap();
    split.debugger.as_mut().unwrap().obs.after = opening + 16_000;
    let RunOutcome::Stopped(reason) = run(&mut split, &mut pcm_b, CONTROL) else {
        panic!("watchpoint did not stop");
    };
    assert_eq!(reason.field_target, target);
    assert!((opening + 16_000..target.edge).contains(&reason.cut.edge));
    let prefix = split.capture.as_ref().unwrap();
    assert!(prefix.prefix.unwrap().codes() > 0);
    assert!(!prefix.pcm.frames.is_empty());
    let mut slot = split.checkpoint().unwrap();
    split.detach_debugger();
    field(&mut split, &mut pcm_b);
    field(&mut straight, &mut pcm_a);
    assert_eq!(split.cut(), target);
    assert_eq!(split.digests(), straight.digests());
    assert_eq!(split.state_hash().unwrap(), straight.state_hash().unwrap());
    assert_eq!(pcm_a.next, pcm_b.next);
    split.restore_checkpoint(&mut slot).unwrap();
    field(&mut split, &mut Output::default());
    assert_eq!(split.digests(), straight.digests());
}

#[test]
fn lynx_pacing_50_60_75hz_and_midrun_rate_change() {
    let mut session = session(TIMER_PROGRAM);
    let mut pcm = Output::default();
    let mut expected = ratio(200_000, 3_339);
    assert_eq!(session.av_info().fps, expected);
    for (backup, period, rate) in [
        (158, 267_120, ratio(200_000, 3_339)),
        (126, 213_360, ratio(200_000, 2_667)),
        (189, 319_200, ratio(20_000, 399)),
    ] {
        session.debug_write_dram(0x80, backup).unwrap();
        field(&mut session, &mut pcm);
        assert_eq!(session.av_info().fps, expected);
        field(&mut session, &mut pcm);
        if expected != rate {
            assert_eq!(session.av_info().fps, expected);
        }
        // A write can change the next prediction's distance until both ends
        // land on real VBlank edges. Wait for two complete aligned periods.
        for _ in 0..4 {
            field(&mut session, &mut pcm);
        }
        assert_eq!(session.av_info().fps, rate);
        assert_eq!(session.fixed_field_ticks(), period);
        expected = rate;
    }
    assert!(pcm.count.abs_diff(session.cut().edge * 3 / 1000) <= 1);
    let positional = session.save_bytes(StateContext::SameBinary).unwrap();
    session.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(session.av_info().fps, ratio(200_000, 3_339));
    session
        .load_bytes(StateContext::SameBinary, &positional)
        .unwrap();
    assert_eq!(session.av_info().fps, expected);
}

#[test]
fn lynx_file_state_rejects_wrong_frame_cut() {
    let mut reader = session(TIMER_PROGRAM);
    let before = reader.state_hash().unwrap();
    let mut state = reader.save_bytes(StateContext::File).unwrap();
    state[5] = 2;
    assert_eq!(
        reader.load_bytes(StateContext::File, &state),
        Err(StateError::Incompatible)
    );
    assert_eq!(reader.state_hash().unwrap(), before);
}

#[test]
fn lynx_claim_refuses_bll_direct_load() {
    let bytes = bll(TIMER_PROGRAM);
    let image = resolve(&bytes, ResolveOptions::default()).unwrap();
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert!(matches!(
            LynxSession::boot(
                &image,
                LynxConfig::default(),
                None,
                LynxInitialSaves::default(),
                Some(claim),
                NonZeroU64::MIN
            ),
            Err(LynxLaunchError::Machine(LynxError::ClaimRefused { .. }))
        ));
    }
}

// Exercise dispatch with the same gate that a qualified stock launch enters.
// Synthetic firmware is separately refused by the production preflight.
fn claimed() -> LynxSession {
    let mut session = session(TIMER_PROGRAM);
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::Refused)
    );
    session.gate.enter(IntegrityClaim::Hardcore);
    session
}

#[test]
fn verify_takes_its_input_from_the_movie_only() {
    let mut session = session(TIMER_PROGRAM);
    assert!(session.enter_verify().is_err());
    session.gate.enter(IntegrityClaim::Verify);
    let input = HostEventKind::Pad {
        port: 0,
        buttons: 1,
    };
    crate::verify::proof::only_the_movie_reaches(&mut session, VerifyHold::mint(), &input, false);
}

#[test]
fn lynx_claim_refuses_cheats_and_debug_write() {
    let mut session = claimed();
    let patches = top_cheats::Patches::from_patches([top_cheats::Patch::RamByte {
        address: 0xfe00,
        value: 1,
    }]);
    let before = session.state_hash().unwrap();
    assert_eq!(session.set_patches(patches), Err(DebugError::Refused));
    assert_eq!(
        session.debug_write_dram(0xfe00, 1),
        Err(DebugError::Refused)
    );
    assert_eq!(session.state_hash().unwrap(), before);
}

#[test]
fn lynx_claims_refuse_active_cheats_on_entry_and_while_held() {
    let patch = top_cheats::Patch::RamByte {
        address: 0xfe00,
        value: 1,
    };
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        // Active cheat refuses entry with the named IntegrityOption before cold-boot taint.
        let mut cheated = session(TIMER_PROGRAM);
        cheated
            .set_patches(top_cheats::Patches::from_patches([patch]))
            .unwrap();
        assert_eq!(
            cheated.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(CLAIM_CHEATS))
        );
        assert_eq!(cheated.active_integrity_claim(), None);

        // Clearing the cheat leaves the timeline tainted and refuses entry.
        cheated.set_patches(top_cheats::Patches::new()).unwrap();
        assert_eq!(
            cheated.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        assert_eq!(cheated.active_integrity_claim(), None);

        // Enabling a cheat while the claim is held is refused without dropping the claim.
        let mut held = session(TIMER_PROGRAM);
        held.gate.enter(claim);
        assert_eq!(
            held.set_patches(top_cheats::Patches::from_patches([patch])),
            Err(DebugError::Refused)
        );
        assert!(held.cheats().is_empty());
        assert_eq!(held.active_integrity_claim(), Some(claim));
    }
}

#[test]
fn lynx_claim_refuses_user_load_and_rewind() {
    let mut session = claimed();
    let saved = session.save_bytes(StateContext::File).unwrap();
    assert_eq!(
        session.load_state(StateContext::File, StateSource::Bytes(&saved)),
        Err(StateError::Refused)
    );
    assert_eq!(session.rewind(1), Err(StateError::Refused));
    assert_eq!(
        session.set_run_ahead(NonZeroU8::new(1)),
        Err(DebugError::Refused)
    );
}

#[test]
fn lynx_claim_refuses_informed_overlays_and_debugger_attach() {
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut session = session(TIMER_PROGRAM);
        session.gate.enter(claim);
        assert_eq!(
            session.set_informed_overlays(true),
            Err(DebugError::Refused)
        );
        assert_eq!(session.attach_debugger(0xfe00), Err(DebugError::Refused));
        assert_eq!(
            session.set_lynx_collectors(crate::LynxCollectorFlags::ALL),
            Err(DebugError::Refused)
        );
        assert!(session.probe().is_none());
        assert_eq!(session.active_integrity_claim(), Some(claim));

        // Opening the debugger explicitly leaves claims mode (ADR-0027 §11.3)
        // and invalidates cold boot so claims cannot be re-entered without reset.
        session.open_debugger_leaving_claim().unwrap();
        assert_eq!(session.active_integrity_claim(), None);
        assert!(session.debugger_attached());
        assert!(session.probe().is_some());
        assert_eq!(
            session.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
    }
}

#[test]
fn lynx_claim_admits_rotation_ghosting_and_follow_flip() {
    let mut session = claimed();
    for (key, value) in [
        ("lynx.rotation", "cw90"),
        ("lynx.lcd.ghosting", "on"),
        ("lynx.lcd.follow_flip", "on"),
        ("lynx.lcd.backlight", "off"),
    ] {
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: key.into(),
                    value: value.into(),
                },
            })
            .unwrap();
    }
    assert_eq!(
        session.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
    let av = session.av_info();
    assert_eq!((av.width, av.height, av.aspect), (102, 160, ratio(51, 80)));
    assert!(session.presentation().ghosting && session.presentation().follow_flip);
    assert!(!session.presentation().backlight);
}

fn store(code: &mut Vec<u8>, address: u16, value: u8) {
    let [lo, hi] = address.to_le_bytes();
    code.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]);
}

#[test]
fn lynx_rotation_and_follow_flip_no_double_invert() {
    for flipped in [false, true] {
        for left in [false, true] {
            let mut code = Vec::new();
            store(&mut code, 0xfc92, if left { 8 } else { 0 });
            store(&mut code, 0xfd92, if flipped { 11 } else { 9 });
            store(&mut code, 0xfda0, 10);
            code.extend_from_slice(&[0x80, 0xfe]);
            let mut native = session(&code);
            let mut rotated = session(&code);
            // Complete setup before stamping a pad edge.
            for seat in [&mut native, &mut rotated] {
                field(seat, &mut Output::default());
                assert_eq!(seat.system.lynx_left_hand(), left);
                assert_eq!(seat.system.lynx_lcd().flipped(), flipped);
            }
            rotated.set_presentation(LynxPresentation {
                rotation: Rotation::Cw90,
                ghosting: true,
                follow_flip: true,
                backlight: false,
            });
            pad(&mut rotated, 1 << 4); // Up maps to Left before inversion.
            field(&mut native, &mut Output::default());
            field(&mut rotated, &mut Output::default());
            assert_eq!(native.digests(), rotated.digests());
            let expected = if flipped || left { 0x10 } else { 0x20 };
            assert_eq!(rotated.system.lynx_peek(0xfcb0), expected);
            assert!(
                rotated
                    .retained_picture()
                    .unwrap()
                    .pixels
                    .iter()
                    .all(|&b| b == 0)
            );
        }
    }
}

#[test]
fn lynx_rewind_and_run_ahead_match_the_retained_timeline() {
    let mut straight = session(TIMER_PROGRAM);
    let mut predicted = session(TIMER_PROGRAM);
    predicted.set_run_ahead(NonZeroU8::new(2)).unwrap();
    assert!(predicted.configure_rewind(4 * 1024 * 1024, 8));
    let mut trace = Vec::new();
    let mut shown = Vec::new();
    for _ in 0..4 {
        field(&mut straight, &mut Output::default());
        field(&mut predicted, &mut Output::default());
        let hash = predicted.state_hash().unwrap();
        assert_eq!(hash, straight.state_hash().unwrap());
        assert_eq!(predicted.digests(), straight.digests());
        let job = predicted.capture_rewind().unwrap().unwrap();
        // The worker packs every other cut.
        if trace.len() % 2 == 1 {
            let raw = predicted.rewind_storage().1;
            assert!(predicted.accept_rewind(job.compress().unwrap()));
            assert!(predicted.rewind_storage().1 < raw);
        }
        shown.push(predicted.retained_picture().unwrap().pixels.to_vec());
        trace.push(hash);
    }
    predicted.rewind(2).unwrap();
    assert_eq!(predicted.state_hash().unwrap(), trace[1]);
    assert_eq!(
        predicted.retained_picture().unwrap().pixels,
        shown[1].as_slice()
    );
    for expected in &trace[2..] {
        field(&mut predicted, &mut Output::default());
        assert_eq!(predicted.state_hash().unwrap(), *expected);
    }
}

fn battery_program() -> Vec<u8> {
    let mut code = vec![
        0xad, 0xb0, 0xfc, // LDA JOYSTICK
        0x29, 1, // AND #A
        0xf0, 0xf9, // BEQ wait
    ];
    store(&mut code, 0xfcb3, 0x5a);
    store(&mut code, 0xfd8a, 0x10);
    // C46 x16 EWEN: start/opcode/address = 100110000.
    // WRITE cell 0: 101000000, followed by 16 data bits.
    for (number, bits) in [(0b100_110000, 9), (0b1_0100_0000_1010_0101_0011_1100, 25)] {
        store(&mut code, 0xfd87, 3);
        store(&mut code, 0xfd87, 2);
        // 128 clocks on RCART0 raise chip select.
        code.extend_from_slice(&[0xa2, 128, 0x9c, 0xb2, 0xfc, 0xca, 0xd0, 0xfa]);
        for bit in (0..bits).rev() {
            store(
                &mut code,
                0xfd8b,
                if number & (1 << bit) != 0 { 0x10 } else { 0 },
            );
            code.extend_from_slice(&[0x9c, 0xb2, 0xfc].repeat(4));
        }
    }
    store(&mut code, 0xfd87, 3);
    store(&mut code, 0xfd87, 2);
    code.extend_from_slice(&[0x80, 0xfe]);
    code
}

fn battery_options() -> ResolveOptions {
    let mut geometry = Geometry::EMPTY;
    geometry.banks[2] = Bank {
        kind: BankKind::PersistentRam,
        blocks: 256,
        page_size: 32,
    };
    ResolveOptions {
        geometry: Some(geometry),
        eeprom: Some(Eeprom::Microwire(EepromChip::C46, EepromOrg::X16)),
        ..ResolveOptions::default()
    }
}

fn flush_lynx_save(session: &mut LynxSession, store: LynxSaveStore, target: &mut Vec<u8>) {
    if let Some(write) = session.save_write(store).cloned() {
        let mut image = session.persisted_save(store).to_vec();
        for page in write.pages() {
            image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
        }
        *target = image;
        assert!(session.acknowledge_save(store, write.id(), WriteAck::Complete));
    }
}

#[test]
fn lynx_eeprom_and_nvram_confirmed_persistence_roundtrip() {
    let image = bll(&battery_program());
    let cart = resolve(&image, battery_options()).unwrap();
    let boot = |initial| {
        LynxSession::boot(
            &cart,
            LynxConfig::default(),
            None,
            initial,
            None,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let mut session = boot(LynxInitialSaves {
        eeprom: Some(&[0x22]),
        nvram: Some(&[0x33]),
    });
    let (e2p, nvram) = (LynxSaveStore::Eeprom, LynxSaveStore::Nvram);
    assert!(session.save_warnings().into_iter().all(|w| w.is_some()));
    assert!(session.configure_rewind(4 * 1024 * 1024, 8));
    field(&mut session, &mut Output::default());
    assert!(session.capture_rewind().unwrap().is_some());
    let mut clean = session.checkpoint().unwrap();
    pad(&mut session, 1 << 8);
    let predicted = RunControl {
        phase: ExecutionPhase::Speculative,
        ..CONTROL
    };
    assert_eq!(
        run(&mut session, &mut Output::default(), predicted),
        RunOutcome::FrameDone
    );
    assert_eq!(
        session.system.lynx_eeprom_bytes().unwrap()[..2],
        [0x3c, 0xa5]
    );
    assert_eq!(session.system.lynx_nvram_bytes()[0], 0x5a);
    assert!(session.save_write(e2p).is_none() && session.save_write(nvram).is_none());
    session.restore_checkpoint(&mut clean).unwrap();
    assert_eq!(session.system.lynx_eeprom_bytes().unwrap()[0], 0x22);
    assert_eq!(session.system.lynx_nvram_bytes()[0], 0x33);
    assert!(session.capture_rewind().unwrap().is_some());

    pad(&mut session, 1 << 8);
    field(&mut session, &mut Output::default());
    assert!(session.capture_rewind().unwrap().is_some());
    for store in [e2p, nvram] {
        let first = session.save_write(store).unwrap().clone();
        assert!(session.acknowledge_save(store, first.id(), WriteAck::Incomplete));
        let retry = session.save_write(store).unwrap().clone();
        assert_eq!(retry.pages(), first.pages());
        assert_ne!(retry.id(), first.id());
        assert!(session.acknowledge_save(store, retry.id(), WriteAck::Complete));
    }
    assert!(!session.system.lynx_battery_dirty());
    assert_eq!(session.persisted_save(e2p)[..2], [0x3c, 0xa5]);
    assert_eq!(session.persisted_save(nvram)[0], 0x5a);
    let mut e2p_image = session.persisted_save(e2p).to_vec();
    let mut nvram_image = session.persisted_save(nvram).to_vec();

    // Rewind stays attached, emits no notice, and writes the restored images.
    session.rewind(1).unwrap();
    assert_eq!(session.system.lynx_nvram_bytes()[0], 0x33);
    assert!(session.take_save_notice().is_none());
    flush_lynx_save(&mut session, e2p, &mut e2p_image);
    flush_lynx_save(&mut session, nvram, &mut nvram_image);
    assert_eq!((e2p_image[0], nvram_image[0]), (0x22, 0x33));

    // Saving again after rewind writes the second save.
    pad(&mut session, 1 << 8);
    field(&mut session, &mut Output::default());
    flush_lynx_save(&mut session, e2p, &mut e2p_image);
    flush_lynx_save(&mut session, nvram, &mut nvram_image);
    assert_eq!((&e2p_image[..2], nvram_image[0]), (&[0x3c, 0xa5][..], 0x5a));

    // Loading a savestate file still detaches and notifies once.
    let old = session.save_bytes(StateContext::File).unwrap();
    session.load_bytes(StateContext::File, &old).unwrap();
    assert!(session.take_save_notice().is_some());
    assert!(session.take_save_notice().is_none());
    field(&mut session, &mut Output::default());
    assert!(session.save_write(e2p).is_none() && session.save_write(nvram).is_none());
    let reopened = boot(LynxInitialSaves {
        eeprom: Some(&e2p_image),
        nvram: Some(&nvram_image),
    });
    assert_eq!(
        reopened.system.lynx_eeprom_bytes().unwrap()[..2],
        [0x3c, 0xa5]
    );
    assert_eq!(reopened.system.lynx_nvram_bytes()[0], 0x5a);
}

#[test]
fn lynx_rewind_with_in_flight_offer_writes_restored_image_next() {
    let image = bll(&battery_program());
    let cart = resolve(&image, battery_options()).unwrap();
    let mut session = LynxSession::boot(
        &cart,
        LynxConfig::default(),
        None,
        LynxInitialSaves {
            eeprom: Some(&[0x22]),
            nvram: Some(&[0x33]),
        },
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    let (e2p, nvram) = (LynxSaveStore::Eeprom, LynxSaveStore::Nvram);
    assert!(session.configure_rewind(4 * 1024 * 1024, 8));
    field(&mut session, &mut Output::default());
    assert!(session.capture_rewind().unwrap().is_some());

    pad(&mut session, 1 << 8);
    field(&mut session, &mut Output::default());
    let e2p_flight = session.save_write(e2p).unwrap().id();
    let nvram_flight = session.save_write(nvram).unwrap().id();

    // Rewind while the future offers are in flight, then complete them.
    session.rewind(1).unwrap();
    assert!(session.take_save_notice().is_none());
    assert!(session.acknowledge_save(e2p, e2p_flight, WriteAck::Complete));
    assert!(session.acknowledge_save(nvram, nvram_flight, WriteAck::Complete));

    // Next offers replace disk with the restored images.
    let mut e2p_image = session.persisted_save(e2p).to_vec();
    let mut nvram_image = session.persisted_save(nvram).to_vec();
    flush_lynx_save(&mut session, e2p, &mut e2p_image);
    flush_lynx_save(&mut session, nvram, &mut nvram_image);
    assert_eq!((e2p_image[0], nvram_image[0]), (0x22, 0x33));
    assert!(session.save_write(e2p).is_none() && session.save_write(nvram).is_none());
}

#[test]
fn lynx_cheats_patch_ram_and_physical_rom_and_validate_the_index() {
    let bytes = vec![0x11; 65_536];
    let cart = resolve(&bytes, ResolveOptions::default()).unwrap();
    let mut bios = [0xea; 512];
    bios[..3].copy_from_slice(&[0x4c, 0, 0xfe]);
    bios[0x1fc..0x1fe].copy_from_slice(&0xfe00_u16.to_le_bytes());
    let mut session = LynxSession::boot(
        &cart,
        LynxConfig::default(),
        Some(LynxBoot::synthetic(bios)),
        LynxInitialSaves::default(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut entry = top_cheats::IndexEntry {
        served_for: cart.image_sha1(),
        validated: Some(cart.image_sha1()),
        kind: "rom",
        codes: &["0:0:0:5A"],
    };
    assert_eq!(session.system.lynx_peek(0xfcb2), 0x11);
    let mut foreign = entry;
    foreign.served_for[0] ^= 1;
    assert_eq!(
        session.set_index_cheats(&foreign),
        Err(DebugError::InvalidTarget)
    );
    session.set_index_cheats(&entry).unwrap();
    assert_eq!(session.system.lynx_peek(0xfcb2), 0x5a);
    entry.codes = &["0:0:100:23"];
    assert_eq!(
        session.set_index_cheats(&entry),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.system.lynx_peek(0xfcb2), 0x5a);
    let ram =
        top_cheats::decode(top_cheats::System::Lynx, top_cheats::Kind::Ram, "FFFE:1234").unwrap();
    session
        .set_patches(top_cheats::Patches::from_patches([ram]))
        .unwrap();
    assert_eq!(session.system.lynx_peek(0xfcb2), 0x11);
    field(&mut session, &mut Output::default());
    assert_eq!(session.system.lynx_ram()[0xfffe..], [0x34, 0x12]);
}

#[test]
fn lynx_cut_debugger_stop_mid_scb_keeps_the_same_pcm_and_state() {
    const SCB: u16 = 0x1000;
    const SOURCE: u16 = 0x1200;
    const STRIDE: u16 = 17;
    const WATCH: u16 = SOURCE + 30 * STRIDE;

    let mut code = vec![0xad, 0xb0, 0xfc, 0x29, 1, 0xf0, 0xf9]; // Wait for A.
    for (address, value) in [
        (0xfc08, 0),
        (0xfc09, 0x40),
        (0xfc10, 0),
        (0xfc11, 0x10),
        (0xfc90, 1),
        (0xfd90, 0),
        (0xfc91, 1),
        (0xfd91, 0),
    ] {
        store(&mut code, address, value);
    }
    code.extend_from_slice(&[0x80, 0xfe]);
    code.resize(usize::from(SOURCE + 40 * STRIDE + 1 - 0x0200), 0);
    let scb = [0xc4, 0x98, 0x20, 0, 0, 0, 0x12, 0, 0, 0, 0, 0, 1, 0, 1];
    let start = usize::from(SCB - 0x0200);
    code[start..start + scb.len()].copy_from_slice(&scb);
    for line in 0..40 {
        let start = usize::from(SOURCE + line * STRIDE - 0x0200);
        code[start] = 17;
        code[start + 1..start + usize::from(STRIDE)].fill(0x99);
    }

    let mut debug = session(&code);
    let mut straight = session(&code);
    field(&mut straight, &mut Output::default());
    field(&mut debug, &mut Output::default());
    pad(&mut straight, 1 << 8);
    pad(&mut debug, 1 << 8);
    let target = debug.system.next_frame_cut();
    debug.attach_debugger(WATCH).unwrap();
    let RunOutcome::Stopped(reason) = run(&mut debug, &mut Output::default(), CONTROL) else {
        panic!("sprite source watcher did not stop");
    };
    assert_eq!(reason.field_target, target);
    assert_eq!(reason.stops[0].source, top_host_api::SourceId(1));
    assert_ne!(debug.system.lynx_peek(0xfc92) & 1, 0);
    assert!(!debug.capture.as_ref().unwrap().pcm.frames.is_empty());
    debug.detach_debugger();
    field(&mut debug, &mut Output::default());
    field(&mut straight, &mut Output::default());
    assert_eq!(debug.cut(), target);
    assert_eq!(debug.digests(), straight.digests());
    assert_eq!(debug.state_hash().unwrap(), straight.state_hash().unwrap());
}

#[test]
fn lynx_play_zero_cost_vs_observer_off() {
    use top_core::{Exec, Observer, Play, Silent};

    // Static compile-time guarantees that Play compiles out all observation hooks.
    const _: () = {
        assert!(!<Play as Exec>::OBSERVED);
        assert!(!<<Play as Exec>::Obs as Observer>::ENABLED);
        assert!(core::mem::size_of::<Play>() == 0);
        assert!(core::mem::size_of::<Silent>() == 0);
    };

    let mut plain = session(TIMER_PROGRAM);
    let mut attached_idle = session(TIMER_PROGRAM);
    attached_idle.open_debugger_leaving_claim().unwrap();
    assert!(attached_idle.debugger_attached());
    assert!(!attached_idle.debugger_armed());

    let mut pcm_plain = Output::default();
    let mut pcm_idle = Output::default();
    for _ in 0..3 {
        field(&mut plain, &mut pcm_plain);
        field(&mut attached_idle, &mut pcm_idle);
        assert_eq!(plain.cut(), attached_idle.cut());
        assert_eq!(plain.digests(), attached_idle.digests());
        assert_eq!(
            plain.state_hash().unwrap(),
            attached_idle.state_hash().unwrap()
        );
    }
    assert_eq!(pcm_plain.count, pcm_idle.count);
    assert!(
        attached_idle
            .lynx_observed_events()
            .is_some_and(alloc::collections::VecDeque::is_empty)
    );
}

fn observer_fixture_code() -> Vec<u8> {
    const SCB: u16 = 0x1000;
    const SOURCE: u16 = 0x1200;
    let mut code = Vec::new();
    for (address, value) in [
        (0xfda0, 0x05),
        (0xfdb0, 0x39),
        (0xfd20, 0x20),
        (0xfd21, 0x01),
        (0xfd24, 0x10),
        (0xfd25, 0x18),
        (0xfd9c, 0x10),
        (0xfd8c, 0x04),
        (0xfd8d, 0xa5),
        (0xfc08, 0x00),
        (0xfc09, 0x40),
        (0xfc10, 0x00),
        (0xfc11, 0x10),
        (0xfc90, 0x01),
        (0xfd90, 0x00),
        (0xfc91, 0x01),
        (0xfd91, 0x00),
    ] {
        store(&mut code, address, value);
    }
    code.extend_from_slice(&[0x80, 0xfe]);
    code.resize(usize::from(SOURCE + 32 - 0x0200), 0);
    let scb = [0xc4, 0x98, 0x20, 0, 0, 0, 0x12, 0, 0, 0, 0, 0, 1, 0, 1];
    let scb_off = usize::from(SCB - 0x0200);
    code[scb_off..scb_off + scb.len()].copy_from_slice(&scb);
    let src_off = usize::from(SOURCE - 0x0200);
    code[src_off] = 5;
    code[src_off + 1..src_off + 5].fill(0x11);
    code
}

#[test]
fn lynx_observer_on_preserves_canonical_digests() {
    use crate::{LynxCollectorFlags, LynxObservedEvent};
    use top_host_api::{TraceConfig, lynx as api};

    let code = observer_fixture_code();

    let mut baseline = session(&code);
    let mut observed = session(&code);
    observed
        .set_lynx_collectors(LynxCollectorFlags::ALL)
        .unwrap();
    observed
        .probe()
        .unwrap()
        .set_trace_logging(Some(TraceConfig {
            capacity: 512,
            cpus: api::CPU_MASK,
            capture_registers: true,
        }))
        .unwrap();

    let (mut pcm_base, mut pcm_obs) = (Output::default(), Output::default());
    let (
        mut saw_cpu,
        mut saw_bus,
        mut saw_lcd,
        mut saw_field,
        mut saw_suzy_access,
        mut saw_suzy_done,
        mut saw_audio_stems,
        mut saw_mmio,
    ) = (false, false, false, false, false, false, false, false);
    for _ in 0..2 {
        field(&mut baseline, &mut pcm_base);
        field(&mut observed, &mut pcm_obs);
        assert_eq!(observed.cut(), baseline.cut());
        assert_eq!(observed.digests(), baseline.digests());
        assert_eq!(
            observed.state_hash().unwrap(),
            baseline.state_hash().unwrap()
        );
        for event in observed.lynx_observed_events().unwrap() {
            match event {
                LynxObservedEvent::CpuInsn { .. } => saw_cpu = true,
                LynxObservedEvent::BusCycle { .. } => saw_bus = true,
                LynxObservedEvent::LcdDma { .. } => saw_lcd = true,
                LynxObservedEvent::FieldEdge { .. } => saw_field = true,
                LynxObservedEvent::SuzyAccess { .. } => saw_suzy_access = true,
                LynxObservedEvent::SuzyDone { .. } => saw_suzy_done = true,
                LynxObservedEvent::MikeyAudioStems { .. } => saw_audio_stems = true,
                LynxObservedEvent::MmioWrite { .. } => saw_mmio = true,
                _ => {}
            }
        }
    }
    assert_eq!(pcm_base.count, pcm_obs.count);

    assert!(saw_cpu);
    assert!(saw_bus);
    assert!(saw_lcd);
    assert!(saw_field);
    assert!(saw_suzy_access);
    assert!(saw_suzy_done);
    assert!(saw_audio_stems);
    assert!(saw_mmio);
    let trace = observed.probe().unwrap().trace_log().unwrap();
    assert!(!trace.entries.is_empty());
    assert!(trace.entries.iter().all(|e| e.registers.is_some()));
}

#[test]
fn lynx_scheduler_instantiation_budget_guard() {
    use crate::{LynxCollectorFlags, LynxSharedObserver};
    use core::any::TypeId;
    use top_core::{Exec, Inspect, Observer, Play, Silent};

    // Play uses Silent with OBSERVED == false and adds zero generic observer instantiations.
    const _: () = {
        assert!(!<Play as Exec>::OBSERVED);
        assert!(!Silent::ENABLED);
    };
    assert_eq!(TypeId::of::<<Play as Exec>::Obs>(), TypeId::of::<Silent>());

    // Every Lynx debugger run routes through the single concrete non-generic LynxSharedObserver.
    assert_eq!(
        TypeId::of::<Inspect<LynxSharedObserver>>(),
        TypeId::of::<Inspect<debug::Mux>>()
    );

    // Switching across collector combinations reuses the exact same Inspect<Mux> instance.
    let mut s = session(TIMER_PROGRAM);
    let combos = [
        LynxCollectorFlags::CPU_TRACE,
        LynxCollectorFlags::BUS_TRACE,
        LynxCollectorFlags::RASTER_LCD_DMA,
        LynxCollectorFlags::SUZY_SPRITE,
        LynxCollectorFlags::MIKEY_AUDIO_UART,
        LynxCollectorFlags::CPU_TRACE.union(LynxCollectorFlags::SUZY_SPRITE),
        LynxCollectorFlags::ALL,
        LynxCollectorFlags::NONE,
    ];
    for flags in combos {
        s.set_lynx_collectors(flags).unwrap();
        assert_eq!(s.lynx_collectors(), flags);
        assert_eq!(s.debugger_armed(), !flags.is_empty());
        field(&mut s, &mut Output::default());
    }
}

#[test]
fn lynx_probe_peek_side_effect_free_and_commands() {
    use top_host_api::{Rule, RuleSelector, StepUnit, lynx as api};

    let mut s = session(TIMER_PROGRAM);
    let before = s.state_hash().unwrap();
    {
        let probe = s.probe().unwrap();
        assert_eq!(probe.cpus().len(), 1);
        assert_eq!(probe.cpus()[0].name, "65SC02");
        assert_eq!(probe.sources().len(), 3);
        assert_eq!(probe.address_spaces().len(), 8);
        assert_eq!(probe.memory_len(api::BUS), Some(65_536));
        assert_eq!(probe.memory_len(api::DRAM), Some(65_536));
        assert_eq!(probe.memory_len(api::MIKEY_REGS), Some(256));
        assert_eq!(probe.memory_len(api::SUZY_REGS), Some(256));
        assert_eq!(probe.editable_spaces(), vec![api::DRAM]);

        let mut buf = [0u8; 4];
        probe.peek(api::BUS, 0x0200, &mut buf).unwrap();
        assert_eq!(&buf, &TIMER_PROGRAM[..4]);
        probe.peek(api::DRAM, 0x0200, &mut buf).unwrap();
        assert_eq!(&buf, &TIMER_PROGRAM[..4]);
        let mut reg = [0u8; 1];
        probe.peek(api::MIKEY_REGS, 0x8d, &mut reg).unwrap();
        probe.peek(api::SUZY_REGS, 0x92, &mut reg).unwrap();
        probe.peek(api::SUZY_REGS, 0xb2, &mut reg).unwrap();
        assert!(probe.registers(api::CPU).unwrap().len() >= 6);
        assert!(!probe.registers(api::SUZY).unwrap().is_empty());
        assert!(!probe.registers(api::MIKEY).unwrap().is_empty());
        assert!(probe.beam().is_some());
        let loc = probe.location(api::CPU).unwrap();
        assert_eq!(loc.pc, 0x0200);
        let rows = probe.listing(api::CPU, 0x0200, 3).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].text, "LDA $80");
        assert_eq!(
            probe
                .disassemble(api::CPU, 0x0200, &[0x80, 0xfe])
                .as_deref(),
            Some("BRA $0200")
        );
    }
    assert_eq!(s.state_hash().unwrap(), before);

    // Verify Probe breakpoint + instruction step + field step.
    let bp = s
        .probe()
        .unwrap()
        .set_rule(Rule {
            source: api::CPU,
            selector: RuleSelector::Instruction { pc: 0x0202 },
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = run(&mut s, &mut Output::default(), CONTROL) else {
        panic!("breakpoint at $0202 did not fire");
    };
    assert_eq!(stop.stops[0].rule_id, bp);
    s.probe().unwrap().clear_rule(bp).unwrap();

    let step_id = s
        .probe()
        .unwrap()
        .step(StepUnit::Instruction { master: api::CPU })
        .unwrap();
    let RunOutcome::Stopped(step_stop) = run(&mut s, &mut Output::default(), CONTROL) else {
        panic!("instruction step did not stop");
    };
    assert_eq!(step_stop.stops[0].rule_id, step_id);
}

fn scb_inspector_program() -> (Vec<u8>, u16) {
    // All SCB, source, and collision bytes are built by synthetic 65SC02 code.
    let mut code = Vec::new();
    let mut building_pc = 0;
    for (address, next, source) in [
        (0x1000_u16, 0x00fe_u16, 0x1200_u16),
        (0x1100, 0x1140, 0x1210),
    ] {
        let [next_lo, next_hi] = next.to_le_bytes();
        let [source_lo, source_hi] = source.to_le_bytes();
        let scb = [
            0xc4, 0x90, 0x03, next_lo, next_hi, source_lo, source_hi, 158, 0, 101, 0, 0, 1, 0, 1,
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef,
        ];
        for (offset, value) in (0_u16..).zip(scb) {
            building_pc = 0x0202 + u16::try_from(code.len()).unwrap();
            store(&mut code, address + offset, value);
        }
    }
    for (addr, value) in [
        (0x1140, 0x05),
        (0x1141, 0x04),
        (0x1142, 0x20),
        (0x1143, 0xff),
        (0x1144, 0),
        (0x1200, 0),
        (0x1210, 3),
        (0x1211, 0x12),
        (0x1212, 0),
        (0x1213, 0),
        (0x7fdf, 0xa3),
        (0xfda1, 0x05),
        (0xfdb1, 0x39),
        (0xfd95, 0x40),
        (0xfd20, 0x20),
        (0xfd21, 0x01),
        (0xfd24, 0x10),
        (0xfd25, 0x18),
        (0xfc09, 0x40),
        (0xfc0b, 0x60),
        (0xfc24, 0x20),
        (0xfc90, 1),
    ] {
        store(&mut code, addr, value);
    }
    for hi in [0x10, 0x11] {
        for (addr, value) in [
            (0xfc10, 0),
            (0xfc11, hi),
            (0xfd90, 0),
            (0xfc91, 5),
            (0xfd91, 0),
        ] {
            store(&mut code, addr, value);
        }
    }
    code.extend_from_slice(&[0x80, 0xfe]);
    (code, building_pc)
}

#[test]
#[allow(clippy::too_many_lines)] // Exercise the chain and all retained outputs in one run.
fn lynx_scb_inspection_and_steps_preserve_canonical_digests() {
    use top_host_api::{
        LYNX_SCB_STEP_EVENT, LynxScbCollision, LynxScbDisposition, LynxScbRect, LynxScbStop,
        LynxScbTicks, StopDetail, lynx as api,
    };

    let (code, building_pc) = scb_inspector_program();
    let mut play = session(&code);
    let mut inspected = session(&code);
    let (mut play_pcm, mut inspected_pcm) = (Output::default(), Output::default());
    field(&mut play, &mut play_pcm);

    let mut cuts = Vec::new();
    for index in 0..3 {
        let id = inspected.step_lynx_scb().unwrap();
        let RunOutcome::Stopped(reason) = run(&mut inspected, &mut inspected_pcm, CONTROL) else {
            panic!("expected SCB completion {index}");
        };
        assert!(!reason.step_pending);
        assert!(reason.stops.iter().any(|stop| {
            stop.rule_id == id
                && stop.source == api::SUZY
                && !stop.pending
                && matches!(
                    stop.detail,
                    StopDetail::Event {
                        kind: LYNX_SCB_STEP_EVENT,
                        ..
                    }
                )
        }));
        let launches = inspected.lynx_scb_launches().unwrap();
        assert_eq!(
            launches
                .iter()
                .flat_map(|launch| &launch.entries)
                .filter(|entry| entry.completed_at.is_some())
                .count(),
            index + 1
        );
        cuts.push(inspected.cut().edge);
    }
    assert!(cuts.windows(2).all(|pair| pair[0] < pair[1]));

    let launches = inspected.lynx_scb_launches().unwrap();
    assert_eq!(launches.len(), 2);
    let blank = &launches[0].entries[0];
    assert_eq!(blank.address, 0x1000);
    assert_eq!(blank.next, Some(0x00fe));
    assert_eq!(blank.completed_at.unwrap().edge + 1, cuts[0]);
    assert_eq!(
        blank.ticks,
        LynxScbTicks {
            setup: 38,
            offset: 56,
            data: 0,
            total: 94
        }
    );
    assert!(blank.preview.is_none());
    assert_eq!(
        blank.collision,
        Some(LynxScbCollision {
            max_id: Some(0),
            everon_flag: Some(true)
        })
    );

    let drawn = &launches[1].entries[0];
    assert_eq!(drawn.completed_at.unwrap().edge + 1, cuts[1]);
    let control = drawn.control.unwrap();
    assert_eq!(
        (control.sprctl0, control.sprctl1, control.sprcoll),
        (0xc4, 0x90, 3)
    );
    assert_eq!(
        (
            control.sprite_type,
            control.bits_per_pen,
            control.reload_depth
        ),
        (4, 4, 1)
    );
    let setup = drawn.setup.unwrap();
    assert_eq!((setup.data, setup.hpos, setup.vpos), (0x1210, 158, 101));
    assert_eq!(
        (setup.hsize, setup.vsize, setup.stretch, setup.tilt),
        (0x100, 0x100, 0, 0)
    );
    assert_eq!(
        setup.pens,
        core::array::from_fn(|i| u8::try_from(i).unwrap())
    );
    assert_eq!(drawn.next, Some(0x1140));
    assert_eq!(drawn.building_pc.unwrap().pc, building_pc);
    assert_eq!(drawn.writers.len(), 23);
    let preview = drawn.preview.as_ref().unwrap();
    assert_eq!(
        preview.bounds,
        LynxScbRect {
            x: 158,
            y: 101,
            width: 2,
            height: 1
        }
    );
    assert_eq!(preview.pixels, [0x12]);
    assert_eq!(preview.coverage, [0xc0]);
    assert_eq!(
        drawn.collision,
        Some(LynxScbCollision {
            max_id: Some(10),
            everon_flag: Some(false)
        })
    );
    assert_eq!(drawn.ticks.offset, 58); // Drawable record plus full terminal control charge.
    assert!(drawn.ticks.data > 0);

    let skipped = &launches[1].entries[1];
    assert_eq!(skipped.address, 0x1140);
    assert_eq!(skipped.disposition, LynxScbDisposition::Skipped);
    assert_eq!(skipped.next, Some(0x00ff));
    assert!(skipped.setup.is_none() && skipped.preview.is_none() && skipped.collision.is_none());
    assert_eq!(
        skipped.ticks,
        LynxScbTicks {
            setup: 10,
            offset: 0,
            data: 0,
            total: 10
        }
    );
    assert_eq!(launches[1].stop, Some(LynxScbStop::TerminalLink));

    field(&mut inspected, &mut inspected_pcm);
    assert_eq!(inspected.cut(), play.cut());
    assert_eq!(inspected.digests(), play.digests());
    assert_eq!(inspected.state_hash().unwrap(), play.state_hash().unwrap());
    assert_eq!(inspected_pcm.count, play_pcm.count);
}

mod guest_diagnostics {
    use super::*;
    use top_host_api::guest::{
        GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Kind, LynxEepromViolation,
        LynxEvidence, LynxRamReader, PromptContext, prompt,
    };

    const LOOP: [u8; 2] = [0x80, 0xfe];

    fn finding(session: &mut LynxSession, kind: Kind) -> Option<GuestDiagnostic> {
        session.open_lynx_guest_diagnostics().unwrap();
        field(session, &mut Output::default());
        let mut found = session
            .take_guest_diagnostics()
            .into_iter()
            .filter(|d| d.kind == kind);
        let first = found.next();
        assert!(found.next().is_none());
        assert!(session.take_guest_diagnostics().is_empty());
        first
    }

    fn detail(diagnostic: GuestDiagnostic) -> LynxEvidence {
        let GuestDetail::Lynx { evidence, .. } = diagnostic.detail else {
            panic!("missing evidence for {:?}", diagnostic.kind);
        };
        evidence
    }

    #[test]
    fn clipped_and_wrapping_draw_buffers() {
        for base in [0x4000_u16, 0xffff] {
            let mut code = observer_fixture_code();
            for register in [0x08, 0x09] {
                let patch = code
                    .windows(5)
                    .position(|bytes| bytes[0] == 0xa9 && bytes[2..] == [0x8d, register, 0xfc])
                    .unwrap();
                code[patch + 1] = base.to_le_bytes()[usize::from(register - 0x08)];
            }
            // Place the 8-pixel visible sprite starting at x=2.
            code[0x1000 - 0x0200 + 7] = 2;
            let found = finding(&mut session(&code), Kind::LynxDrawBufferOverrun);
            if base == 0xffff {
                let d = found.unwrap();
                assert_eq!(d.address, 0);
                assert!(matches!(
                    detail(d),
                    LynxEvidence::Draw {
                        base: 0xffff,
                        collision: false,
                        ..
                    }
                ));
            } else {
                assert!(found.is_none());
            }
        }
    }

    // One session with ERASE while locked, one issuing EWEN before ERASE.
    #[test]
    fn eeprom_erase_requires_write_enable() {
        for enabled in [false, true] {
            let mut code = Vec::new();
            store(&mut code, 0xfd8a, 0x10); // AUDIN is an output.
            if enabled {
                microwire(&mut code, 0b100_110000);
            }
            microwire(&mut code, 0b111_000000);
            code.extend_from_slice(&LOOP);
            let image = bll(&code);
            let cart = resolve(
                &image,
                ResolveOptions {
                    eeprom: Some(Eeprom::Microwire(EepromChip::C46, EepromOrg::X16)),
                    ..ResolveOptions::default()
                },
            )
            .unwrap();
            let mut lynx = LynxSession::boot(
                &cart,
                LynxConfig::default(),
                None,
                LynxInitialSaves::default(),
                None,
                NonZeroU64::MIN,
            )
            .unwrap();
            let found = finding(&mut lynx, Kind::LynxEepromProtocol);
            if enabled {
                assert!(found.is_none());
                assert_ne!(lynx.system.lynx_cart_debug().eeprom_busy_polls, 0);
            } else {
                assert_eq!(
                    detail(found.unwrap()),
                    LynxEvidence::Eeprom {
                        reason: LynxEepromViolation::WriteProtected,
                        remaining: 1,
                    }
                );
            }
        }
    }

    fn microwire(code: &mut Vec<u8>, bits: u16) {
        store(code, 0xfd87, 3);
        store(code, 0xfd87, 2);
        store(code, 0xfd8b, 0);
        for _ in 0..128 {
            code.extend_from_slice(&[0xad, 0xb2, 0xfc]);
        }
        for bit in (0..9).rev() {
            store(code, 0xfd8b, if bits & (1 << bit) == 0 { 0 } else { 0x10 });
            for _ in 0..4 {
                code.extend_from_slice(&[0xad, 0xb2, 0xfc]);
            }
        }
        store(code, 0xfd87, 3); // CS low.
        store(code, 0xfd87, 2);
    }

    #[test]
    fn stack_push_and_pull_distinguish_wrap_from_ordinary_access() {
        for (stack, opcode, expected) in [
            (0, 0x48, Some((0, 0xff))),
            (1, 0x48, None),
            (0xff, 0x68, Some((0xff, 0))),
            (0xfe, 0x68, None),
        ] {
            let code = [0xa2, stack, 0x9a, opcode, LOOP[0], LOOP[1]];
            let finding = finding(&mut session(&code), Kind::LynxStackWrap);
            assert_eq!(
                finding.map(detail),
                expected.map(|(before, after)| LynxEvidence::Stack { before, after })
            );
        }
    }

    #[test]
    fn math_result_reads_while_busy_and_after_completion() {
        for wait in [false, true] {
            let mut code = Vec::new();
            store(&mut code, 0xfc52, 7);
            store(&mut code, 0xfc54, 6);
            store(&mut code, 0xfc55, 0);
            if wait {
                // LDA SPRSYS; BMI back to LDA while math owns the registers.
                code.extend_from_slice(&[0xad, 0x92, 0xfc, 0x30, 0xfb]);
            }
            code.extend_from_slice(&[0xad, 0x60, 0xfc, LOOP[0], LOOP[1]]);
            let found = finding(&mut session(&code), Kind::LynxMathResultBusy);
            if wait {
                assert!(found.is_none());
            } else {
                let d = found.unwrap();
                assert_eq!(d.address, 0xfc60);
                assert!(matches!(detail(d), LynxEvidence::Math { remaining, .. } if remaining > 0));
                let rendered = prompt(
                    &d,
                    &PromptContext {
                        rom_sha1: Some("synthetic"),
                        symbol: &|_, _| Some("read_product".into()),
                    },
                );
                for expected in [
                    "Lynx",
                    "lynx-math-result-busy",
                    "$FC60",
                    "Master tick",
                    "SPRSYS",
                    "read_product",
                ] {
                    assert!(rendered.contains(expected), "{rendered}");
                }
            }
        }
    }

    #[test]
    fn scb_run_detects_a_repeated_address_and_accepts_a_terminal_link() {
        for next_hi in [0x10, 0x00] {
            let mut code = observer_fixture_code();
            // The one SCB is skipped, followed by itself or a terminal link.
            code[0x1000 - 0x0200 + 1] |= 4;
            code[0x1000 - 0x0200 + 4] = next_hi;
            let found = finding(&mut session(&code), Kind::LynxScbChain);
            assert_eq!(
                found.map(detail),
                (next_hi != 0).then_some(LynxEvidence::Scb {
                    first: 0x1000,
                    count: 2,
                    repeated: true
                })
            );
        }
    }

    #[test]
    fn dram_read_before_write_respects_bll_and_data_stores() {
        for initialized in [false, true] {
            let mut code = Vec::new();
            store(&mut code, 0xfd92, 0); // CPU is the only DRAM reader in this fixture.
            if initialized {
                store(&mut code, 0x2800, 0x2a);
            }
            code.extend_from_slice(&[0xad, 0x00, 0x28, LOOP[0], LOOP[1]]);
            let found = finding(&mut session(&code), Kind::LynxUninitialisedRam);
            if initialized {
                assert!(found.is_none());
            } else {
                let d = found.unwrap();
                assert_eq!(d.address, 0x2800);
                assert_eq!(
                    detail(d),
                    LynxEvidence::Ram {
                        source: LynxRamReader::Cpu,
                        value: 0
                    }
                );
            }
        }
    }

    #[test]
    fn uart_turbo_loopback_overruns_only_when_serdat_is_left_unread() {
        for drain in [false, true] {
            let mut code = Vec::new();
            store(&mut code, 0xfd9c, 0x10);
            store(&mut code, 0xfd8c, 0x04);
            for byte in [0x9a, 0x65, 0x12] {
                store(&mut code, 0xfd8d, byte);
                // Wait for TXEMPTY, then give local RX enough time to finish.
                code.extend_from_slice(&[0xad, 0x8c, 0xfd, 0x29, 0x20, 0xf0, 0xf9]);
                code.extend_from_slice(&[0xea; 32]);
                if drain {
                    code.extend_from_slice(&[0xad, 0x8d, 0xfd]);
                }
            }
            code.extend_from_slice(&LOOP);
            let found = finding(&mut session(&code), Kind::LynxUartOverrun);
            if drain {
                assert!(found.is_none());
            } else {
                assert!(
                    matches!(detail(found.unwrap()), LynxEvidence::Uart { status } if status & 8 != 0)
                );
            }
        }
    }

    #[test]
    fn lynx_guest_diagnostics_preserve_digests_and_rollback_at_a_watchpoint() {
        let code = [0xa2, 0, 0x9a, 0x48, LOOP[0], LOOP[1]];
        let (mut plain, mut observed) = (session(&code), session(&code));
        observed.gate.enter(IntegrityClaim::Hardcore);
        observed.open_lynx_guest_diagnostics().unwrap();
        assert_eq!(observed.active_integrity_claim(), None);
        observed.attach_debugger(0x0100).unwrap();
        assert!(observed.run_interval().is_err());
        assert!(observed.take_guest_diagnostics().is_empty());
        let mut audio = Output::default();
        field(&mut observed, &mut audio);
        assert!(
            observed
                .take_guest_diagnostics()
                .iter()
                .any(|d| d.kind == Kind::LynxStackWrap)
        );
        let mut plain_audio = Output::default();
        field(&mut plain, &mut plain_audio);
        assert!(plain.digests().is_some());
        assert_eq!(observed.digests(), plain.digests());
        assert_eq!(audio.count, plain_audio.count);
        assert_eq!(observed.state_hash().unwrap(), plain.state_hash().unwrap());
    }
}

fn lynx_audio_program() -> Vec<u8> {
    let mut code = Vec::new();
    for (address, value) in [
        (0xfd20, 48), // A: alternating LFSR output, ±48.
        (0xfd21, 1),
        (0xfd24, 99),
        (0xfd26, 99),
        (0xfd25, 0x19), // 32 master ticks per count, 100 counts per shift.
        (0xfd2a, 32),   // B: held DAC level 32, full gain on both ears.
        (0xfd40, 0x57), // A: gain 5 on the left, right disabled.
        (0xfd44, 0x10),
        (0xfd50, 0x01),
    ] {
        store(&mut code, address, value);
    }
    code.extend_from_slice(&[0xa5, 0x80, 0x80, 0xfc]); // LDA $80; BRA back.
    code
}

#[test]
#[allow(clippy::too_many_lines)] // Verifies mute, solo, scope, mid-frame stop, and canonical PCM parity together.
fn lynx_audio_monitor_mute_solo_preserves_pcm_digest_and_state() {
    use top_host_api::{LynxAudioMix, WorkspaceCommand};

    #[derive(Default)]
    struct Playback(Vec<[i16; 2]>);
    impl top_host_api::AudioSink for Playback {
        fn push(&mut self, batch: PcmBatch<'_>) {
            assert_eq!(batch.rate, PCM_RATE);
            self.0.extend_from_slice(batch.frames);
        }
    }

    fn playback(session: &mut LynxSession, audio: &mut Playback) -> RunOutcome {
        audio.0.clear();
        session.run_frame(
            CONTROL,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio,
                effects: &mut Effects,
            },
        )
    }

    let code = lynx_audio_program();
    let (mut plain, mut monitored) = (session(&code), session(&code));
    let (mut canonical, mut presented) = (Playback::default(), Playback::default());
    monitored.gate.enter(IntegrityClaim::Hardcore);
    assert_eq!(monitored.lynx_audio_panel(), Err(DebugError::Refused));
    assert_eq!(monitored.lynx_collectors(), crate::LynxCollectorFlags::NONE);
    monitored.open_lynx_audio_panel().unwrap();
    assert_eq!(monitored.active_integrity_claim(), None);
    assert!(
        monitored
            .integrity()
            .enhancements
            .contains(&EnhancementClass::InformedPresentation)
    );

    for mix in [
        LynxAudioMix::default(),
        LynxAudioMix {
            muted: [true, false, false, false],
            ..LynxAudioMix::default()
        },
        LynxAudioMix {
            muted: [true, false, false, false],
            solo: [true, false, false, false],
        },
    ] {
        WorkspaceCommand::LynxAudioMix(mix)
            .apply(&mut monitored)
            .unwrap();
        assert_eq!(playback(&mut plain, &mut canonical), RunOutcome::FrameDone);
        if mix.solo[0] {
            monitored.attach_debugger(0x80).unwrap();
            let edge = monitored.cut().edge;
            monitored.debugger.as_mut().unwrap().obs.after = edge + 16_000;
            assert!(matches!(
                playback(&mut monitored, &mut presented),
                RunOutcome::Stopped(_)
            ));
            assert!(presented.0.is_empty());
            monitored
                .debugger
                .as_mut()
                .unwrap()
                .obs
                .set_watch_before(None);
        }
        assert_eq!(
            playback(&mut monitored, &mut presented),
            RunOutcome::FrameDone
        );
        assert!(plain.digests().is_some());
        assert_eq!(plain.digests(), monitored.digests());
        assert_eq!(plain.state_hash().unwrap(), monitored.state_hash().unwrap());
        assert_eq!(plain.states.pcm.frames, monitored.states.pcm.frames);
        assert_eq!(canonical.0.len(), presented.0.len());

        if mix.solo[0] {
            assert_ne!(presented.0, canonical.0);
            assert!(presented.0.iter().all(|sample| sample[1] == 0));
            assert!(presented.0.contains(&[960, 0]));
            assert!(presented.0.contains(&[-960, 0]));
        } else if mix.muted[0] {
            assert_ne!(presented.0, canonical.0);
            assert!(presented.0.iter().all(|&sample| sample == [1_920; 2]));
        } else {
            assert_eq!(presented.0, canonical.0);
        }
    }

    let panel = monitored.lynx_audio_panel().unwrap();
    assert_eq!(panel.voices[0].tap_mask, 1);
    assert_eq!(panel.voices[0].shift_millihz, Some(5_000_000));
    assert_eq!(panel.voices[0].pattern_millihz, Some(2_500_000));
    assert_eq!(panel.weights[0], [5, 15, 15, 15]);
    assert_eq!(panel.weights[1], [0, 15, 15, 15]);
    let scope = panel.scope.unwrap();
    assert_eq!(scope.samples.len(), 1_536);
    assert_eq!(scope.first + 1_536, monitored.system.lynx_pcm_index());
    assert!(scope.samples.contains(&[48, 32, 0, 0]));
    assert!(scope.samples.contains(&[-48, 32, 0, 0]));

    WorkspaceCommand::LynxAudioPanel(false)
        .apply(&mut monitored)
        .unwrap();
    assert!(!monitored.debugger_armed());
    assert!(monitored.lynx_audio_panel().unwrap().scope.is_none());
}

/// The schema the running session publishes, which the active-entry list
/// reads, not the one of the settings page.
#[test]
fn every_session_option_has_a_class() {
    for def in super::option_schema() {
        assert!(def.enhancement.is_some(), "{} has no class", def.key);
    }
}

fn cc65_hle_cart(code: &[u8]) -> Vec<u8> {
    let mut header = [0u8; 64];
    header[0..4].copy_from_slice(b"LYNX");
    header[4..6].copy_from_slice(&1024u16.to_le_bytes());
    header[8..10].copy_from_slice(&1u16.to_le_bytes());
    let mut bank0 = vec![0u8; 1024];
    bank0[0] = 0xff;
    bank0[0x00cb] = 0;
    bank0[0x00cc..0x00ce].copy_from_slice(&0x00d3u16.to_le_bytes());
    bank0[0x00ce] = 0x88;
    bank0[0x00cf..0x00d1].copy_from_slice(&0x0200u16.to_le_bytes());
    let len = u16::try_from(code.len()).unwrap();
    bank0[0x00d1..0x00d3].copy_from_slice(&len.to_le_bytes());
    bank0[0x00d3..0x00d3 + code.len()].copy_from_slice(code);
    let mut image = header.to_vec();
    image.extend_from_slice(&bank0);
    image
}

#[test]
fn lynx_hle_boot_session_reports_enhancement_and_refuses_every_claim() {
    let image = cc65_hle_cart(&[0xa9, 0x42, 0x85, 0x80, 0x80, 0xfe]);
    let resolved = resolve(&image, ResolveOptions::default()).unwrap();
    let hle_config = LynxConfig {
        hle_boot: true,
        ..LynxConfig::default()
    };

    // Booting with a claim is refused immediately for Hardcore, Ranked, and Verify.
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert!(matches!(
            LynxSession::boot(
                &resolved,
                hle_config,
                None,
                LynxInitialSaves::default(),
                Some(claim),
                NonZeroU64::MIN,
            ),
            Err(LynxLaunchError::Integrity(DebugError::IntegrityOption(_)))
        ));
    }

    let mut session = LynxSession::boot(
        &resolved,
        hle_config,
        None,
        LynxInitialSaves::default(),
        None,
        NonZeroU64::MIN,
    )
    .expect("HLE boot starts a LynxSession without a stock boot ROM");

    assert_eq!(session.options().value(LYNX_HLE_BOOT_KEY), Some("on"));
    assert!(session.manifest_data().hle_boot);
    assert!(!session.manifest_data().stock_boot);
    assert_eq!(session.manifest_data().boot_rom_sha256, None);

    let row = session
        .options()
        .schema()
        .iter()
        .find(|row| row.key == LYNX_HLE_BOOT_KEY)
        .expect("lynx.hle_boot is in the session option schema");
    assert_eq!(row.default, "off");
    assert!(row.takes_effect_on_load);
    assert_eq!(row.enhancement, Some(EnhancementClass::MachineAltering));

    let report = session.integrity();
    assert!(
        report
            .enhancements
            .contains(&EnhancementClass::MachineAltering)
    );
    assert!(report.hacks.is_empty(), "HLE boot is not a HACK-NNNN entry");
    assert_eq!(
        report
            .options
            .iter()
            .find(|(k, _)| k == LYNX_HLE_BOOT_KEY)
            .map(|(_, v)| v.as_str()),
        Some("on")
    );

    // Boot-time option refuses live changes.
    assert_eq!(
        session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: LYNX_HLE_BOOT_KEY.into(),
                value: "off".into(),
            },
        }),
        Err(EventError::Unsupported)
    );

    // Entering any integrity claim on an HLE-booted session is refused.
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert_eq!(
            session.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(CLAIM_HLE))
        );
    }

    // Running a field executes the loaded cartridge code cleanly.
    field(&mut session, &mut Output::default());
    assert_eq!(session.system.lynx_ram()[0x80], 0x42);
}

#[test]
fn lynx_non_hle_session_reports_hle_boot_off() {
    let mut non_hle = self::session(&[0x80, 0xfe]);
    assert_eq!(non_hle.options().value(LYNX_HLE_BOOT_KEY), Some("off"));
    assert_eq!(
        non_hle
            .integrity()
            .options
            .iter()
            .find(|(k, _)| k == LYNX_HLE_BOOT_KEY)
            .map(|(_, v)| v.as_str()),
        Some("off")
    );
}
