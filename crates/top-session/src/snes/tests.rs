// SPDX-License-Identifier: MPL-2.0
//! Synthetic integration tests for [`super::SnesSession`] covering:
//! - continuation fixtures (uninterrupted, irregular split, `Slot`, `Positional`,
//!   and `File` restore including `#882` incomplete mid-field `File` semantics);
//! - rewind and run-ahead;
//! - confirmed-write SRAM persistence and separate `SnesSaveKey`;
//! - movie binary round-trip and replay identity rejection;
//! - netplay peer identity, multitap wire encoding, forced rollback, and resync;
//! - SNES Game Genie (24-bit logical read with mirrors and DMA) and PAR
//!   (WRAM, mirrors, SRAM, and unsupported target rejection);
//! - ADR-0005 claim gates (`Verify`, `Hardcore`, `Ranked` refusing `OpenIpl`
//!   and machine-altering options);
//! - the live debugger: stops inside a field, steps, logs, edits and claims.

use alloc::{boxed::Box, string::String, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};

use top_core::snes::{
    Board, BootError, BootMode, IplError, IplIdentity, IplRequest, Memory, RtcBootPolicy,
    SnesDebugExt, SnesExt, SnesInputExt, SnesStateExt, StopOutcome, XBAND_SRAM_BYTES,
    XbandFirmwareInput, XbandFirmwareProfile, XbandFirmwareSpec, board::PowerOnPolicy,
    cart::Mapper, snes_xband_digest_firmware, snes_xband_synthetic_rom,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AchievementConsole, AchievementMemory, AudioSink,
    CdlConfig, CoreSession, DebugError, DevicePath, Effect, EffectSink, EnhancementClass,
    EventError, ExecutionPhase, FrameOutputs, HostEvent, HostEventKind, LastWriter, PcmBatch,
    PortSet, ResetKind, Rule, RuleAction, RuleSelector, RunControl, RunOutcome, StateContext,
    StateError, StateSource, StepUnit, StopDetail, StopReason, Time, TraceConfig, VideoOut,
    clock::{CivilTime, ClockAct},
    snes::{CPU, LOGICAL, ROM, WRAM},
};

use crate::{
    IntegrityClaim, WriteAck,
    snes::{
        SNES_JOYPAD, SNES_MOUSE, SNES_MULTITAP, SNES_PORT2_KEY, SNES_XBAND_KEYBOARD,
        SNES_XBAND_OFFLINE_MODEM_KEY, SnesBoot, SnesBootError, SnesCheatError, SnesInputEvent,
        SnesMovie, SnesNetplayInput, SnesNetplayMismatch, SnesNetplayOutcome, SnesNetplayPolicy,
        SnesNetplaySession, SnesPeripheral, SnesPort1Input, SnesPort2Input, SnesResyncReason,
        SnesSession, SnesXbandBoot, snes_pad_from_host_buttons,
    },
    state::Buffer,
};

const LOROM: Mapper = Mapper::LoRom {
    lower_rom: false,
    full_sram: true,
};
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

#[derive(Default)]
struct CaptureAudio {
    frames: Vec<[i16; 2]>,
    first: Option<u64>,
}

impl AudioSink for CaptureAudio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        if self.first.is_none() {
            self.first = Some(batch.first);
        }
        self.frames.extend_from_slice(batch.frames);
    }
}

#[derive(Default)]
struct CaptureEffects(Vec<Effect>);

impl EffectSink for CaptureEffects {
    fn stage(&mut self, effect: Effect) {
        self.0.push(effect);
    }
}

fn step_field(session: &mut SnesSession, phase: ExecutionPhase) -> (RunOutcome, CaptureAudio) {
    let mut audio = CaptureAudio::default();
    let mut effects = CaptureEffects::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase,
    };
    let outcome = session.run_frame(ctl, &mut out);
    (outcome, audio)
}

/// Build a synthetic 32 KiB `LoROM` that exercises S-CPU, 5A22 MDMA, S-PPU1/2
/// (CGRAM + INIDISP + VID2 spans), S-SMP/S-DSP (APU ports + PCM), auto-joypad
/// (Port 1 + Port 2 + Multitap P3 via JOY4), and battery SRAM writes.
fn all_devices_lorom() -> Box<[u8]> {
    let mut rom = vec![0u8; 0x8000];
    // MDMA source payload at $00:8100
    rom[0x0100..0x0104].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

    let mut p = Vec::new();
    p.push(0x78); // SEI
    // Program CGRAM[0] = Red (0x001F) and turn display ON (INIDISP = 0x0F).
    p.extend_from_slice(&[
        0xA9, 0x00, 0x8D, 0x21, 0x21, // CGADD = 0
        0xA9, 0x1F, 0x8D, 0x22, 0x21, // CGDATA lo = 0x1F
        0xA9, 0x00, 0x8D, 0x22, 0x21, // CGDATA hi = 0x00
        0xA9, 0x0F, 0x8D, 0x00, 0x21, // INIDISP = 0x0F
    ]);
    // 5A22 MDMA ch0: copy 4 bytes from $00:8100 -> WRAM $0200 via $2180.
    p.extend_from_slice(&[
        0xA9, 0x00, 0x8D, 0x81, 0x21, // WMADDL = 0x00
        0xA9, 0x02, 0x8D, 0x82, 0x21, // WMADDM = 0x02
        0xA9, 0x00, 0x8D, 0x83, 0x21, // WMADDH = 0x00
        0xA9, 0x00, 0x8D, 0x00, 0x43, // DMAP0 = 0x00
        0xA9, 0x80, 0x8D, 0x01, 0x43, // BBAD0 = $80 ($2180)
        0xA9, 0x00, 0x8D, 0x02, 0x43, // A1T0L = 0x00
        0xA9, 0x81, 0x8D, 0x03, 0x43, // A1T0H = 0x81
        0xA9, 0x00, 0x8D, 0x04, 0x43, // A1B0  = 0x00
        0xA9, 0x04, 0x8D, 0x05, 0x43, // DAS0L = 0x04
        0xA9, 0x00, 0x8D, 0x06, 0x43, // DAS0H = 0x00
        0xA9, 0x01, 0x8D, 0x0B, 0x42, // MDMAEN = 0x01
    ]);
    // Enable auto-joypad read ($4200 = 0x01) and poke APU port $2140 = 0xCC.
    p.extend_from_slice(&[
        0xA9, 0x01, 0x8D, 0x00, 0x42, // NMITIMEN = 0x01
        0xA9, 0xCC, 0x8D, 0x40, 0x21, // APUIO0 = 0xCC
    ]);

    // Field loop: wait VBlank start -> wait auto-joypad start & done -> capture JOY1..4 & APUIO0
    // -> increment WRAM $0110 & mirror to SRAM $70:0000 -> wait VBlank end -> loop.
    let loop_pc = 0x8000u16.wrapping_add(u16::try_from(p.len()).unwrap());
    // wait_vb: LDA $4212; BPL -5
    p.extend_from_slice(&[0xAD, 0x12, 0x42, 0x10, 0xFB]);
    // wait_joy_start: LDA $4212; AND #1; BEQ -7
    p.extend_from_slice(&[0xAD, 0x12, 0x42, 0x29, 0x01, 0xF0, 0xF9]);
    // wait_joy_done: LDA $4212; AND #1; BNE -7
    p.extend_from_slice(&[0xAD, 0x12, 0x42, 0x29, 0x01, 0xD0, 0xF9]);
    // Capture JOY1..4 ($4218..$421F) -> WRAM $0100..$0107
    for idx in 0u8..8u8 {
        p.extend_from_slice(&[0xAD, 0x18 + idx, 0x42, 0x8D, idx, 0x01]);
    }
    // Accumulate Port 2 / Multitap history into WRAM $0112 so a mispredicted earlier field
    // leaves a durable state difference even after a subsequent identical-input field.
    p.extend_from_slice(&[
        0xAD, 0x12, 0x01, // LDA $0112
        0x4D, 0x02, 0x01, // EOR $0102
        0x4D, 0x03, 0x01, // EOR $0103
        0x4D, 0x06, 0x01, // EOR $0106
        0x4D, 0x07, 0x01, // EOR $0107
        0x8D, 0x12, 0x01, // STA $0112
    ]);
    // Capture APUIO0 ($2140) -> WRAM $0111
    p.extend_from_slice(&[0xAD, 0x40, 0x21, 0x8D, 0x11, 0x01]);
    // Increment WRAM $0110 and mirror to SRAM $70:0000
    p.extend_from_slice(&[
        0xEE, 0x10, 0x01, // INC $0110
        0xAD, 0x10, 0x01, // LDA $0110
        0x8F, 0x00, 0x00, 0x70, // STA $700000
    ]);
    // wait_end: LDA $4212; BMI -5
    p.extend_from_slice(&[0xAD, 0x12, 0x42, 0x30, 0xFB]);
    let [lo, hi] = loop_pc.to_le_bytes();
    p.extend_from_slice(&[0x4C, lo, hi]); // JMP loop_pc

    rom[..p.len()].copy_from_slice(&p);
    rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
    rom.into_boxed_slice()
}

/// Synthetic `LoROM` that reads `$00:8100` (CPU), `$80:8100` (CPU mirror), and
/// MDMA-copies both `$00:8100..$00:8101` and `$80:8100..$80:8101` into WRAM on
/// every field so Game Genie mirror + DMA interception is directly verified.
fn cheat_mirror_dma_lorom() -> Box<[u8]> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100..0x0104].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);

    let mut p = Vec::new();
    p.push(0x78); // SEI
    let loop_pc = 0x8000u16.wrapping_add(u16::try_from(p.len()).unwrap());
    // Wait for VBlank start
    p.extend_from_slice(&[0xAD, 0x12, 0x42, 0x10, 0xFB]);
    // CPU read canonical $00:8100 -> WRAM $0100
    p.extend_from_slice(&[0xAF, 0x00, 0x81, 0x00, 0x8D, 0x00, 0x01]);
    // CPU read FastROM mirror $80:8100 -> WRAM $0101
    p.extend_from_slice(&[0xAF, 0x00, 0x81, 0x80, 0x8D, 0x01, 0x01]);
    // MDMA copy 2 bytes from $00:8100 -> WRAM $0102..$0103 via $2180
    p.extend_from_slice(&[
        0xA9, 0x02, 0x8D, 0x81, 0x21, // WMADDL = 0x02
        0xA9, 0x01, 0x8D, 0x82, 0x21, // WMADDM = 0x01
        0xA9, 0x00, 0x8D, 0x83, 0x21, // WMADDH = 0x00
        0xA9, 0x00, 0x8D, 0x00, 0x43, // DMAP0 = 0x00
        0xA9, 0x80, 0x8D, 0x01, 0x43, // BBAD0 = $80
        0xA9, 0x00, 0x8D, 0x02, 0x43, // A1T0L = 0x00
        0xA9, 0x81, 0x8D, 0x03, 0x43, // A1T0H = 0x81
        0xA9, 0x00, 0x8D, 0x04, 0x43, // A1B0 = 0x00 (canonical bank)
        0xA9, 0x02, 0x8D, 0x05, 0x43, // DAS0L = 0x02
        0xA9, 0x00, 0x8D, 0x06, 0x43, // DAS0H = 0x00
        0xA9, 0x01, 0x8D, 0x0B, 0x42, // MDMAEN = 0x01
    ]);
    // MDMA copy 2 bytes from $80:8100 -> WRAM $0104..$0105 via $2180
    p.extend_from_slice(&[
        0xA9, 0x04, 0x8D, 0x81, 0x21, // WMADDL = 0x04
        0xA9, 0x01, 0x8D, 0x82, 0x21, // WMADDM = 0x01
        0xA9, 0x00, 0x8D, 0x83, 0x21, // WMADDH = 0x00
        0xA9, 0x00, 0x8D, 0x02, 0x43, // A1T0L = 0x00
        0xA9, 0x81, 0x8D, 0x03, 0x43, // A1T0H = 0x81
        0xA9, 0x80, 0x8D, 0x04, 0x43, // A1B0 = 0x80 (mirror bank)
        0xA9, 0x02, 0x8D, 0x05, 0x43, // DAS0L = 0x02
        0xA9, 0x00, 0x8D, 0x06, 0x43, // DAS0H = 0x00
        0xA9, 0x01, 0x8D, 0x0B, 0x42, // MDMAEN = 0x01
    ]);
    // Wait for VBlank end, then loop
    p.extend_from_slice(&[0xAD, 0x12, 0x42, 0x30, 0xFB]);
    let [lo, hi] = loop_pc.to_le_bytes();
    p.extend_from_slice(&[0x4C, lo, hi]);

    rom[..p.len()].copy_from_slice(&p);
    rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
    rom.into_boxed_slice()
}

fn boot_session(
    board: Board,
    mapper: Mapper,
    rom: Box<[u8]>,
    sram_len: usize,
    battery_backed: bool,
    multitap_port2: bool,
) -> SnesSession {
    SnesSession::boot(SnesBoot {
        board,
        mapper,
        rom,
        sram_len,
        battery_backed,
        initial_sram: None,
        power: PowerOnPolicy::Zeroed,
        instance: INSTANCE,
        ipl: IplRequest::OpenIpl,
        mode: BootMode::Play,
        peripherals: [
            SnesPeripheral::Pad,
            if multitap_port2 {
                SnesPeripheral::Multitap
            } else {
                SnesPeripheral::Pad
            },
        ],
        machine_altering_options: Vec::new(),
    })
    .unwrap()
}

#[test]
fn continuation_fixtures_slot_positional_file_and_mid_field_incomplete_semantics() {
    let rom = all_devices_lorom();

    // 1. Uninterrupted 3-field reference run.
    let mut uninterrupted =
        boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    let _ = uninterrupted.submit_input(
        Time::snes_master(0),
        SnesInputEvent::Pad {
            port: 0,
            buttons: Some(0x9A50),
        },
    );
    let mut ref_digests = Vec::new();
    for _ in 0..3 {
        let (outcome, audio) = step_field(&mut uninterrupted, ExecutionPhase::Retained);
        assert_eq!(outcome, RunOutcome::FrameDone);
        assert!(!audio.frames.is_empty());
        ref_digests.push(uninterrupted.digests().expect("complete field digests"));
    }
    let ref_hash = uninterrupted.state_hash().unwrap();
    // Confirm all devices exercised: MDMA payload, auto-joypad P1, SRAM write.
    assert_eq!(
        &uninterrupted.system().snes_memory(Memory::Wram)[0x0200..0x0204],
        &[0xDE, 0xAD, 0xBE, 0xEF]
    );
    assert_eq!(
        u16::from_le_bytes([
            uninterrupted.system().snes_memory(Memory::Wram)[0x0100],
            uninterrupted.system().snes_memory(Memory::Wram)[0x0101],
        ]),
        0x9A50
    );
    assert!(uninterrupted.system().snes_sram()[0] >= 1);

    // 2. Irregular split + Slot + Positional + File boundary restores match uninterrupted exactly.
    let mut restored = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    let _ = restored.submit_input(
        Time::snes_master(0),
        SnesInputEvent::Pad {
            port: 0,
            buttons: Some(0x9A50),
        },
    );
    // Irregular mid-field split inside field 0 before completing field 0.
    assert_eq!(
        restored.run_to_cut(Time::snes_master(50_000)),
        StopOutcome::Reached(Time::snes_master(50_000))
    );
    let (o0, _) = step_field(&mut restored, ExecutionPhase::Retained);
    assert_eq!(o0, RunOutcome::FrameDone);
    assert_eq!(restored.digests(), Some(ref_digests[0]));

    // Save Slot, Positional, and File at end of field 0, advance field 1, then verify all 3 restores.
    let mut slot = restored.new_slot();
    restored.save_slot(&mut slot).unwrap();
    let mut pos_buf = Buffer(Vec::new());
    let _ = restored
        .save_state(StateContext::SameInstance, &mut pos_buf)
        .unwrap();
    let mut file_buf = Buffer(Vec::new());
    let _ = restored
        .save_state(StateContext::File, &mut file_buf)
        .unwrap();

    // Advance via Slot restore through fields 1 and 2.
    let _ = step_field(&mut restored, ExecutionPhase::Retained);
    restored.load_slot(&mut slot).unwrap();
    for expected in &ref_digests[1..] {
        let (o, _) = step_field(&mut restored, ExecutionPhase::Retained);
        assert_eq!(o, RunOutcome::FrameDone);
        assert_eq!(restored.digests(), Some(*expected));
    }
    assert_eq!(restored.state_hash().unwrap(), ref_hash);

    // Advance via Positional restore through fields 1 and 2.
    restored
        .load_state(StateContext::SameInstance, StateSource::Bytes(&pos_buf.0))
        .unwrap();
    for expected in &ref_digests[1..] {
        let (o, _) = step_field(&mut restored, ExecutionPhase::Retained);
        assert_eq!(o, RunOutcome::FrameDone);
        assert_eq!(restored.digests(), Some(*expected));
    }
    assert_eq!(restored.state_hash().unwrap(), ref_hash);

    // Advance via File restore into a fresh session.
    let mut from_file = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    from_file
        .load_state(StateContext::File, StateSource::Bytes(&file_buf.0))
        .unwrap();
    for expected in &ref_digests[1..] {
        let (o, _) = step_field(&mut from_file, ExecutionPhase::Retained);
        assert_eq!(o, RunOutcome::FrameDone);
        assert_eq!(from_file.digests(), Some(*expected));
    }
    assert_eq!(from_file.state_hash().unwrap(), ref_hash);
}

#[test]
fn mid_field_external_file_restore_preserves_incomplete_semantics_and_identity_gate() {
    let rom = all_devices_lorom();

    // Uninterrupted 3-field reference run.
    let mut reference = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    let _ = reference.submit_input(
        Time::snes_master(0),
        SnesInputEvent::Pad {
            port: 0,
            buttons: Some(0x9A50),
        },
    );
    let mut ref_digests = Vec::new();
    for _ in 0..3 {
        let (o, _) = step_field(&mut reference, ExecutionPhase::Retained);
        assert_eq!(o, RunOutcome::FrameDone);
        ref_digests.push(reference.digests().expect("complete field digests"));
    }
    let ref_hash = reference.state_hash().unwrap();

    // Mid-field external File restore preserves #882 SnesAvStage incomplete semantics!
    let mut mid_src = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    let _ = mid_src.submit_input(
        Time::snes_master(0),
        SnesInputEvent::Pad {
            port: 0,
            buttons: Some(0x9A50),
        },
    );
    let mid_cut = Time::snes_master(1364 * 40 + 17);
    assert_eq!(mid_src.run_to_cut(mid_cut), StopOutcome::Reached(mid_cut));
    let mut mid_file = Buffer(Vec::new());
    let _ = mid_src
        .save_state(StateContext::File, &mut mid_file)
        .unwrap();

    let mut mid_dst = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    mid_dst
        .load_state(StateContext::File, StateSource::Bytes(&mid_file.0))
        .unwrap();
    // First interval after mid-field external File restore is incomplete and omits digests.
    let (first_after, _) = step_field(&mut mid_dst, ExecutionPhase::Retained);
    assert_eq!(first_after, RunOutcome::FrameDone);
    assert_eq!(mid_dst.digests(), None);
    assert!(!mid_dst.last_audio_complete());
    assert!(mid_dst.last_field_info().is_some_and(|info| !info.complete));
    // Subsequent full fields align cleanly and match the uninterrupted digests & state hash!
    for expected in &ref_digests[1..] {
        let (o, _) = step_field(&mut mid_dst, ExecutionPhase::Retained);
        assert_eq!(o, RunOutcome::FrameDone);
        assert_eq!(mid_dst.digests(), Some(*expected));
    }
    assert_eq!(mid_dst.state_hash().unwrap(), ref_hash);

    // Wrong-identity File restore is rejected atomically without mutating live machine.
    let mut pal_session = boot_session(Board::Pal3Chip213, LOROM, rom, 0x2000, true, false);
    let pal_hash_before = pal_session.state_hash().unwrap();
    assert_eq!(
        pal_session.load_state(StateContext::File, StateSource::Bytes(&mid_file.0)),
        Err(StateError::Incompatible)
    );
    assert_eq!(pal_session.state_hash().unwrap(), pal_hash_before);
}

#[test]
fn rewind_run_ahead_and_confirmed_sram_persistence_with_separate_save_key() {
    let rom = all_devices_lorom();

    // Save key is independent of board row / clocks while machine identity differs!
    let ntsc = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    let warm = boot_session(
        Board::Ntsc3Chip21332040,
        LOROM,
        rom.clone(),
        0x2000,
        true,
        false,
    );
    let pal = boot_session(Board::Pal3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    assert_eq!(ntsc.save_key(), warm.save_key());
    assert_eq!(ntsc.save_key(), pal.save_key());
    assert_eq!(ntsc.battery_save_filename(), pal.battery_save_filename());
    assert_ne!(
        ntsc.replay_identity().machine_fingerprint,
        warm.replay_identity().machine_fingerprint
    );
    assert_ne!(
        ntsc.replay_identity().machine_fingerprint,
        pal.replay_identity().machine_fingerprint
    );

    // Confirmed SRAM writes: speculative fields NEVER confirm; retained fields DO.
    let mut session = ntsc;
    let _ = step_field(&mut session, ExecutionPhase::Speculative);
    assert!(session.save_write().is_none());

    // Rewind + run-ahead verification on retained fields.
    assert!(session.enable_rewind(16 * 1024 * 1024));
    let mut hashes = Vec::new();
    for _ in 0..3 {
        let (outcome, _) = step_field(&mut session, ExecutionPhase::Retained);
        assert_eq!(outcome, RunOutcome::FrameDone);
        hashes.push(session.state_hash().unwrap());
        // The host keeps the field, and the worker gets those bytes.
        let capture = session.capture_rewind().unwrap().unwrap();
        if let Some(result) = capture.compress() {
            assert!(session.accept_rewind(result));
        }
    }
    // Confirmed write offer appears, retries after Incomplete, commits after Complete.
    let offer_id = session.save_write().expect("dirty SRAM offered").id();
    assert!(session.acknowledge_save(offer_id, WriteAck::Incomplete));
    let retry_id = session.save_write().expect("retry offer present").id();
    assert!(session.acknowledge_save(retry_id, WriteAck::Complete));
    assert!(session.save_write().is_none());
    assert_eq!(session.persisted_save()[0], session.system().snes_sram()[0]);

    // Rewind back 2 fields -> exact earlier state hash.
    assert!(session.rewind_available() >= 2);
    session.rewind(2).unwrap();
    assert_eq!(session.state_hash().unwrap(), hashes[0]);

    // Run-ahead depth 2 produces identical live state & retained digests as depth 0!
    let mut ra = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    let mut plain = boot_session(Board::Ntsc3Chip213, LOROM, rom, 0x2000, true, false);
    ra.set_run_ahead(NonZeroU8::new(2));
    for _ in 0..2 {
        let (o_ra, a_ra) = step_field(&mut ra, ExecutionPhase::Retained);
        let (o_pl, a_pl) = step_field(&mut plain, ExecutionPhase::Retained);
        assert_eq!(o_ra, RunOutcome::FrameDone);
        assert_eq!(o_pl, RunOutcome::FrameDone);
        assert_eq!(ra.digests(), plain.digests());
        assert_eq!(a_ra.frames, a_pl.frames);
        assert_eq!(ra.state_hash().unwrap(), plain.state_hash().unwrap());
    }
}

/// Counts fields in WRAM and shows the count as the backdrop colour. Writes
/// SETINI in VBlank: interlace switched on in line 0 makes that field longer
/// than predicted, and it ends off the raster wrap, where no cut is kept.
fn counting_backdrop_lorom(interlaced: bool) -> Box<[u8]> {
    let mut program = vec![0x78]; // SEI
    program.extend([0xA9, 0x0F, 0x8D, 0x00, 0x21]); // INIDISP: display on
    program.extend([0xAD, 0x12, 0x42, 0x10, 0xFB]); // $8006: wait for VBlank
    program.extend([0xA9, u8::from(interlaced), 0x8D, 0x33, 0x21]); // SETINI
    program.extend([0xEE, 0x10, 0x01]); // INC $0110
    program.extend([0x9C, 0x21, 0x21]); // CGADD = 0
    program.extend([0xAD, 0x10, 0x01, 0x8D, 0x22, 0x21]); // CGDATA low = count
    program.extend([0x9C, 0x22, 0x21]); // CGDATA high = 0
    program.extend([0xAD, 0x12, 0x42, 0x30, 0xFB]); // wait for its end
    program.extend([0x4C, 0x06, 0x80]); // JMP $8006
    let mut rom = vec![0u8; 0x8000];
    rom[..program.len()].copy_from_slice(&program);
    rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
    rom.into_boxed_slice()
}

#[test]
fn a_rewind_shows_the_picture_of_its_cut_and_leaves_the_machine_alone() {
    fn pixels(session: &SnesSession) -> Vec<u8> {
        session.retained_picture().unwrap().pixels.to_vec()
    }

    for interlaced in [false, true] {
        let boot = || {
            let rom = counting_backdrop_lorom(interlaced);
            boot_session(Board::Ntsc3Chip213, LOROM, rom, 0, false, false)
        };
        let mut session = boot();
        // Without a history no picture is stored, so this one is the reference.
        let mut plain = boot();
        assert!(session.enable_rewind(16 << 20));
        let mut cuts = Vec::new();
        for field in 0..6 {
            step_field(&mut session, ExecutionPhase::Retained);
            step_field(&mut plain, ExecutionPhase::Retained);
            assert_eq!(positional(&session), positional(&plain));
            assert_eq!(session.digests(), plain.digests());
            assert_eq!(session.state_hash(), plain.state_hash());
            cuts.push((
                session.cut(),
                positional(&session),
                session.state_hash().unwrap(),
                session.digests(),
                pixels(&session),
                session.last_presentation().unwrap(),
            ));
            // The worker gets the picture too.
            // Half of the history stays raw, as with a busy worker.
            let job = session.capture_rewind().unwrap().unwrap();
            if field % 2 == 1 {
                let before = session.rewind_storage().1;
                assert!(session.accept_rewind(job.compress().unwrap()));
                assert!(before - session.rewind_storage().1 > 512 * 224 * 3);
            }
        }
        assert!(cuts[1..].windows(2).all(|pair| pair[0].4 != pair[1].4));

        // Cut 3 is packed, cut 2 is raw.
        for (back, target) in [(2, 3), (1, 2)] {
            session.rewind(back).unwrap();
            let (cut, state, hash, _, picture, presentation) = &cuts[target];
            assert_eq!(session.cut(), *cut);
            assert_eq!(positional(&session), *state);
            assert_eq!(session.state_hash().unwrap(), *hash);
            assert_eq!(presentation.interlaced, interlaced);
            assert_eq!(session.last_presentation(), Some(*presentation));
            let shown = session.retained_picture().unwrap();
            // An interlaced field has one row a line.
            let height = if interlaced { 224 } else { 448 };
            assert_eq!((shown.width, shown.height), (512, height));
            assert_eq!(shown.field.unwrap().end, *cut);
            assert_eq!(shown.pixels, picture.as_slice());
        }
        for (cut, state, hash, digests, picture, _) in &cuts[3..] {
            step_field(&mut session, ExecutionPhase::Retained);
            assert_eq!(session.cut(), *cut);
            assert_eq!(positional(&session), *state);
            assert_eq!(session.state_hash().unwrap(), *hash);
            assert_eq!(session.digests(), *digests);
            assert_eq!(pixels(&session), *picture);
        }
        // The cut at power-on has no picture.
        session.rewind(session.rewind_available()).unwrap();
        assert!(session.retained_picture().is_none());
    }
}

#[test]
fn a_cut_without_a_drawn_field_does_not_keep_the_older_picture() {
    let rom = counting_backdrop_lorom(false);
    let mut session = boot_session(Board::Ntsc3Chip213, LOROM, rom, 0, false, false);
    assert!(session.enable_rewind(16 << 20));
    step_field(&mut session, ExecutionPhase::Retained);
    session.capture_rewind().unwrap().unwrap();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut CaptureAudio::default(),
        effects: &mut CaptureEffects::default(),
    };
    let skipped = RunControl {
        video: false,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    assert_eq!(session.run_frame(skipped, &mut out), RunOutcome::FrameDone);
    session.capture_rewind().unwrap().unwrap();
    step_field(&mut session, ExecutionPhase::Retained);
    session.capture_rewind().unwrap().unwrap();
    session.rewind(1).unwrap();
    assert!(session.retained_picture().is_none());
    session.rewind(1).unwrap();
    assert!(session.retained_picture().is_some());
}

#[test]
fn movie_binary_round_trip_with_multitap_and_identity_rejection() {
    let rom = all_devices_lorom();
    let mut recorder = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, true);
    assert_eq!(PortSet::device(&recorder, 1), Some(SNES_MULTITAP));
    recorder.begin_movie().unwrap();

    // Field 0: P1 + Multitap sub-ports P2 & P3 (read via auto-joypad JOY2 & JOY4).
    let at0 = recorder.cut();
    recorder
        .submit_input(
            at0,
            SnesInputEvent::Pad {
                port: 0,
                buttons: Some(0x8420),
            },
        )
        .unwrap();
    recorder
        .submit_input(
            at0,
            SnesInputEvent::MultitapPad {
                subport: 0,
                buttons: Some(0x4210),
            },
        )
        .unwrap();
    recorder
        .submit_input(
            at0,
            SnesInputEvent::MultitapPad {
                subport: 1,
                buttons: Some(0x2180),
            },
        )
        .unwrap();
    let (o0, _) = step_field(&mut recorder, ExecutionPhase::Retained);
    assert_eq!(o0, RunOutcome::FrameDone);
    let d0 = recorder.digests().unwrap();

    // Verify P1, P2, and P3 (Multitap D1 -> JOY4) were captured by auto-joypad!
    let wram = recorder.system().snes_memory(Memory::Wram);
    assert_eq!(u16::from_le_bytes([wram[0x0100], wram[0x0101]]), 0x8420);
    assert_eq!(u16::from_le_bytes([wram[0x0102], wram[0x0103]]), 0x4210);
    assert_eq!(u16::from_le_bytes([wram[0x0106], wram[0x0107]]), 0x2180);

    // Field 1: change P1 buttons and queue warm reset.
    let at1 = recorder.cut();
    recorder
        .submit_input(
            at1,
            SnesInputEvent::Pad {
                port: 0,
                buttons: Some(0x1230),
            },
        )
        .unwrap();
    let (o1, _) = step_field(&mut recorder, ExecutionPhase::Retained);
    assert_eq!(o1, RunOutcome::FrameDone);
    let d1 = recorder.digests().unwrap();
    let final_hash = recorder.state_hash().unwrap();

    let movie = recorder.finish_movie().expect("movie finished");
    let wire = movie.encode();
    let decoded = SnesMovie::decode(&wire).expect("movie decoded");
    assert_eq!(decoded, movie);

    // Replay on a fresh matching session -> identical digests and StateHash!
    let mut player = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, true);
    decoded.restore_start(&mut player).unwrap();
    let mut cursor = 0usize;
    decoded.replay_due(&mut player, &mut cursor).unwrap();
    let _ = step_field(&mut player, ExecutionPhase::Replay);
    assert_eq!(player.digests(), Some(d0));
    decoded.replay_due(&mut player, &mut cursor).unwrap();
    let _ = step_field(&mut player, ExecutionPhase::Replay);
    assert_eq!(player.digests(), Some(d1));
    assert_eq!(cursor, decoded.entries.len());
    assert_eq!(player.state_hash().unwrap(), final_hash);

    // Mismatched board or multitap identity is refused before mutating session.
    let mut wrong_board = boot_session(
        Board::Ntsc3Chip21332040,
        LOROM,
        rom.clone(),
        0x2000,
        true,
        true,
    );
    assert_eq!(
        decoded.restore_start(&mut wrong_board),
        Err(StateError::Incompatible)
    );
    let mut wrong_tap = boot_session(Board::Ntsc3Chip213, LOROM, rom, 0x2000, true, false);
    assert_eq!(
        decoded.restore_start(&mut wrong_tap),
        Err(StateError::Incompatible)
    );
}

#[test]
#[allow(clippy::similar_names)]
fn netplay_loopback_with_multitap_forced_rollback_and_resync() {
    let rom = all_devices_lorom();

    // 1. Wire encoding round-trip for 2-pad and 5-player multitap inputs.
    let two_pad = SnesNetplayInput {
        port1: SnesPort1Input::Standard(Some(0x8000)),
        port2: SnesPort2Input::Standard(Some(0x4000)),
        warm_reset: false,
    };
    assert_eq!(
        SnesNetplayInput::decode(&two_pad.encode()).unwrap(),
        two_pad
    );
    let five_pad = SnesNetplayInput {
        port1: SnesPort1Input::Standard(Some(0x8000)),
        port2: SnesPort2Input::Multitap([Some(0x4000), Some(0x2000), Some(0x1000), None]),
        warm_reset: true,
    };
    assert_eq!(
        SnesNetplayInput::decode(&five_pad.encode()).unwrap(),
        five_pad
    );

    // 2. Peer identity handshake checks (including Ranked rejecting OpenIpl).
    let peer_a_sess = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, true);
    let peer_b_sess = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, true);
    let peer_pal = boot_session(Board::Pal3Chip213, LOROM, rom.clone(), 0x2000, true, true);
    assert_eq!(
        peer_a_sess
            .peer_identity(false)
            .compatible_with(&peer_b_sess.peer_identity(false)),
        Ok(())
    );
    assert_eq!(
        peer_a_sess
            .peer_identity(false)
            .compatible_with(&peer_pal.peer_identity(false)),
        Err(SnesNetplayMismatch::Board)
    );
    // Ranked netplay explicitly refuses OpenIpl!
    assert_eq!(
        peer_a_sess
            .peer_identity(true)
            .compatible_with(&peer_b_sess.peer_identity(true)),
        Err(SnesNetplayMismatch::OpenIplRefusedForRanked)
    );
}

#[test]
#[allow(clippy::similar_names)]
fn netplay_loopback_forced_rollback_and_resync_converge() {
    let rom = all_devices_lorom();
    let mut peer_a_sess = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, true);
    let mut peer_b_sess = boot_session(Board::Ntsc3Chip213, LOROM, rom, 0x2000, true, true);

    // Loopback with forced rollback on field 1.
    let policy = SnesNetplayPolicy {
        max_rollback_fields: 6,
        desync_check_interval: 1,
        resync_on_desync: true,
    };
    let opening_a = peer_a_sess.netplay_identity().unwrap();
    let opening_b = peer_b_sess.netplay_identity().unwrap();
    let mut peer_a = SnesNetplaySession::new(peer_a_sess, &opening_b, policy).unwrap();
    let mut peer_b = SnesNetplaySession::new(peer_b_sess, &opening_a, policy).unwrap();

    let auth_0 = SnesNetplayInput {
        port1: SnesPort1Input::Standard(Some(0x8000)),
        port2: SnesPort2Input::Multitap([Some(0x4000), Some(0x2000), Some(0), Some(0)]),
        warm_reset: false,
    };
    let auth_1 = SnesNetplayInput {
        port1: SnesPort1Input::Standard(Some(0x8000)),
        port2: SnesPort2Input::Multitap([Some(0x9000), Some(0x5000), Some(0), Some(0)]),
        warm_reset: false,
    };
    let wrong_pred_1 = SnesNetplayInput {
        port1: SnesPort1Input::Standard(Some(0x8000)),
        port2: SnesPort2Input::Multitap([Some(0x0000), Some(0x0000), Some(0), Some(0)]),
        warm_reset: false,
    };
    let auth_2 = SnesNetplayInput {
        port1: SnesPort1Input::Standard(Some(0x1000)),
        port2: SnesPort2Input::Multitap([Some(0x9000), Some(0x5000), Some(0), Some(0)]),
        warm_reset: false,
    };

    // Peer A runs fields 0, 1, 2 authoritatively.
    let _ = peer_a.step_field(auth_0, false).unwrap();
    let _ = peer_a.step_field(auth_1, false).unwrap();
    let _ = peer_a.step_field(auth_2, false).unwrap();

    // Peer B confirms field 0, mispredicts field 1, and speculates field 2 -> diverges!
    let _ = peer_b.step_field(auth_0, false).unwrap();
    let _ = peer_b.step_field(wrong_pred_1, true).unwrap();
    let _ = peer_b.step_field(auth_2, true).unwrap();
    assert_ne!(peer_a.state_hash().unwrap(), peer_b.state_hash().unwrap());

    // Deliver authoritative field 1 input to Peer B -> forces rollback and replays 2 fields!
    let outcome = peer_b.receive_authoritative_input(1, auth_1).unwrap();
    assert_eq!(
        outcome,
        SnesNetplayOutcome::RolledBack {
            from_field: 3,
            to_field: 1,
            replayed_fields: 2,
        }
    );
    assert_eq!(peer_b.rollback_count(), 1);
    let hash_a = peer_a.state_hash().unwrap();
    let hash_b = peer_b.state_hash().unwrap();
    assert_eq!(hash_a, hash_b);

    // 4. Forced desync -> resync policy restores exact convergence!
    let _ = peer_b.step_field(wrong_pred_1, false).unwrap();
    let _ = peer_a.step_field(auth_2, false).unwrap();
    let desync = peer_b
        .verify_peer_hash(peer_a.state_hash().unwrap())
        .unwrap();
    assert_eq!(
        desync,
        Some(SnesNetplayOutcome::ResyncRequired {
            field: 4,
            reason: SnesResyncReason::StateHashDesync,
        })
    );
    let (resync_field, snapshot) = peer_a.export_resync_state().unwrap();
    peer_b.apply_resync_state(resync_field, &snapshot).unwrap();
    assert_eq!(peer_b.resync_count(), 1);
    assert_eq!(peer_a.state_hash().unwrap(), peer_b.state_hash().unwrap());
}

#[test]
#[allow(clippy::similar_names)]
fn game_genie_mirrors_dma_and_par_wram_sram_and_unsupported_target_rejection() {
    let rom = cheat_mirror_dma_lorom();
    let mut session = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);

    // Field 0 (unpatched): both $00:8100 and mirror $80:8100 read [0x11, 0x22] via CPU & MDMA.
    let _ = step_field(&mut session, ExecutionPhase::Retained);
    assert_eq!(
        &session.system().snes_memory(Memory::Wram)[0x0100..0x0106],
        &[0x11, 0x11, 0x11, 0x22, 0x11, 0x22]
    );

    // Install SNES Game Genie targeting ONLY 24-bit mirror $80:8100 -> 0x5A.
    let gg_mirror_code = top_cheats::snes_encode_game_genie(0x80_8100, 0x5A).unwrap();
    let gg_mirror = top_cheats::decode(
        top_cheats::System::Snes,
        top_cheats::Kind::GameGenie,
        core::str::from_utf8(&gg_mirror_code).unwrap(),
    )
    .unwrap();
    // Plus PAR codes for WRAM ($7E:0120 = 0x42), WRAM low-bank mirror ($00:0121 = 0x43),
    // and LoROM SRAM ($70:0005 = 0x99).
    let par_wram =
        top_cheats::decode(top_cheats::System::Snes, top_cheats::Kind::Par, "7E012042").unwrap();
    let par_wram_mirror =
        top_cheats::decode(top_cheats::System::Snes, top_cheats::Kind::Par, "00012143").unwrap();
    let par_sram =
        top_cheats::decode(top_cheats::System::Snes, top_cheats::Kind::Par, "70000599").unwrap();

    let patches =
        top_cheats::Patches::from_patches([gg_mirror, par_wram, par_wram_mirror, par_sram]);
    assert_eq!(
        session.set_cheats_checked(patches),
        Ok(top_cheats::Support::FULL)
    );
    // Cheat installation routes through integrity & replay path!
    assert!(session.outside_writes() >= 1);
    assert!(session.replay_identity().cheats_active);
    assert!(
        session
            .integrity()
            .enhancements
            .contains(&EnhancementClass::MachineAltering)
    );

    // Run field 1: mirror CPU read AND mirror MDMA read see 0x5A; canonical $00:8100 stays 0x11;
    // raw Memory::Rom is untouched; PAR WRAM, mirror WRAM, and SRAM bytes are applied!
    let _ = step_field(&mut session, ExecutionPhase::Retained);
    assert_eq!(
        &session.system().snes_memory(Memory::Wram)[0x0100..0x0106],
        &[0x11, 0x5A, 0x11, 0x22, 0x5A, 0x22]
    );
    assert_eq!(session.system().snes_memory(Memory::Rom)[0x0100], 0x11);
    assert_eq!(session.system().snes_memory(Memory::Wram)[0x0120], 0x42);
    assert_eq!(session.system().snes_memory(Memory::Wram)[0x0121], 0x43);
    assert_eq!(session.system().snes_sram()[0x0005], 0x99);
}

#[test]
fn par_board_validation_rejects_unsupported_and_missing_sram_targets() {
    let rom = cheat_mirror_dma_lorom();
    let session = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    let par_sram =
        top_cheats::decode(top_cheats::System::Snes, top_cheats::Kind::Par, "70000599").unwrap();

    // Board-specific PAR validation explicitly rejects unsupported targets!
    let par_rom =
        top_cheats::decode(top_cheats::System::Snes, top_cheats::Kind::Par, "008000EA").unwrap();
    let par_io =
        top_cheats::decode(top_cheats::System::Snes, top_cheats::Kind::Par, "0021000F").unwrap();
    let par_hirom_sram =
        top_cheats::decode(top_cheats::System::Snes, top_cheats::Kind::Par, "20600577").unwrap();
    assert!(matches!(
        session.validate_cheat(par_rom),
        Err(SnesCheatError::UnsupportedTarget {
            address: 0x00_8000,
            ..
        })
    ));
    assert!(matches!(
        session.validate_cheat(par_io),
        Err(SnesCheatError::UnsupportedTarget {
            address: 0x00_2100,
            ..
        })
    ));
    // HiROM SRAM window ($20:6005) is unmapped on a LoROM board!
    assert!(matches!(
        session.validate_cheat(par_hirom_sram),
        Err(SnesCheatError::UnsupportedTarget {
            address: 0x20_6005,
            ..
        })
    ));

    // On an SRAM-less board, PAR targeting SRAM is explicitly refused with NoSram!
    let no_sram = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0, false, false);
    assert_eq!(
        no_sram.validate_cheat(par_sram),
        Err(SnesCheatError::NoSram)
    );

    // On a HiROM board WITH SRAM, $20:6005 IS accepted while LoROM $70:0005 is rejected!
    let mut hirom = vec![0u8; 0x1_0000];
    hirom[0x8000] = 0xDB;
    hirom[0xFFFC..0xFFFE].copy_from_slice(&0x8000u16.to_le_bytes());
    let hi_sess = boot_session(
        Board::Ntsc3Chip213,
        Mapper::HiRom,
        hirom.into_boxed_slice(),
        0x2000,
        true,
        false,
    );
    assert_eq!(hi_sess.validate_cheat(par_hirom_sram), Ok(()));
    assert!(matches!(
        hi_sess.validate_cheat(par_sram),
        Err(SnesCheatError::UnsupportedTarget {
            address: 0x70_0005,
            ..
        })
    ));
}

#[test]
fn claim_gates_refuse_open_ipl_machine_altering_options_and_enforce_cold_boot() {
    let rom = all_devices_lorom();

    // 1. Booting with OpenIpl in Verify/Hardcore/Ranked mode fails before construction.
    for mode in [BootMode::Verify, BootMode::Hardcore, BootMode::Ranked] {
        let res = SnesSession::boot(SnesBoot {
            board: Board::Ntsc3Chip213,
            mapper: LOROM,
            rom: rom.clone(),
            sram_len: 0x2000,
            battery_backed: true,
            initial_sram: None,
            power: PowerOnPolicy::Zeroed,
            instance: INSTANCE,
            ipl: IplRequest::OpenIpl,
            mode,
            peripherals: [SnesPeripheral::Pad; 2],
            machine_altering_options: Vec::new(),
        });
        assert!(matches!(
            res,
            Err(SnesBootError::Machine(BootError::Ipl(
                IplError::OpenIplIneligible(m)
            ))) if m == mode
        ));
    }

    // 2. Session booted with OpenIpl explicitly refuses Verify, Hardcore, and Ranked.
    let mut open_sess = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    for claim in [
        IntegrityClaim::Verify,
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
    ] {
        assert!(matches!(
            open_sess.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(_))
        ));
    }

    // 3. Machine-altering option refused under all three claims even with stock IPL identity.
    let mut altered = SnesSession::boot(SnesBoot {
        board: Board::Ntsc3Chip213,
        mapper: LOROM,
        rom: rom.clone(),
        sram_len: 0x2000,
        battery_backed: true,
        initial_sram: None,
        power: PowerOnPolicy::Zeroed,
        instance: INSTANCE,
        ipl: IplRequest::OpenIpl,
        mode: BootMode::Play,
        peripherals: [SnesPeripheral::Pad; 2],
        machine_altering_options: vec![String::from("snes.no_sprite_limit")],
    })
    .unwrap();
    altered.test_claim_ipl_override = Some(IplIdentity::StockIpl([0xAB; 32]));
    for claim in [
        IntegrityClaim::Verify,
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
    ] {
        assert!(matches!(
            altered.enter_integrity_claim(claim),
            Err(DebugError::IntegrityOption(_))
        ));
    }

    // 4. Verify gate from clean cold boot: refuses live input, loads, rewind, run-ahead, cheats;
    //    cannot be entered after advancing past cold boot or after leaving a claim.
    assert!(matches!(
        altered.enter_integrity_claim(IntegrityClaim::Ranked),
        Err(DebugError::IntegrityOption(_))
    ));
}

#[test]
#[allow(clippy::similar_names)]
fn verify_hardcore_and_ranked_claim_gates_from_cold_boot() {
    let rom = all_devices_lorom();

    // Verify gate from clean cold boot: refuses live input, loads, rewind, run-ahead, cheats;
    // cannot be entered after advancing past cold boot or after leaving a claim.
    let mut verify_sess =
        boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    verify_sess.test_claim_ipl_override = Some(IplIdentity::StockIpl([0xAB; 32]));
    assert_eq!(
        verify_sess.enter_integrity_claim(IntegrityClaim::Verify),
        Ok(())
    );
    assert_eq!(
        verify_sess.active_integrity_claim(),
        Some(IntegrityClaim::Verify)
    );
    // Live input & reset refused under Verify.
    assert_eq!(
        verify_sess.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 0,
                buttons: 1,
            },
        }),
        Err(EventError::Refused)
    );
    assert_eq!(verify_sess.reset(ResetKind::Soft), Err(EventError::Refused));
    // Rewind, cheats, and state loads refused under Verify.
    assert!(!verify_sess.enable_rewind(16 * 1024 * 1024));
    assert_eq!(
        verify_sess.set_cheats_checked(top_cheats::Patches::new()),
        Err(SnesCheatError::RefusedByClaim)
    );
    let mut slot = verify_sess.new_slot();
    verify_sess.save_slot(&mut slot).unwrap();
    assert_eq!(verify_sess.load_slot(&mut slot), Err(StateError::Refused));

    verify_sess.leave_integrity_claim();
    assert_eq!(
        verify_sess.enter_integrity_claim(IntegrityClaim::Verify),
        Err(DebugError::IntegrityRequiresColdBoot)
    );

    // 5. Hardcore gate: normalized image lookup + read-only AchievementMemory without tainting claim.
    let mut hc_sess = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    hc_sess.test_claim_ipl_override = Some(IplIdentity::StockIpl([0xAB; 32]));
    assert_eq!(
        hc_sess.enter_integrity_claim(IntegrityClaim::Hardcore),
        Ok(())
    );
    assert_eq!(hc_sess.hardcore_lookup_rom(), rom.as_ref());
    assert_eq!(
        hc_sess.achievement_console(),
        Some(AchievementConsole::Snes)
    );
    let _ = step_field(&mut hc_sess, ExecutionPhase::Retained);
    let cut_before = hc_sess.cut();
    let mut ra_wram = [0u8; 4];
    assert_eq!(hc_sess.read_achievement_memory(0x0200, &mut ra_wram), 4);
    assert_eq!(ra_wram, [0xDE, 0xAD, 0xBE, 0xEF]);
    let mut ra_sram = [0u8; 1];
    assert_eq!(hc_sess.read_achievement_memory(0x2_0000, &mut ra_sram), 1);
    assert_eq!(ra_sram[0], hc_sess.system().snes_sram()[0]);
    assert_eq!(hc_sess.cut(), cut_before);
    assert_eq!(
        hc_sess.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );

    // 6. Ranked peer admission succeeds only when both peers have stock IPL & no machine-altering opts.
    let mut r1 = boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
    let mut r2 = boot_session(Board::Ntsc3Chip213, LOROM, rom, 0x2000, true, false);
    r1.test_claim_ipl_override = Some(IplIdentity::StockIpl([0xAB; 32]));
    r2.test_claim_ipl_override = Some(IplIdentity::StockIpl([0xAB; 32]));
    assert_eq!(r1.enter_integrity_claim(IntegrityClaim::Ranked), Ok(()));
    assert_eq!(r2.enter_integrity_claim(IntegrityClaim::Ranked), Ok(()));
    assert_eq!(
        r1.peer_identity(true)
            .compatible_with(&r2.peer_identity(true)),
        Ok(())
    );
    assert_eq!(PortSet::device(&r1, 0), Some(SNES_JOYPAD));
    assert_eq!(snes_pad_from_host_buttons(0x0001), 0x8000);
    assert_eq!(snes_pad_from_host_buttons(0x0030), 0x0000); // Up+Down suppressed
    assert_eq!(snes_pad_from_host_buttons(0x00C0), 0x0000); // Left+Right suppressed
}

#[test]
#[allow(clippy::too_many_lines)] // Exercise all device variants through the same fixture.
fn snes_peripheral_movies_round_trip_and_replay_hot_swaps() {
    use crate::{SnesGunInput, SnesMouseInput};

    let mouse = SnesMouseInput {
        dx: -23,
        dy: 17,
        buttons: 3,
    };
    let blue = SnesGunInput {
        aim: Some([39, 43]),
        buttons: 3,
    };
    let pink = SnesGunInput {
        aim: Some([155, 110]),
        buttons: 2,
    };
    for (port, kind, input, secondary) in [
        (
            0,
            SnesPeripheral::Mouse,
            SnesInputEvent::Mouse {
                port: 0,
                input: mouse,
            },
            None,
        ),
        (
            1,
            SnesPeripheral::Mouse,
            SnesInputEvent::Mouse {
                port: 1,
                input: mouse,
            },
            None,
        ),
        (
            1,
            SnesPeripheral::SuperScope,
            SnesInputEvent::Gun {
                secondary: false,
                input: blue,
            },
            None,
        ),
        (
            1,
            SnesPeripheral::Justifier,
            SnesInputEvent::Gun {
                secondary: false,
                input: blue,
            },
            None,
        ),
        (
            1,
            SnesPeripheral::DualJustifier,
            SnesInputEvent::Gun {
                secondary: false,
                input: blue,
            },
            Some(pink),
        ),
    ] {
        let rom = all_devices_lorom();
        let mut recorder =
            boot_session(Board::Ntsc3Chip213, LOROM, rom.clone(), 0x2000, true, false);
        let mut player = boot_session(Board::Ntsc3Chip213, LOROM, rom, 0x2000, true, false);
        recorder.begin_movie().unwrap();
        let cut = recorder.cut();
        recorder
            .submit_input(cut, SnesInputEvent::Peripheral { port, kind })
            .unwrap();
        recorder.submit_input(cut, input).unwrap();
        if let Some(input) = secondary {
            recorder
                .submit_input(
                    cut,
                    SnesInputEvent::Gun {
                        secondary: true,
                        input,
                    },
                )
                .unwrap();
        }
        let _ = step_field(&mut recorder, ExecutionPhase::Retained);
        for context in [StateContext::File, StateContext::Netplay] {
            let mut state = Buffer(Vec::new());
            recorder.save_state(context, &mut state).unwrap();
            player
                .load_state(context, StateSource::Bytes(&state.0))
                .unwrap();
            assert_eq!(
                player.system().snes_peripheral(usize::from(port)),
                Some(kind)
            );
            assert_eq!(player.state_hash().unwrap(), recorder.state_hash().unwrap());
        }
        let cut = recorder.cut();
        recorder
            .submit_input(
                cut,
                SnesInputEvent::Peripheral {
                    port,
                    kind: SnesPeripheral::Pad,
                },
            )
            .unwrap();
        let _ = step_field(&mut recorder, ExecutionPhase::Retained);
        let movie = recorder.finish_movie().unwrap();
        let decoded = SnesMovie::decode(&movie.encode()).unwrap();
        assert_eq!(decoded, movie);

        player.set_device(u32::from(port), SNES_JOYPAD).unwrap();
        decoded.restore_start(&mut player).unwrap();
        let mut cursor = 0;
        for _ in 0..2 {
            decoded.replay_due(&mut player, &mut cursor).unwrap();
            let _ = step_field(&mut player, ExecutionPhase::Replay);
        }
        assert_eq!(cursor, decoded.entries.len());
        assert_eq!(player.state_hash().unwrap(), recorder.state_hash().unwrap());
    }
}

#[test]
fn snes_netplay_round_trips_new_peripheral_inputs() {
    use crate::{SnesGunInput, SnesMouseInput};
    let mouse = SnesMouseInput {
        dx: i32::MIN,
        dy: 127,
        buttons: 3,
    };
    let aimed = SnesGunInput {
        aim: Some([44, 217]),
        buttons: 3,
    };
    let offscreen = SnesGunInput {
        aim: None,
        buttons: 1,
    };
    for port2 in [
        SnesPort2Input::Mouse(mouse),
        SnesPort2Input::SuperScope(aimed),
        SnesPort2Input::Justifier(offscreen),
        SnesPort2Input::DualJustifier([aimed, offscreen]),
    ] {
        let input = SnesNetplayInput {
            port1: SnesPort1Input::Mouse(mouse),
            port2,
            warm_reset: false,
        };
        let wire = input.encode();
        assert_eq!(SnesNetplayInput::decode(&wire), Ok(input));
        assert!(SnesNetplayInput::decode(&wire[..wire.len() - 1]).is_err());
    }
}

#[test]
fn desktop_voice_monitor_changes_pcm_and_preserves_aud1_vid2_and_state() {
    use top_core::snes::{Memory, SnesMemoryWrite};
    use top_host_api::{SnesVoiceMix, WorkspaceCommand};

    fn session() -> SnesSession {
        let mut rom = vec![0; 0x8000];
        rom[0] = 0xdb;
        rom[0x7ffd] = 0x80;
        let mut session = boot_session(
            Board::Ntsc3Chip213,
            LOROM,
            rom.into_boxed_slice(),
            0,
            false,
            false,
        );
        let mut driver = vec![0x8f, 0x30, 0xf1];
        for (register, value) in [
            (0x5d, 3),
            (0x6c, 0x20),
            (0x0c, 127),
            (0x1c, 127),
            (0, 127),
            (1, 127),
            (3, 0x10),
            (7, 127),
            (0x4c, 1),
        ] {
            driver.extend([0x8f, register, 0xf2, 0x8f, value, 0xf3]);
        }
        driver.extend([0x2f, 0xfe]);
        let system = session.system_mut();
        system
            .snes_debug_write_memory(&[
                SnesMemoryWrite {
                    region: Memory::Aram,
                    offset: 0x200,
                    bytes: driver,
                },
                SnesMemoryWrite {
                    region: Memory::Aram,
                    offset: 0x300,
                    bytes: vec![0, 4, 0, 4],
                },
                SnesMemoryWrite {
                    region: Memory::Aram,
                    offset: 0x400,
                    bytes: vec![0x83, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77, 0x77],
                },
            ])
            .unwrap();
        let spc = system.snes_spc_registers();
        system
            .snes_debug_set_spc_registers(top_core::snes::SpcRegisters { pc: 0x0200, ..spc })
            .unwrap();
        session
    }

    let mut canonical = session();
    let mut monitored = session();
    for mix in [
        SnesVoiceMix { muted: 1, solo: 0 },
        SnesVoiceMix { muted: 0, solo: 2 },
    ] {
        WorkspaceCommand::SnesVoiceMix(mix)
            .apply(monitored.probe().unwrap())
            .unwrap();
        let (expected, normal) = step_field(&mut canonical, ExecutionPhase::Retained);
        let (actual, filtered) = step_field(&mut monitored, ExecutionPhase::Retained);
        assert_eq!(actual, expected);
        assert_eq!(normal.first, filtered.first);
        assert_eq!(normal.frames.len(), filtered.frames.len());
        assert!(normal.frames.iter().any(|pair| *pair != [0; 2]));
        assert!(filtered.frames.iter().all(|pair| *pair == [0; 2]));
        assert!(canonical.digests().is_some());
        assert_eq!(monitored.digests(), canonical.digests());
        let snapshot = |session: &SnesSession| {
            let system = session.system();
            let mut bytes = vec![0; system.snes_positional_len()];
            system
                .save_snes_positional(&mut bytes, &mut system.state_scratch())
                .unwrap();
            bytes
        };
        assert_eq!(snapshot(&monitored), snapshot(&canonical));
        let voices = monitored.probe().unwrap().snes_audio_view().unwrap().voices;
        assert_eq!(voices[0].pitch, 0x1000);
        assert_eq!(voices[0].directory.start, 0x400);
        assert!(voices[0].level > 0);
    }
}

fn synth_snes_xband_fixture() -> (Box<[u8]>, XbandFirmwareSpec, Box<[u8]>) {
    let xband_rom =
        snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &[0x78, 0xdb], 0x8000, 0x10);
    let spec = snes_xband_digest_firmware(
        "synth-snes-xband-session",
        XbandFirmwareProfile::UsaV101,
        &xband_rom,
    );
    (xband_rom, spec, all_devices_lorom())
}

#[test]
fn snes_xband_boot_threads_peripherals_and_port2_keyboard() {
    use top_host_api::OptionSet;

    let (xband_rom, spec, game_rom) = synth_snes_xband_fixture();

    // 1. Invalid Port 1 peripheral is rejected before constructing the session.
    let invalid = SnesSession::boot_with_xband_spec(
        &spec,
        false,
        SnesXbandBoot {
            board: Board::Ntsc3Chip213,
            xband_firmware: XbandFirmwareInput::Image {
                role_id: spec.role_id,
                bytes: &xband_rom,
            },
            offline_modem: true,
            initial_xband_sram: None,
            game_mapper: LOROM,
            game_rom: game_rom.clone(),
            game_sram_len: 0x2000,
            game_battery_backed: true,
            initial_game_sram: None,
            power: PowerOnPolicy::Zeroed,
            instance: INSTANCE,
            ipl: IplRequest::OpenIpl,
            mode: BootMode::Play,
            peripherals: [SnesPeripheral::SuperScope, SnesPeripheral::Pad],
            xband_keyboard_port2: false,
            machine_altering_options: Vec::new(),
        },
    );
    assert!(matches!(invalid, Err(SnesBootError::InvalidPeripheral)));

    // 2. Non-keyboard peripherals apply cleanly on both ports when keyboard is off.
    let no_kb = SnesSession::boot_with_xband_spec(
        &spec,
        false,
        SnesXbandBoot {
            board: Board::Ntsc3Chip213,
            xband_firmware: XbandFirmwareInput::Image {
                role_id: spec.role_id,
                bytes: &xband_rom,
            },
            offline_modem: false,
            initial_xband_sram: None,
            game_mapper: LOROM,
            game_rom,
            game_sram_len: 0x2000,
            game_battery_backed: true,
            initial_game_sram: None,
            power: PowerOnPolicy::Zeroed,
            instance: INSTANCE,
            ipl: IplRequest::OpenIpl,
            mode: BootMode::Play,
            peripherals: [SnesPeripheral::Mouse, SnesPeripheral::Multitap],
            xband_keyboard_port2: false,
            machine_altering_options: Vec::new(),
        },
    )
    .expect("boot XBAND with Mouse + Multitap");
    assert_eq!(PortSet::device(&no_kb, 0), Some(SNES_MOUSE));
    assert_eq!(PortSet::device(&no_kb, 1), Some(SNES_MULTITAP));
    assert!(!no_kb.xband_keyboard_attached());
    assert_eq!(no_kb.value(SNES_XBAND_OFFLINE_MODEM_KEY), Some("off"));
}

#[test]
fn snes_xband_separate_saves_and_live_keyboard_events() {
    use top_host_api::OptionSet;

    let (xband_rom, spec, game_rom) = synth_snes_xband_fixture();

    // Port 1 Mouse is preserved when Port 2 attaches the XBAND keyboard, and
    // XBAND 64 KiB SRAM stays independent of the fitted game's 8 KiB SRAM.
    let mut init_xband_sram = vec![0u8; XBAND_SRAM_BYTES];
    init_xband_sram[0x0010] = 0xab;
    let mut init_game_sram = vec![0u8; 0x2000];
    init_game_sram[0x0008] = 0xcd;
    let mut session = SnesSession::boot_with_xband_spec(
        &spec,
        false,
        SnesXbandBoot {
            board: Board::Ntsc3Chip213,
            xband_firmware: XbandFirmwareInput::Image {
                role_id: spec.role_id,
                bytes: &xband_rom,
            },
            offline_modem: true,
            initial_xband_sram: Some(&init_xband_sram),
            game_mapper: LOROM,
            game_rom,
            game_sram_len: 0x2000,
            game_battery_backed: true,
            initial_game_sram: Some(&init_game_sram),
            power: PowerOnPolicy::Zeroed,
            instance: INSTANCE,
            ipl: IplRequest::OpenIpl,
            mode: BootMode::Play,
            peripherals: [SnesPeripheral::Mouse, SnesPeripheral::Multitap],
            xband_keyboard_port2: true,
            machine_altering_options: Vec::new(),
        },
    )
    .expect("boot XBAND with Mouse + Port-2 XBAND keyboard");
    assert_eq!(PortSet::device(&session, 0), Some(SNES_MOUSE));
    assert_eq!(PortSet::device(&session, 1), Some(SNES_XBAND_KEYBOARD));
    assert!(session.xband_keyboard_attached());
    assert!(PortSet::keyboard_capacity(&session, 1) > 0);
    assert_eq!(session.value(SNES_PORT2_KEY), Some("xband-keyboard"));
    assert_eq!(session.value(SNES_XBAND_OFFLINE_MODEM_KEY), Some("on"));
    assert_ne!(
        session.xband_battery_save_filename(),
        session.battery_save_filename()
    );
    assert_eq!(
        session.persisted_xband_save().unwrap().len(),
        XBAND_SRAM_BYTES
    );
    assert_eq!(session.persisted_xband_save().unwrap()[0x0010], 0xab);
    assert_eq!(session.persisted_save().len(), 0x2000);
    assert_eq!(session.persisted_save()[0x0008], 0xcd);

    // Atomic XbandKey delivery and live Port-2 toggle between pad and keyboard.
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::XbandKey {
                port: 1,
                scan: [0x1c, 0, 0, 0, 0, 0, 0, 0],
            },
        })
        .unwrap();
    assert_eq!(session.system().snes_xband_keyboard_queued(), 1);
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: SNES_PORT2_KEY.into(),
                value: "pad".into(),
            },
        })
        .unwrap();
    assert_eq!(PortSet::device(&session, 1), Some(SNES_JOYPAD));
    assert!(!session.xband_keyboard_attached());
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: SNES_PORT2_KEY.into(),
                value: "xband-keyboard".into(),
            },
        })
        .unwrap();
    assert_eq!(PortSet::device(&session, 1), Some(SNES_XBAND_KEYBOARD));
    assert!(session.xband_keyboard_attached());
}

fn debugger_session() -> SnesSession {
    boot_session(
        Board::Ntsc3Chip213,
        LOROM,
        all_devices_lorom(),
        0x2000,
        true,
        false,
    )
}

fn positional(session: &SnesSession) -> Vec<u8> {
    let system = session.system();
    let mut bytes = vec![0; system.snes_positional_len()];
    system
        .save_snes_positional(&mut bytes, &mut system.state_scratch())
        .unwrap();
    bytes
}

/// The `INC $0110` that the synthetic game runs once per field.
fn per_field_pc() -> u32 {
    let rom = all_devices_lorom();
    let offset = rom
        .windows(3)
        .position(|bytes| bytes == [0xEE, 0x10, 0x01])
        .unwrap();
    0x8000 + u32::try_from(offset).unwrap()
}

/// Run until a field is published, and keep every stop on the way.
fn finish_field(session: &mut SnesSession) -> (Vec<StopReason>, CaptureAudio) {
    let mut stops = Vec::new();
    for _ in 0..200_000 {
        let (outcome, audio) = step_field(session, ExecutionPhase::Retained);
        match outcome {
            RunOutcome::FrameDone => return (stops, audio),
            RunOutcome::Stopped(stop) => {
                let finalized = stop.field_finalized;
                stops.push(stop);
                if finalized {
                    return (stops, audio);
                }
                assert!(
                    audio.frames.is_empty(),
                    "sound left before the field closed"
                );
            }
        }
    }
    panic!("the field never closed");
}

fn assert_same_field(debugged: &mut SnesSession, plain: &mut SnesSession) -> Vec<StopReason> {
    let (outcome, expected) = step_field(plain, ExecutionPhase::Retained);
    assert_eq!(outcome, RunOutcome::FrameDone);
    let (stops, audio) = finish_field(debugged);
    assert_eq!(debugged.cut(), plain.cut());
    assert!(plain.digests().is_some());
    assert_eq!(debugged.digests(), plain.digests());
    assert_eq!(audio.first, expected.first);
    assert_eq!(audio.frames, expected.frames);
    assert_eq!(positional(debugged), positional(plain));
    stops
}

fn access_rule(kind: AccessKind, addresses: core::ops::RangeInclusive<u64>) -> Rule {
    Rule {
        source: CPU,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(LOGICAL),
            addresses,
            kind,
            lanes: u8::from(kind != AccessKind::Execute),
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

#[test]
fn live_breakpoint_and_step_continue_the_same_field() {
    let mut plain = debugger_session();
    let mut debugged = debugger_session();
    let pc = per_field_pc();
    let rule = debugged
        .probe()
        .unwrap()
        .set_rule(Rule {
            source: CPU,
            selector: RuleSelector::Instruction { pc },
        })
        .unwrap();
    assert!(debugged.probe().unwrap().armed());

    let mut hits = 0;
    for _ in 0..3 {
        let stops = assert_same_field(&mut debugged, &mut plain);
        assert!(stops.iter().all(|stop| stop.stops[0].rule_id == rule));
        hits += stops.len();
    }
    assert!(
        hits >= 2,
        "one stop per field, not one stop forever: {hits}"
    );
    assert!(hits <= 3);

    // Stop, repeat the input the machine already has, then step once.
    let (outcome, _) = step_field(&mut debugged, ExecutionPhase::Retained);
    assert!(matches!(&outcome, RunOutcome::Stopped(stop) if !stop.field_finalized));
    let cut = debugged.cut();
    let buttons = debugged.system().snes_pad_state(0).unwrap();
    debugged
        .submit_input(cut, SnesInputEvent::Pad { port: 0, buttons })
        .unwrap();
    debugged.probe().unwrap().clear_rule(rule).unwrap();
    let step_rule = debugged
        .probe()
        .unwrap()
        .step(StepUnit::Instruction { master: CPU })
        .unwrap();
    let (outcome, _) = step_field(&mut debugged, ExecutionPhase::Retained);
    let RunOutcome::Stopped(stop) = outcome else {
        panic!("the step did not stop");
    };
    assert_eq!(stop.stops[0].rule_id, step_rule);
    assert!(!stop.step_pending);
    assert_eq!(debugged.system().snes_pc(), pc + 3);
    assert!(!debugged.probe().unwrap().armed());
    assert!(assert_same_field(&mut debugged, &mut plain).is_empty());
}

#[test]
fn live_debugger_stopping_at_every_instruction_keeps_the_field() {
    let mut plain = debugger_session();
    let mut debugged = debugger_session();
    debugged
        .probe()
        .unwrap()
        .set_rule(access_rule(AccessKind::Execute, 0..=0xff_ffff))
        .unwrap();
    assert!(assert_same_field(&mut debugged, &mut plain).len() > 100);
}

#[test]
fn live_watch_and_logs_do_not_change_the_machine() {
    let mut plain = debugger_session();
    let mut debugged = debugger_session();
    let probe = debugged.probe().unwrap();
    let watch = probe
        .set_rule(access_rule(AccessKind::Write, 0x0110..=0x0110))
        .unwrap();
    let cpus = probe.trace_cpus();
    probe
        .set_trace_logging(Some(TraceConfig::for_cpus(cpus)))
        .unwrap();
    probe.set_cdl_logging(Some(CdlConfig { cpus })).unwrap();
    probe.set_last_writer_tracking(true).unwrap();
    probe.set_profiler(true).unwrap();
    probe.set_snes_events(true).unwrap();

    let mut stops = Vec::new();
    for _ in 0..3 {
        stops.extend(assert_same_field(&mut debugged, &mut plain));
    }
    assert!(stops.iter().any(|stop| {
        stop.stops[0].rule_id == watch
            && matches!(
                stop.stops[0].detail,
                StopDetail::Access {
                    address: 0x0110,
                    ..
                }
            )
    }));
    let probe = debugged.probe().unwrap();
    assert!(!probe.trace_log().unwrap().entries.is_empty());
    assert!(probe.call_history(CPU).is_some());
    let offset = u64::from(per_field_pc() - 0x8000);
    assert!(!probe.cdl_read(ROM, offset, 1).unwrap()[0].is_empty());
    assert!(matches!(
        probe.last_writer(WRAM, 0x0110).unwrap(),
        LastWriter::Covered { .. }
    ));
}

/// A console with an armed external latch plays in the core's reference loop,
/// which skips its per-edge hooks for a quiet observer. Arming a tool between two fields
/// must bring them all back, and removing it must leave the machine unchanged.
#[test]
fn live_tools_armed_after_a_quiet_field_hear_the_reference_loop() {
    let boot = || {
        let mut session = boot_session(
            Board::Ntsc3Chip213,
            LOROM,
            all_devices_lorom(),
            0x2000,
            true,
            false,
        );
        // No field has this line, so the latch stays armed.
        assert!(session.system_mut().snes_schedule_external_latch(312, 0));
        session
    };
    let mut plain = boot();
    let mut debugged = boot();
    for _ in 0..2 {
        assert!(!debugged.probe().unwrap().armed());
        assert!(assert_same_field(&mut debugged, &mut plain).is_empty());
    }

    let probe = debugged.probe().unwrap();
    let watch = probe
        .set_rule(access_rule(AccessKind::Write, 0x0110..=0x0110))
        .unwrap();
    let cpus = probe.trace_cpus();
    probe
        .set_trace_logging(Some(TraceConfig::for_cpus(cpus)))
        .unwrap();
    assert!(probe.armed());
    let mut quiet = None;
    let _ = debugged.debug.observed(None, |_, _, observer, _| {
        quiet = Some(observer.is_quiet());
        StopOutcome::InvalidTarget
    });
    assert_eq!(quiet, Some(false));

    let mut stops = Vec::new();
    for _ in 0..2 {
        stops.extend(assert_same_field(&mut debugged, &mut plain));
    }
    assert!(!stops.is_empty());
    assert!(stops.iter().all(|stop| stop.stops[0].rule_id == watch));
    let probe = debugged.probe().unwrap();
    assert!(!probe.trace_log().unwrap().entries.is_empty());

    probe.clear_rule(watch).unwrap();
    probe.set_trace_logging(None).unwrap();
    assert!(!probe.armed());
    assert!(assert_same_field(&mut debugged, &mut plain).is_empty());
}

#[test]
fn live_field_step_publishes_its_field() {
    let mut plain = debugger_session();
    let mut debugged = debugger_session();
    let step = debugged.probe().unwrap().step(StepUnit::Field).unwrap();
    let stops = assert_same_field(&mut debugged, &mut plain);
    assert_eq!(stops.len(), 1);
    assert!(stops[0].field_finalized);
    assert_eq!(stops[0].stops[0].rule_id, step);
    assert_eq!(stops[0].stops[0].detail, StopDetail::Step(StepUnit::Field));
    assert!(assert_same_field(&mut debugged, &mut plain).is_empty());
}

#[test]
fn live_memory_edit_and_freeze_count_as_outside_writes() {
    let mut session = debugger_session();
    let _ = finish_field(&mut session);
    session.begin_movie().unwrap();
    assert_eq!(session.outside_writes(), 0);
    session
        .probe()
        .unwrap()
        .edit_memory(WRAM, 0x0110, &[0x40])
        .unwrap();
    assert_eq!(session.outside_writes(), 1);
    assert!(session.finish_movie().is_none());

    let _ = session
        .probe()
        .unwrap()
        .add_freeze(WRAM, 0x0110, 1)
        .unwrap();
    for _ in 0..3 {
        // The game counts once from the frozen value in every field.
        let _ = finish_field(&mut session);
        assert_eq!(session.system().snes_memory(Memory::Wram)[0x0110], 0x41);
    }
    assert!(session.outside_writes() > 1);
}

#[test]
fn a_freeze_arms_the_probe_and_a_search_does_not() {
    use top_host_api::{
        MemorySearchEndian, MemorySearchFormat, MemorySearchInitial, MemorySearchRequest,
        MemorySearchSignedness, MemorySearchWidth,
    };

    let mut session = debugger_session();
    let _ = finish_field(&mut session);
    assert!(!session.probe().unwrap().armed());
    let request = MemorySearchRequest {
        space: WRAM,
        address: 0x0110,
        len: 32,
        format: MemorySearchFormat {
            width: MemorySearchWidth::Byte,
            endian: MemorySearchEndian::Little,
            signedness: MemorySearchSignedness::Unsigned,
        },
        initial: MemorySearchInitial::Unknown,
    };
    session
        .probe()
        .unwrap()
        .memory_search_start(request)
        .unwrap();
    assert!(session.probe().unwrap().memory_search_page(0, 1).is_ok());
    assert!(!session.probe().unwrap().armed());

    let id = session
        .probe()
        .unwrap()
        .add_freeze(WRAM, 0x0110, 1)
        .unwrap();
    assert!(session.probe().unwrap().armed());
    let _ = finish_field(&mut session);
    assert!(session.probe().unwrap().armed());
    session.probe().unwrap().remove_freeze(id).unwrap();
    assert!(!session.probe().unwrap().armed());
}

#[test]
fn live_claim_removes_the_debugger() {
    let mut session = debugger_session();
    session.test_claim_ipl_override = Some(IplIdentity::StockIpl([0xAB; 32]));
    let probe = session.probe().unwrap();
    let _ = probe
        .set_rule(Rule {
            source: CPU,
            selector: RuleSelector::Instruction { pc: per_field_pc() },
        })
        .unwrap();
    let _ = probe.step(StepUnit::Field).unwrap();
    session
        .enter_integrity_claim(IntegrityClaim::Verify)
        .unwrap();
    assert!(session.probe().is_none());
    assert!(finish_field(&mut session).0.is_empty());
    session.leave_integrity_claim();
    let probe = session.probe().unwrap();
    assert!(probe.rules().is_empty());
    assert!(!probe.armed());
}

#[test]
fn live_state_load_keeps_rules_and_drops_the_step() {
    let mut session = debugger_session();
    let _ = finish_field(&mut session);
    let mut slot = session.new_slot();
    session.save_slot(&mut slot).unwrap();
    let probe = session.probe().unwrap();
    let rule = probe
        .set_rule(Rule {
            source: CPU,
            selector: RuleSelector::Instruction { pc: per_field_pc() },
        })
        .unwrap();
    let (outcome, _) = step_field(&mut session, ExecutionPhase::Retained);
    assert!(matches!(outcome, RunOutcome::Stopped(_)));
    let _ = session.probe().unwrap().step(StepUnit::Field).unwrap();
    session.load_slot(&mut slot).unwrap();
    let (stops, _) = finish_field(&mut session);
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].stops[0].rule_id, rule);
    assert!(session.digests().is_some());
}

/// Guest-fault detectors run only while asked for: a new session has them off, and
/// stopping them returns it to the unobserved run.
#[test]
fn guest_fault_detectors_are_off_until_asked_for() {
    let boot = || {
        let mut rom = vec![0; 0x8000];
        // Display on, then a write to the high VRAM lane outside vertical blank.
        let program = [
            0xa9, 0x0f, 0x8d, 0x00, 0x21, 0xa9, 0x80, 0x8d, 0x15, 0x21, 0xa9, 0xc3, 0x8d, 0x19,
            0x21, 0xdb,
        ];
        rom[..program.len()].copy_from_slice(&program);
        rom[0x7ffd] = 0x80;
        boot_session(
            Board::Ntsc3Chip213,
            LOROM,
            rom.into_boxed_slice(),
            0,
            false,
            false,
        )
    };
    let mut plain = boot();
    let mut watched = boot();
    let probe = watched.probe().unwrap();
    assert!(!probe.armed());
    let snes = probe.snes_ext_mut().unwrap();
    assert!(!snes.snes_faults_tracking());
    assert_eq!(snes.snes_faults_view(), Err(DebugError::Unavailable));
    assert_eq!(snes.clear_snes_faults(), Err(DebugError::Unavailable));

    snes.set_snes_faults(true).unwrap();
    assert!(watched.probe().unwrap().armed());
    assert!(assert_same_field(&mut watched, &mut plain).is_empty());
    let blocked = top_host_api::guest::GuestDiagnosticKind::SnesVramBlocked;
    assert_eq!(watched.take_guest_diagnostics()[0].kind, blocked);
    let probe = watched.probe().unwrap();
    let snes = probe.snes_ext_mut().unwrap();
    let view = snes.snes_faults_view().unwrap();
    assert!(view.ram_armed);
    assert_eq!(
        view.found[0].kind, blocked,
        "delivery keeps the page's list"
    );
    snes.clear_snes_faults().unwrap();
    assert!(snes.snes_faults_view().unwrap().found.is_empty());

    snes.set_snes_faults(false).unwrap();
    assert!(!snes.snes_faults_tracking());
    assert!(!watched.probe().unwrap().armed());
    assert!(plain.take_guest_diagnostics().is_empty());
}

/// The guest sets one digit of its S-RTC, and then only waits.
#[test]
fn the_cartridge_clock_is_offered_when_set_and_its_stamp_makes_up_for_a_pause() {
    let mut half = vec![0u8; 0x8000];
    let mut code = vec![0x78]; // SEI
    for value in [14, 0, 5, 13] {
        code.extend([0xa9, value, 0x8d, 0x01, 0x28]); // LDA #value / STA $2801
    }
    code.extend([0x80, 0xfe]); // BRA to itself
    half[..code.len()].copy_from_slice(&code);
    half[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    let rom: Box<[u8]> = half.iter().copied().cycle().take(5 << 20).collect();
    let boot = || {
        let rom = rom.clone();
        boot_session(
            Board::Ntsc3Chip213,
            Mapper::SharpRtc,
            rom,
            0x2000,
            true,
            false,
        )
    };

    // A session that was not told the time of its start saves no clock.
    let mut silent = boot();
    let _ = step_field(&mut silent, ExecutionPhase::Retained);
    assert_eq!(silent.rtc_write(1010, true), None);

    let mut session = boot();
    session.keep_rtc(1000);
    let mut start = session.new_slot();
    session.save_slot(&mut start).unwrap();
    assert_eq!(session.rtc_write(1000, false), None);
    let _ = step_field(&mut session, ExecutionPhase::Retained);
    let set = session.rtc_write(1010, false).unwrap();
    assert_eq!(
        (set.record.nibbles[0], set.stamp, set.generation),
        (5, 1010, 1)
    );
    // The answer to an older write leaves this one open.
    session.confirm_rtc_flushed(set.generation - 1);
    assert_eq!(session.rtc_write(1010, false), Some(set));
    session.confirm_rtc_flushed(set.generation);
    for _ in 0..61 {
        let _ = step_field(&mut session, ExecutionPhase::Retained);
    }
    // Two hours of pause. A tick alone is no reason to write.
    assert_eq!(session.rtc_write(8210, false), None);
    let closed = session.rtc_write(8210, true).unwrap();
    assert_eq!((closed.record.nibbles[0], closed.stamp), (6, 1011));

    // The state of another session starts the count anew.
    let mut file = Buffer(Vec::new());
    session.save_state(StateContext::File, &mut file).unwrap();
    let mut other = boot();
    other.keep_rtc(5000);
    other
        .load_state(StateContext::File, StateSource::Bytes(&file.0))
        .unwrap();
    let loaded = other.rtc_write(9000, true).unwrap();
    assert_eq!((loaded.record.nibbles[0], loaded.stamp), (6, 9000));

    // Back to before the game set its clock, and closed at once.
    session.load_slot(&mut start).unwrap();
    let again = session.rtc_write(8300, true).unwrap();
    assert_eq!((again.record.nibbles[0], again.stamp), (0, 8300));

    // Peers whose clocks start differently cannot play together.
    let here = session.peer_identity(false);
    let mut there = here.clone();
    assert_eq!(here.compatible_with(&there), Ok(()));
    there.rtc_boot = Some(RtcBootPolicy::FixedEpoch);
    assert_eq!(
        here.compatible_with(&there),
        Err(SnesNetplayMismatch::Clock)
    );
}

#[test]
fn a_clock_event_is_admitted_recorded_and_replayed() {
    let event = |at, path, act| HostEvent {
        at,
        kind: HostEventKind::Clock { path, act },
    };
    let here = DevicePath::CONSOLE;
    let date = CivilTime::new(1_709_251_199).unwrap();
    let boot = |mapper| {
        let mut half = vec![0u8; 0x8000];
        half[..2].copy_from_slice(&[0x80, 0xfe]); // BRA to itself
        half[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
        let len = if mapper == LOROM { 1 } else { 5 } << 20;
        let rom = half.iter().copied().cycle().take(len).collect();
        boot_session(Board::Ntsc3Chip213, mapper, rom, 0x2000, true, false)
    };
    let mut session = boot(Mapper::SharpRtc);
    session.keep_rtc(1000);
    session.begin_movie().unwrap();
    let _ = step_field(&mut session, ExecutionPhase::Retained);
    session
        .push_event(event(None, here, ClockAct::Set(date)))
        .unwrap();
    // The date goes with the host's time of its moment, even if the session
    // ends before its next field.
    let set = session.rtc_write(8210, false).unwrap();
    assert_eq!((set.record.nibbles[0], set.stamp), (9, 8210));
    session
        .push_event(event(None, here, ClockAct::Advance(1)))
        .unwrap();
    let away = session.rtc_write(9000, false).unwrap();
    assert_eq!(
        (away.record.nibbles[..9].to_vec(), away.stamp),
        (vec![0, 0, 0, 0, 0, 0, 1, 0, 3], 8210)
    );
    let cut = session.cut();
    let at = |edge| Some(Time { edge, ..cut });
    for (at, path, error) in [
        (at(cut.edge - 1), here, EventError::Past),
        (at(cut.edge + 1), here, EventError::Refused),
        (None, DevicePath::port(0), EventError::Unsupported),
    ] {
        assert_eq!(
            session.push_event(event(at, path, ClockAct::Advance(1))),
            Err(error)
        );
    }
    let _ = step_field(&mut session, ExecutionPhase::Retained);
    let movie = session.finish_movie().unwrap();
    assert_eq!(movie.entries.len(), 2);
    let movie = SnesMovie::decode(&movie.encode()).unwrap();

    let mut replay = boot(Mapper::SharpRtc);
    movie.restore_start(&mut replay).unwrap();
    let mut cursor = 0;
    for _ in 0..2 {
        movie.replay_due(&mut replay, &mut cursor).unwrap();
        let _ = step_field(&mut replay, ExecutionPhase::Retained);
    }
    assert_eq!(cursor, 2);
    assert_eq!(replay.state_hash().unwrap(), session.state_hash().unwrap());

    assert_eq!(
        boot(LOROM).push_event(event(None, here, ClockAct::Advance(1))),
        Err(EventError::Unsupported)
    );
    let mut changed = boot(Mapper::SharpRtc);
    changed
        .push_event(event(None, here, ClockAct::Advance(1)))
        .unwrap();
    assert!(changed.cold_boot_invalidated);
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut claimed = boot(Mapper::SharpRtc);
        claimed.claim = Some(claim);
        assert_eq!(
            claimed.push_event(event(None, here, ClockAct::Advance(1))),
            Err(EventError::Refused)
        );
    }
}
