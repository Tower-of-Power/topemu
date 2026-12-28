// SPDX-License-Identifier: MPL-2.0
//! `crates/top-core/src/mcd/bram.rs` B4/B6: independent offers, retained execution and import integrity.
use super::*;
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_core::{
    Board, CdBios, CdBiosStatus, CdModel, CdRegion, CdToc, MdOptions, Mode1Config, System,
};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, StateContext, StateError,
    StateSink, StateSource, VideoOut,
};

fn write(code: &mut Vec<u16>, value: u16, address: u32) {
    code.extend([
        0x33fc,
        value,
        u16::try_from(address >> 16).unwrap(),
        u16::from_be_bytes([address.to_be_bytes()[2], address.to_be_bytes()[3]]),
    ]);
}
fn session() -> NativeSession<MdCd> {
    let mut main = Vec::new();
    let sub = [
        0x0007, 0xfff0, 0, 8, 0x13fc, 0x005a, 0x00fe, 0x0001, 0x4e72, 0x2700,
    ];
    for (i, word) in sub.into_iter().enumerate() {
        write(&mut main, word, 0x42_0000 + u32::try_from(i).unwrap() * 2);
    }
    main.extend([0x13fc, 1, 0x00a1, 0x2001]);
    main.extend([0x13fc, 1, 0x00a1, 0x30f1]);
    main.extend([0x13fc, 0x00a5, 0x0020, 1]);
    main.extend([0x4e72, 0x2700]);
    let mut rom = vec![0; 0x800];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1b0..0x1bc]
        .copy_from_slice(&[b'R', b'A', 0xf8, 0x20, 0, 0x20, 0, 1, 0, 0x20, 0x3f, 0xff]);
    for (dst, word) in rom[0x200..].as_chunks_mut::<2>().0.iter_mut().zip(main) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    let system = System::power_on_mode1(
        Mode1Config {
            board: Board::EARLY_NTSC,
            options: MdOptions::default(),
            bios: CdBios::new(
                vec![0; top_core::CD_BIOS_LEN].into(),
                CdRegion::Usa,
                CdModel::Model1,
                CdBiosStatus::Candidate,
            )
            .unwrap(),
            toc: CdToc::default().with_fingerprint([1; 32]),
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: top_core::WordRamProfile::default(),
        },
        top_core::cartridge::Image::from_raw(rom.into()),
        Box::default(),
        &[],
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    NativeSession::new_cd(system).unwrap()
}
struct Sink;
impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}
impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}
fn field(s: &mut NativeSession<MdCd>, phase: ExecutionPhase) {
    let mut audio = Sink;
    let mut effects = Sink;
    assert_eq!(
        s.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: false,
                phase
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut effects
            }
        ),
        RunOutcome::FrameDone
    );
}
#[derive(Default)]
struct Bytes(Vec<u8>);
impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

#[test]
fn b4_b6_speculation_and_independent_save_store_acknowledgements() {
    let mut s = session();
    let bram = SaveStoreId::CdBram;
    let cart = SaveStoreId::Cartridge;
    assert_eq!(s.export_cd_bram(), &[0; top_core::CD_BRAM_LEN]);
    assert!(s.save_store_write(bram).is_none() && s.save_store_write(cart).is_none());
    let mut initial = Bytes::default();
    s.save_state(StateContext::SameBinary, &mut initial)
        .unwrap();
    field(&mut s, ExecutionPhase::Speculative);
    assert_eq!(s.export_cd_bram()[0], 0x5a);
    assert!(s.save_store_write(bram).is_none() && s.save_store_write(cart).is_none());
    s.load_state(StateContext::SameBinary, StateSource::Bytes(&initial.0))
        .unwrap();
    assert!(s.save_store_write(bram).is_none());
    field(&mut s, ExecutionPhase::Retained);
    let b = s.save_store_write(bram).unwrap().clone();
    let c = s.save_store_write(cart).unwrap().clone();
    assert_eq!(b.pages()[0].bytes[0], 0x5a);
    assert_eq!(c.pages()[0].bytes[0], 0xa5);
    assert!(s.acknowledge_save_store(cart, c.id(), WriteAck::Complete));
    assert!(s.save_store_write(cart).is_none());
    assert_eq!(s.save_store_write(bram), Some(&b));
    assert!(s.acknowledge_save_store(bram, b.id(), WriteAck::Incomplete));
    let retry = s.save_store_write(bram).unwrap().clone();
    assert_ne!(retry.id(), b.id());
    assert!(!s.acknowledge_save_store(bram, b.id(), WriteAck::Complete));
    assert!(s.acknowledge_save_store(bram, retry.id(), WriteAck::Complete));
    assert_eq!(s.persisted_save_store(bram), s.export_cd_bram());
    assert!(s.save_store_write(bram).is_none());
    field(&mut s, ExecutionPhase::Retained);
    assert!(s.save_store_write(bram).is_none()); // no changed bytes, no effect
    let exported = s.export_cd_bram().to_vec();
    let mut fresh = session();
    fresh.load_initial_cd_bram(&exported).unwrap();
    assert_eq!(fresh.export_cd_bram(), exported);
    assert!(fresh.save_store_write(bram).is_none()); // supplied image is the power-on baseline
}

#[test]
fn mode2_cart_and_bram_confirm_and_reopen_independently() {
    // Authored Main program writes the external battery, then uploads a
    // short Sub program that writes the internal battery and stops.
    let mut main = Vec::new();
    write(&mut main, 1, 0x70_0000);
    write(&mut main, 0xa5, 0x60_0000);
    for (i, word) in [7, 0xfff0, 0, 8, 0x13fc, 0x5a, 0xfe, 1, 0x4e72, 0x2700]
        .into_iter()
        .enumerate()
    {
        write(&mut main, word, 0x02_0000 + u32::try_from(i).unwrap() * 2);
    }
    main.extend([0x13fc, 1, 0x00a1, 0x2001, 0x60fe]);
    let mut image = vec![0; top_core::CD_BIOS_LEN];
    image[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    image[0x70..0x72].fill(0xff);
    for (dst, word) in image[0x200..].as_chunks_mut::<2>().0.iter_mut().zip(main) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    let bios = CdBios::new(
        image.into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    let size = top_core::cartridge::CdBackupSize::from_kib(64).unwrap();
    let boot = |battery: Option<&[u8]>| {
        crate::MdSettings::default()
            .load_disc_set_with_slot(
                bios.clone(),
                false,
                NonZeroU64::MIN,
                Vec::new(),
                None,
                Some((size, battery)),
            )
            .unwrap()
    };
    let cart = SaveStoreId::Cartridge;
    let bram = SaveStoreId::CdBram;
    let mut speculative = boot(None);
    field(&mut speculative, ExecutionPhase::Speculative);
    assert!(speculative.save_store_write(cart).is_none());
    assert!(speculative.save_store_write(bram).is_none());
    let mut live = boot(None);
    field(&mut live, ExecutionPhase::Retained);
    for (store, byte) in [(cart, 0xa5), (bram, 0x5a)] {
        let offer = live.save_store_write(store).unwrap().clone();
        assert_eq!(offer.pages()[0].bytes[0], byte);
        assert!(live.acknowledge_save_store(store, offer.id(), WriteAck::Complete));
    }
    let mut fresh = boot(Some(live.persisted_save_store(cart)));
    fresh
        .load_initial_cd_bram(live.persisted_save_store(bram))
        .unwrap();
    assert_eq!(fresh.persisted_save_store(cart).len(), 65_536);
    assert_eq!(fresh.persisted_save_store(cart)[0], 0xa5);
    assert_eq!(fresh.export_cd_bram()[0], 0x5a);
    field(&mut fresh, ExecutionPhase::Retained);
    assert!(fresh.save_store_write(cart).is_none());
    assert!(fresh.save_store_write(bram).is_none());
}

#[test]
fn bram_import_is_transactional_and_counts_as_outside_write() {
    let mut s = session();
    field(&mut s, ExecutionPhase::Retained);
    let before = s.export_cd_bram().to_vec();
    assert!(s.import_cd_bram(&[1; 17]).is_err());
    assert_eq!(s.export_cd_bram(), before);
    assert_eq!(s.outside_writes(), 0);
    s.import_cd_bram(&[0x42; top_core::CD_BRAM_LEN]).unwrap();
    assert_eq!(s.outside_writes(), 1);
    assert!(
        CoreSession::integrity(&s)
            .enhancements
            .contains(&top_host_api::EnhancementClass::MachineAltering)
    );
}

#[test]
fn changed_writes_returning_to_blank_still_create_first_confirmed_image() {
    let mut s = session();
    // Two outside writes at a non-boot cut stand in for changed write effects.
    field(&mut s, ExecutionPhase::Speculative);
    s.system
        .import_cd_bram(&[0; top_core::CD_BRAM_LEN])
        .unwrap();
    s.staging.confirm_cd_bram(&s.system);
    let store = SaveStoreId::CdBram;
    let write = s.save_store_write(store).unwrap().clone();
    assert_eq!(write.pages().len(), 2);
    assert!(write.pages().iter().flat_map(|p| &p.bytes).all(|&b| b == 0));
    assert!(s.acknowledge_save_store(store, write.id(), WriteAck::Complete));
    assert!(s.save_store_write(store).is_none());
}

#[test]
fn importing_at_power_on_is_an_outside_write_and_zero_import_creates_a_file() {
    let mut s = session();
    let image = [0; top_core::CD_BRAM_LEN];
    s.import_cd_bram(&image).unwrap();
    assert_eq!(s.outside_writes(), 1);
    let write = s.save_store_write(SaveStoreId::CdBram).unwrap();
    assert_eq!(write.pages().len(), 2);
    assert!(write.pages().iter().flat_map(|p| &p.bytes).all(|&b| b == 0));
    let mut fresh = session();
    fresh.load_initial_cd_bram(&image).unwrap();
    assert_eq!(fresh.outside_writes(), 0);
    field(&mut fresh, ExecutionPhase::Retained);
    assert_eq!(fresh.load_initial_cd_bram(&image), Err(StateError::Refused));
}

#[test]
fn integrity_mode_refuses_import_without_mutating_the_machine_or_offers() {
    let mut s = session();
    s.set_integrity_mode(true).unwrap();
    let cut = s.cut();
    assert!(matches!(s.import_cd_bram(&[42; top_core::CD_BRAM_LEN]),
        Err(top_host_api::DebugError::IntegrityOption(message)) if message.contains("integrity mode")));
    assert_eq!(s.cut(), cut);
    assert_eq!(s.outside_writes(), 0);
    assert!(s.export_cd_bram().iter().all(|&b| b == 0));
    assert!(s.save_store_write(SaveStoreId::CdBram).is_none());
}

#[test]
fn restoring_zero_with_a_write_generation_does_not_create_an_absent_file() {
    let mut s = session();
    s.system
        .import_cd_bram(&[1; top_core::CD_BRAM_LEN])
        .unwrap();
    s.system
        .import_cd_bram(&[0; top_core::CD_BRAM_LEN])
        .unwrap();
    let mut image = Bytes::default();
    s.save_state(StateContext::SameBinary, &mut image).unwrap();
    let mut fresh = session();
    fresh
        .load_state(StateContext::SameBinary, StateSource::Bytes(&image.0))
        .unwrap();
    assert!(fresh.save_store_write(SaveStoreId::CdBram).is_none());
    fresh.staging.confirm_cd_bram(&fresh.system);
    assert!(fresh.save_store_write(SaveStoreId::CdBram).is_none());
}

#[test]
fn paused_state_restore_offers_a_backup_after_an_older_acknowledgement() {
    let store = SaveStoreId::CdBram;
    let mut s = session();
    s.load_initial_cd_bram(&[1; top_core::CD_BRAM_LEN]).unwrap();
    let mut initial = Bytes::default();
    s.save_state(StateContext::SameBinary, &mut initial)
        .unwrap();
    s.import_cd_bram(&[2; top_core::CD_BRAM_LEN]).unwrap();
    let old = s.save_store_write(store).unwrap().clone();
    assert!(!old.backup_before_write());
    s.load_state(StateContext::SameBinary, StateSource::Bytes(&initial.0))
        .unwrap();
    s.acknowledge_save_store(store, old.id(), WriteAck::Complete);
    let restored = s.save_store_write(store).unwrap().clone();
    assert!(restored.backup_before_write());
    assert_eq!(restored.pages()[0].bytes, vec![1; top_state::PAGE]);
    s.acknowledge_save_store(store, restored.id(), WriteAck::Incomplete);
    assert!(s.save_store_write(store).unwrap().backup_before_write());
}

#[test]
fn gate_p_conformance_mdcd() {
    use crate::IntegrityClaim;
    use top_host_api::{DebugError, EventError, HostEvent, HostEventKind, StateToken};

    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut s = session();
        s.enter_integrity_claim(claim).unwrap();
        assert_eq!(s.active_integrity_claim(), Some(claim));
        assert!(s.integrity_mode());
        let mut saved = Bytes::default();
        assert_eq!(
            s.save_state(StateContext::File, &mut saved),
            Ok(StateToken::Unmanaged)
        );
        assert_eq!(
            s.load_state(StateContext::File, StateSource::Bytes(&saved.0)),
            Err(StateError::Refused)
        );
        assert_eq!(s.rewind(1), Err(StateError::Refused));
        assert!(matches!(
            s.import_cd_bram(&[7; top_core::CD_BRAM_LEN]),
            Err(DebugError::IntegrityOption(_))
        ));
        assert_eq!(
            s.set_cheats(top_cheats::Patches::from_patches([
                top_cheats::Patch::RamByte {
                    address: 0xff_0000,
                    value: 1,
                },
            ])),
            top_cheats::Support {
                rom: false,
                ram: false,
            }
        );
        assert_eq!(
            s.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: "md_strict_video".into(),
                    value: "on".into(),
                },
            }),
            Err(EventError::Refused)
        );
        assert_eq!(s.active_integrity_claim(), Some(claim));

        s.leave_integrity_claim();
        assert_eq!(s.active_integrity_claim(), None);
        assert_eq!(
            s.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        s.load_state(StateContext::File, StateSource::Bytes(&saved.0))
            .unwrap();
        assert_eq!(s.active_integrity_claim(), None);
    }

    let mut late = session();
    field(&mut late, ExecutionPhase::Retained);
    assert_eq!(
        late.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );
    late.set_integrity_mode(true).unwrap();
    assert!(late.integrity_mode());
    assert_eq!(late.active_integrity_claim(), None);
}
