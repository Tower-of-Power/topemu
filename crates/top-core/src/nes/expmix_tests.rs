// SPDX-License-Identifier: MPL-2.0
//! Expansion-audio routing and versioned mixer witnesses (ADR-0029 §§1.2, 5.2, 7.1).

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::av::{AudioSink, PcmBatch, audio_digest};
use top_state::{Put, Xxh64};
use top_time::NesTimebase;

use super::prelude::*;
use super::{
    Core1Snapshot, Core1SnapshotError, ExpansionAudioRouting, Nes, NesConfig, NesConsoleProfile,
    NesMixerRevision, NromCart, NromPrgRamPolicy,
    scheduler::{compute_fingerprint, compute_fingerprint_from_identity},
};
use crate::{Play, RunOutcome, System, Time};

fn build_rom(code: &[u8]) -> Vec<u8> {
    let mut image = vec![0; 16 + 16_384];
    image[..5].copy_from_slice(b"NES\x1a\x01");
    let prg = &mut image[16..];
    prg[..code.len()].copy_from_slice(code);
    prg[0x3ffc..0x3ffe].copy_from_slice(&0xc000u16.to_le_bytes());
    image
}

fn quiet_rom() -> Vec<u8> {
    // Tight JMP $C000 loop keeping all native APU channels silent.
    build_rom(&[0x4c, 0x00, 0xc0])
}

fn pulse_rom() -> Vec<u8> {
    // Enable Pulse 1 at 50% duty, constant volume 15, period 32, then spin.
    build_rom(&[
        0xa9, 0x01, 0x8d, 0x15, 0x40, // LDA #$01; STA $4015
        0xa9, 0xbf, 0x8d, 0x00, 0x40, // LDA #$BF; STA $4000
        0xa9, 0x20, 0x8d, 0x02, 0x40, // LDA #$20; STA $4002
        0xa9, 0x08, 0x8d, 0x03, 0x40, // LDA #$08; STA $4003
        0x4c, 0x14, 0xc0, // JMP $C014
    ])
}

fn new_sys(config: NesConfig, rom: &[u8]) -> System<Nes> {
    System::nes_power_on(config, rom, NonZeroU64::MIN).unwrap()
}

#[derive(Default)]
struct Pcm {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if self.frames.is_empty() {
            self.first = batch.first;
        }
        assert_eq!(batch.rate, 48_000);
        assert_eq!(
            batch.first,
            self.first + u64::try_from(self.frames.len()).unwrap()
        );
        self.frames.extend_from_slice(batch.frames);
    }
}

fn run_audio(sys: &mut System<Nes>, at: u64, output: &mut Pcm) {
    let cut = Time::nes(at);
    assert_eq!(
        sys.nes_run_until_audio(&mut Play, cut, output),
        RunOutcome::Reached(cut)
    );
}

fn rechecksum_snapshot(bytes: &mut [u8]) {
    let split = bytes.len() - 8;
    let (body, tail) = bytes.split_at_mut(split);
    let mut hasher = Xxh64::new(0);
    hasher.put(body);
    tail.copy_from_slice(&hasher.finish().to_be_bytes());
}

#[test]
fn profile_driven_expansion_audio_routing_defaults() {
    let rom = quiet_rom();
    let cases = [
        (
            NesConsoleProfile::FamicomRf,
            ExpansionAudioRouting::StockFamicomLoop,
            true,
        ),
        (
            NesConsoleProfile::AvFamicom,
            ExpansionAudioRouting::StockFamicomLoop,
            true,
        ),
        (
            NesConsoleProfile::Nes001,
            ExpansionAudioRouting::StockNesNone,
            false,
        ),
        (
            NesConsoleProfile::Nes101,
            ExpansionAudioRouting::StockNesNone,
            false,
        ),
        (
            NesConsoleProfile::PalNes,
            ExpansionAudioRouting::StockNesNone,
            false,
        ),
        (
            NesConsoleProfile::Dendy,
            ExpansionAudioRouting::StockNesNone,
            false,
        ),
    ];

    for (profile, expected_routing, routes_audio) in cases {
        let config = NesConfig::new(profile);
        assert_eq!(profile.default_expansion_routing(), expected_routing);
        assert_eq!(config.expansion_routing, expected_routing);
        assert_eq!(config.mixer_revision, NesMixerRevision::V1);

        let mut muted = new_sys(config, &rom);
        let mut driven = new_sys(config, &rom);
        driven.nes_set_expansion_sample(6_000);
        assert_eq!(driven.nes_expansion_sample(), 6_000);

        let mut pcm_muted = Pcm::default();
        let mut pcm_driven = Pcm::default();
        run_audio(&mut muted, 20_000, &mut pcm_muted);
        run_audio(&mut driven, 20_000, &mut pcm_driven);

        assert!(!pcm_muted.frames.is_empty());
        assert!(pcm_muted.frames.iter().all(|&frame| frame == [0, 0]));
        if routes_audio {
            assert!(pcm_driven.frames.iter().any(|&frame| frame[0] != 0));
            assert_ne!(pcm_driven.frames, pcm_muted.frames);
            assert_ne!(
                audio_digest(pcm_driven.first, &pcm_driven.frames),
                audio_digest(pcm_muted.first, &pcm_muted.frames),
            );
        } else {
            assert_eq!(pcm_driven.frames, pcm_muted.frames);
            assert_eq!(
                audio_digest(pcm_driven.first, &pcm_driven.frames),
                audio_digest(pcm_muted.first, &pcm_muted.frames),
            );
        }
    }
}

#[test]
fn nes001_mod_and_adapter_overrides_route_expansion_audio_distinctly() {
    let stock_cfg = NesConfig::ntsc();
    let mod_cfg =
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod);
    let adapter_cfg =
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::AdapterPassthrough);
    let loop_cfg =
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::StockFamicomLoop);

    assert_eq!(
        stock_cfg.expansion_routing,
        ExpansionAudioRouting::StockNesNone
    );
    assert_eq!(
        mod_cfg.expansion_routing,
        ExpansionAudioRouting::Nes001ExpAudioMod
    );
    assert_eq!(
        adapter_cfg.expansion_routing,
        ExpansionAudioRouting::AdapterPassthrough
    );

    for rom in [quiet_rom(), pulse_rom()] {
        let mut stock = new_sys(stock_cfg, &rom);
        let mut modded = new_sys(mod_cfg, &rom);
        let mut adapter = new_sys(adapter_cfg, &rom);
        let mut famicom_loop = new_sys(loop_cfg, &rom);

        for sys in [&mut stock, &mut modded, &mut adapter, &mut famicom_loop] {
            sys.nes_set_expansion_sample(5_000);
        }

        let mut pcm_stock = Pcm::default();
        let mut pcm_mod = Pcm::default();
        let mut pcm_adapter = Pcm::default();
        let mut pcm_loop = Pcm::default();
        run_audio(&mut stock, 25_000, &mut pcm_stock);
        run_audio(&mut modded, 25_000, &mut pcm_mod);
        run_audio(&mut adapter, 25_000, &mut pcm_adapter);
        run_audio(&mut famicom_loop, 25_000, &mut pcm_loop);

        assert_ne!(pcm_mod.frames, pcm_stock.frames);
        assert_ne!(pcm_adapter.frames, pcm_stock.frames);
        assert_eq!(pcm_mod.frames, pcm_loop.frames);
        assert_eq!(pcm_adapter.frames, pcm_loop.frames);

        let fingerprints = [
            stock.nes_identity_fingerprint(),
            modded.nes_identity_fingerprint(),
            adapter.nes_identity_fingerprint(),
            famicom_loop.nes_identity_fingerprint(),
        ];
        for (i, lhs) in fingerprints.iter().enumerate() {
            for rhs in &fingerprints[i + 1..] {
                assert_ne!(lhs, rhs);
            }
        }
    }
}

#[test]
fn identity_changes_on_expansion_routing_and_mixer_revision() {
    let rom = pulse_rom();
    let cart = NromCart::from_ines(&rom, NromPrgRamPolicy::HeaderOnly).unwrap();
    let stock_cfg = NesConfig::ntsc().with_mixer_revision(NesMixerRevision::V1);
    let mod_cfg = stock_cfg.with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod);
    let adapter_cfg = stock_cfg.with_expansion_routing(ExpansionAudioRouting::AdapterPassthrough);
    let loop_cfg = stock_cfg.with_expansion_routing(ExpansionAudioRouting::StockFamicomLoop);
    assert_eq!(stock_cfg, NesConfig::ntsc());

    // Machine identity binds both expansion_routing (byte 4) and mixer_revision (byte 5).
    let stock_id = stock_cfg.identity_bytes();
    let mod_id = mod_cfg.identity_bytes();
    assert_eq!(stock_id[4], ExpansionAudioRouting::StockNesNone.wire_id());
    assert_eq!(
        mod_id[4],
        ExpansionAudioRouting::Nes001ExpAudioMod.wire_id()
    );
    assert_eq!(stock_id[5], NesMixerRevision::V1.wire_id());

    let fingerprints = [
        compute_fingerprint(stock_cfg, &cart),
        compute_fingerprint(mod_cfg, &cart),
        compute_fingerprint(adapter_cfg, &cart),
        compute_fingerprint(loop_cfg, &cart),
    ];
    for (i, lhs) in fingerprints.iter().enumerate() {
        for rhs in &fingerprints[i + 1..] {
            assert_ne!(lhs, rhs);
        }
    }

    let mut bumped_rev_id = mod_id;
    bumped_rev_id[5] = 2;
    assert_ne!(
        compute_fingerprint_from_identity(mod_id, &cart),
        compute_fingerprint_from_identity(bumped_rev_id, &cart),
    );

    let sys = new_sys(mod_cfg, &rom);
    assert_eq!(
        sys.nes_identity_fingerprint(),
        compute_fingerprint(mod_cfg, &cart)
    );
}

#[test]
fn snapshot_rejects_mismatched_routing_and_mixer_revision_before_mutation() {
    let rom = pulse_rom();
    let stock_cfg = NesConfig::ntsc();
    let mod_cfg = stock_cfg.with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod);
    let adapter_cfg = stock_cfg.with_expansion_routing(ExpansionAudioRouting::AdapterPassthrough);

    let mut src = new_sys(mod_cfg, &rom);
    src.nes_set_expansion_sample(7_000);
    let mut src_pcm = Pcm::default();
    run_audio(&mut src, 12_000, &mut src_pcm);
    let snap = src.nes_capture_core1_snapshot().unwrap();
    assert_eq!(
        snap.expansion_routing,
        ExpansionAudioRouting::Nes001ExpAudioMod
    );
    assert_eq!(snap.mixer_revision, NesMixerRevision::V1);

    // Mismatched routing is rejected atomically before mutating live machine state.
    for foreign_cfg in [stock_cfg, adapter_cfg] {
        let mut target = new_sys(foreign_cfg, &rom);
        target.nes_set_expansion_sample(-1_234);
        let mut target_pcm = Pcm::default();
        run_audio(&mut target, 4_800, &mut target_pcm);
        let before_cut = target.cut();
        let before_regs = target.registers();
        let before_snap = target.nes_capture_core1_snapshot().unwrap();

        assert_eq!(
            target.nes_restore_core1_snapshot(&snap),
            Err(Core1SnapshotError::IdentityMismatch),
        );
        assert_eq!(target.cut(), before_cut);
        assert_eq!(target.registers(), before_regs);
        assert_eq!(target.nes_expansion_sample(), -1_234);
        assert_eq!(target.nes_capture_core1_snapshot().unwrap(), before_snap);
    }

    // Mismatched or unknown mixer_revision / routing wire tags are rejected on decode.
    let encoded = snap.encode();
    assert_eq!(
        encoded[7],
        ExpansionAudioRouting::Nes001ExpAudioMod.wire_id()
    );
    assert_eq!(encoded[8], NesMixerRevision::V1.wire_id());

    for bad_rev in [0u8, 2, u8::MAX] {
        let mut tampered = encoded.clone();
        tampered[8] = bad_rev;
        rechecksum_snapshot(&mut tampered);
        assert_eq!(
            Core1Snapshot::decode(&tampered),
            Err(Core1SnapshotError::InvalidEnvelope),
        );
    }
    for bad_routing in [4u8, u8::MAX] {
        let mut tampered = encoded.clone();
        tampered[7] = bad_routing;
        rechecksum_snapshot(&mut tampered);
        assert_eq!(
            Core1Snapshot::decode(&tampered),
            Err(Core1SnapshotError::InvalidEnvelope),
        );
    }
}

#[test]
fn split_and_restore_with_active_expansion_audio_is_bit_identical() {
    let rom = pulse_rom();
    let mid = 12_000;
    let end = 30_000;
    let configs = [
        NesConfig::new(NesConsoleProfile::FamicomRf),
        NesConfig::ntsc().with_expansion_routing(ExpansionAudioRouting::Nes001ExpAudioMod),
        NesConfig::dendy().with_expansion_routing(ExpansionAudioRouting::AdapterPassthrough),
    ];

    for config in configs {
        let mut uninterrupted = new_sys(config, &rom);
        let mut whole = Pcm::default();
        uninterrupted.nes_set_expansion_sample(6_500);
        run_audio(&mut uninterrupted, mid, &mut whole);
        uninterrupted.nes_set_expansion_sample(-3_750);
        run_audio(&mut uninterrupted, end, &mut whole);
        assert!(!whole.frames.is_empty());
        assert!(whole.frames.iter().any(|&frame| frame[0] != 0));

        let (num, den) = NesTimebase::new(config.profile.timing()).audio_48k_period();
        let first_pcm = num / den;
        for cut in [
            first_pcm - 1,
            first_pcm,
            first_pcm + 1,
            mid - 1,
            mid,
            mid + 1,
            mid + first_pcm,
        ] {
            let mut split = Pcm::default();
            let mut before = new_sys(config, &rom);
            before.nes_set_expansion_sample(6_500);
            if mid < cut {
                run_audio(&mut before, mid, &mut split);
                before.nes_set_expansion_sample(-3_750);
            }
            run_audio(&mut before, cut, &mut split);

            let bytes = before.nes_capture_core1_snapshot().unwrap().encode();
            let decoded = Core1Snapshot::decode(&bytes).unwrap();

            let mut restored = new_sys(config, &rom);
            restored.nes_restore_core1_snapshot(&decoded).unwrap();
            assert_eq!(
                restored.nes_expansion_sample(),
                before.nes_expansion_sample()
            );
            if cut <= mid {
                run_audio(&mut restored, mid, &mut split);
                restored.nes_set_expansion_sample(-3_750);
            }
            run_audio(&mut restored, end, &mut split);

            assert_eq!(split.frames, whole.frames);
            assert_eq!(
                audio_digest(split.first, &split.frames),
                audio_digest(whole.first, &whole.frames),
            );
            assert_eq!(
                restored.nes_capture_core1_snapshot().unwrap(),
                uninterrupted.nes_capture_core1_snapshot().unwrap(),
            );
        }

        // Warm reset clears held expansion stem while preserving console routing config.
        uninterrupted.nes_reset();
        assert_eq!(uninterrupted.nes_expansion_sample(), 0);
        assert_eq!(uninterrupted.nes_config(), config);
    }
}
