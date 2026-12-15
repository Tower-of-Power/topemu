// SPDX-License-Identifier: MPL-2.0
//! M4-2 (C2) bus-contention / IRQ-latency telemetry tests for stand-alone
//! MD. Self-authored synthetic 68000/Z80 programs only.
use super::{fixture, *};
use crate::{DebugSession, M68K};
use top_host_api::{
    BusContentionTotals, BusIrqView, CoreSession, DebugError, ExecutionPhase, IrqSource, Probe,
    RunControl, RunOutcome, WaitCategory,
};

fn new_session(rom: &[u8], id: u64) -> DebugSession {
    DebugSession::new(fixture::machine(Board::EARLY_NTSC, rom, id))
}

fn new_sink() -> Sink {
    Sink {
        first: 0,
        frames: Vec::new(),
    }
}

fn run_frame(session: &mut DebugSession, audio: &mut Sink) -> RunOutcome {
    session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut Effects,
        },
    )
}

fn run_two_frames(session: &mut DebugSession) {
    let mut audio = new_sink();
    assert_eq!(run_frame(session, &mut audio), RunOutcome::FrameDone);
    assert_eq!(run_frame(session, &mut audio), RunOutcome::FrameDone);
}

fn set_vector(rom: &mut [u8], level: u32, handler: u32) {
    let offset = ((24 + level) * 4) as usize;
    rom[offset..offset + 4].copy_from_slice(&handler.to_be_bytes());
}

fn place_rte(rom: &mut Vec<u8>, at: usize) {
    if rom.len() < at + 2 {
        rom.resize(at + 2, 0);
    }
    rom[at..at + 2].copy_from_slice(&[0x4e, 0x73]);
}

const HANDLER: u32 = 0x800;

fn sr_write(rom: &mut Vec<u8>, value: u16) {
    fixture::emit(rom, &[0x46fc, value]); // MOVE.W #imm,SR
}

fn idle_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::emit(&mut rom, &[0x60fe]);
    rom
}

fn vint_rom(sr: u16) -> Vec<u8> {
    let mut rom = fixture::header();
    set_vector(&mut rom, 6, HANDLER);
    sr_write(&mut rom, sr);
    fixture::write(&mut rom, 0xc0_0004, 0x8164, true); // reg1: display+DMA+IE1 VINT
    fixture::emit(&mut rom, &[0x60fe]);
    place_rte(&mut rom, HANDLER as usize);
    rom
}

fn hint_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    set_vector(&mut rom, 4, HANDLER);
    sr_write(&mut rom, 0x2000);
    fixture::write(&mut rom, 0xc0_0004, 0x8144, true); // reg1: display+Mode5
    fixture::write(&mut rom, 0xc0_0004, 0x8010, true); // reg0: IE1 HINT
    fixture::write(&mut rom, 0xc0_0004, 0x8a00, true); // reg10: line counter 0
    fixture::emit(&mut rom, &[0x60fe]);
    place_rte(&mut rom, HANDLER as usize);
    rom
}

fn bus_dma_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8154, true);
    fixture::write(&mut rom, 0xc0_0004, 0x8f02, true);
    fixture::write(&mut rom, 0xc0_0004, 0x9310, true); // length 16
    fixture::write(&mut rom, 0xc0_0004, 0x9400, true);
    fixture::write(&mut rom, 0xc0_0004, 0x9500, true);
    fixture::write(&mut rom, 0xc0_0004, 0x9602, true);
    fixture::write(&mut rom, 0xc0_0004, 0x9700, true);
    fixture::write(&mut rom, 0xc0_0004, 0x4100, true);
    fixture::write(&mut rom, 0xc0_0004, 0x0080, true); // bus DMA trigger
    fixture::emit(&mut rom, &[0x60fe]);
    rom.resize(0x420, 0);
    for i in 0..16u16 {
        let v = 0x1111u16.wrapping_add(i * 0x111);
        rom[0x400 + i as usize * 2..0x402 + i as usize * 2].copy_from_slice(&v.to_be_bytes());
    }
    rom
}

fn burst_rom() -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8144, true);
    fixture::write(&mut rom, 0xc0_0004, 0x8f02, true);
    fixture::write(&mut rom, 0xc0_0004, 0x5000, true);
    fixture::write(&mut rom, 0xc0_0004, 0x0000, true);
    fixture::write(&mut rom, 0xc0_0000, 0x5a5a, true); // loop top 0x120
    fixture::emit(&mut rom, &[0x60f6]);
    rom
}

fn z80_rom(z80: &[u8]) -> Vec<u8> {
    let mut rom = fixture::header();
    fixture::write(&mut rom, 0xc0_0004, 0x8144, true);
    fixture::sound_boot(&mut rom, z80);
    fixture::emit(&mut rom, &[0x60fe]);
    rom
}

fn total_ticks(view: &BusIrqView, category: WaitCategory) -> u64 {
    view.totals.m68k.ticks_for(category) + view.totals.z80.ticks_for(category)
}

#[test]
fn standalone_telemetry_captures_waits_frame_and_epoch_moves() {
    let mut session = new_session(&idle_rom(), 1);
    assert_eq!(session.bus_irq_telemetry(), Some(false));
    session.set_bus_irq_telemetry(true).unwrap();
    assert_eq!(session.bus_irq_telemetry(), Some(true));
    let epoch0 = session.bus_irq_view().unwrap().epoch;
    run_two_frames(&mut session);
    let view = session.bus_irq_view().unwrap();
    assert!(view.enabled);
    assert!(
        !view.waits.is_empty(),
        "standalone telemetry must capture waits without writers or rules"
    );
    // EARLY_NTSC external refresh qualifies ROM fetches of the idle loop.
    assert!(
        total_ticks(&view, WaitCategory::Refresh) > 0,
        "refresh waits: {:?} totals={:?}",
        view.waits.iter().take(4).collect::<Vec<_>>(),
        view.totals
    );
    assert_eq!(view.totals.dma_hold_count, 0);
    assert_eq!(view.totals.dma_hold_ticks, 0);

    session.clear_bus_irq_history().unwrap();
    let cleared = session.bus_irq_view().unwrap();
    assert!(cleared.epoch > epoch0);
    assert!(cleared.waits.is_empty());
    assert_eq!(cleared.totals, BusContentionTotals::default());

    session.set_bus_irq_telemetry(false).unwrap();
    assert_eq!(session.bus_irq_telemetry(), Some(false));
    assert_eq!(session.bus_irq_view(), Err(DebugError::Unavailable));
    session.set_bus_irq_telemetry(true).unwrap();
    assert!(session.bus_irq_view().unwrap().epoch > cleared.epoch);
}

#[test]
fn bus_dma_records_hold_ticks_and_68k_contention() {
    let mut session = new_session(&bus_dma_rom(), 1);
    session.set_bus_irq_telemetry(true).unwrap();
    run_two_frames(&mut session);
    let view = session.bus_irq_view().unwrap();
    assert!(
        view.totals.dma_hold_count >= 1,
        "dma holds: {:?}",
        view.totals
    );
    assert!(
        view.totals.dma_hold_ticks > 0,
        "dma hold ticks: {:?}",
        view.totals
    );
    assert!(
        view.totals.m68k.dma_hold_count > 0 && view.totals.m68k.dma_hold_ticks > 0,
        "68000 contention behind DMA: {:?}",
        view.totals.m68k
    );
}

#[test]
fn busreq_and_z80_bank_window_contention_are_visible() {
    // Z80 loops reading the $8000-$FFFF main-bus bank window.
    let bank_loop: &[u8] = &[0x3a, 0x00, 0x80, 0x18, 0xfb];
    let mut rom = fixture::header();
    fixture::sound_boot(&mut rom, bank_loop);
    // Assert BUSREQ, spin, release.
    fixture::write(&mut rom, 0x00a1_1100, 0x100, true);
    // MOVE.W #$2000,D0; loop: SUBQ.W #1,D0 / BNE.S loop
    fixture::emit(&mut rom, &[0x303c, 0x2000, 0x5340, 0x66fc]);
    fixture::write(&mut rom, 0x00a1_1100, 0, true);
    fixture::emit(&mut rom, &[0x60fe]);

    let mut session = new_session(&rom, 1);
    session.set_bus_irq_telemetry(true).unwrap();
    run_two_frames(&mut session);
    let view = session.bus_irq_view().unwrap();
    assert!(
        view.totals.busreq_hold_count >= 1 && view.totals.busreq_hold_ticks > 0,
        "busreq totals: {:?} snapshot={:?}",
        view.totals,
        view.snapshot
    );
    assert!(
        view.totals.bank_stolen_ticks > 0,
        "bank contention: {:?}",
        view.totals
    );
}

#[test]
fn fifo_full_burst_records_waits_and_non_full_writes_do_not() {
    let mut burst = new_session(&burst_rom(), 1);
    burst.set_bus_irq_telemetry(true).unwrap();
    run_two_frames(&mut burst);
    let view = burst.bus_irq_view().unwrap();
    assert!(
        view.totals.m68k.vdp_fifo_count > 0 && view.totals.m68k.vdp_fifo_ticks > 0,
        "fifo waits: {:?}",
        view.totals.m68k
    );
    assert!(
        view.waits
            .iter()
            .any(|w| w.category == WaitCategory::VdpFifo && w.wait_ticks > 0)
    );

    let mut calm_rom = fixture::header();
    fixture::write(&mut calm_rom, 0xc0_0004, 0x8144, true);
    fixture::write(&mut calm_rom, 0xc0_0004, 0x8f02, true);
    fixture::write(&mut calm_rom, 0xc0_0004, 0x4020, true);
    fixture::write(&mut calm_rom, 0xc0_0004, 0x0000, true);
    fixture::write(&mut calm_rom, 0xc0_0000, 0xaabb, true);
    fixture::emit(&mut calm_rom, &[0x60fe]);
    let mut calm = new_session(&calm_rom, 2);
    calm.set_bus_irq_telemetry(true).unwrap();
    run_two_frames(&mut calm);
    let view = calm.bus_irq_view().unwrap();
    assert_eq!(
        view.totals.m68k.vdp_fifo_count + view.totals.z80.vdp_fifo_count,
        0,
        "non-full writes must not count as FIFO waits"
    );
}

#[test]
fn unmasked_vint_is_acknowledged_with_level6_latency() {
    let mut session = new_session(&vint_rom(0x2000), 1);
    session.set_bus_irq_telemetry(true).unwrap();
    run_two_frames(&mut session);
    let view = session.bus_irq_view().unwrap();
    assert!(
        view.irqs.iter().any(|r| r.source == IrqSource::M68kVint
            && r.level == 6
            && r.acknowledged
            && r.latency_ticks.is_some_and(|t| t > 0)
            && !r.masked),
        "vint records: {:?} totals={:?}",
        view.irqs,
        view.totals
    );
}

#[test]
fn masked_vint_is_flagged_and_not_acknowledged() {
    let mut session = new_session(&vint_rom(0x2700), 1);
    session.set_bus_irq_telemetry(true).unwrap();
    run_two_frames(&mut session);
    let view = session.bus_irq_view().unwrap();
    let masked_record = view
        .irqs
        .iter()
        .any(|r| r.source == IrqSource::M68kVint && r.masked && !r.acknowledged);
    let masked_pending = view
        .snapshot
        .pending_irqs
        .iter()
        .any(|p| p.source == IrqSource::M68kVint && p.masked && p.level == 6);
    assert!(
        masked_record || masked_pending,
        "masked vint must be visible: records={:?} snapshot={:?} totals={:?}",
        view.irqs,
        view.snapshot,
        view.totals
    );
    assert!(
        !view
            .irqs
            .iter()
            .any(|r| r.source == IrqSource::M68kVint && r.acknowledged && !r.masked),
        "mask 7 must never acknowledge an unmasked VINT"
    );
}

#[test]
fn unmasked_hint_is_acknowledged_with_level4() {
    let mut session = new_session(&hint_rom(), 1);
    session.set_bus_irq_telemetry(true).unwrap();
    run_two_frames(&mut session);
    let view = session.bus_irq_view().unwrap();
    assert!(
        view.irqs.iter().any(|r| r.source == IrqSource::M68kHint
            && r.level == 4
            && r.acknowledged
            && r.latency_ticks.is_some_and(|t| t > 0)),
        "hint records: {:?} totals={:?}",
        view.irqs.iter().take(6).collect::<Vec<_>>(),
        view.totals
    );
}

#[test]
fn z80_di_missed_vint_pulses_are_masked_and_unacknowledged() {
    // DI; HALT
    let mut session = new_session(&z80_rom(&[0xf3, 0x76]), 1);
    session.set_bus_irq_telemetry(true).unwrap();
    run_two_frames(&mut session);
    let view = session.bus_irq_view().unwrap();
    assert!(
        view.irqs
            .iter()
            .any(|r| { r.source == IrqSource::Z80Int && r.masked && !r.acknowledged })
            || view
                .snapshot
                .pending_irqs
                .iter()
                .any(|p| p.source == IrqSource::Z80Int && p.masked),
        "z80 masked records: {:?} snapshot={:?} totals={:?}",
        view.irqs,
        view.snapshot,
        view.totals
    );
}

#[test]
fn z80_ei_im1_vint_is_acknowledged_with_positive_latency() {
    let mut z80 = vec![0u8; 0x41];
    z80[0] = 0xc3; // JP 0x0041
    z80[1] = 0x41;
    z80[2] = 0x00;
    z80[0x38] = 0xed; // IM1 vector: RETI
    z80[0x39] = 0x4d;
    // LD SP, 0x1ff0; IM 1; EI; HALT; JR -2
    z80.extend_from_slice(&[0x31, 0xf0, 0x1f, 0xed, 0x56, 0xfb, 0x76, 0x18, 0xfe]);
    let mut session = new_session(&z80_rom(&z80), 1);
    session.set_bus_irq_telemetry(true).unwrap();
    run_two_frames(&mut session);
    let view = session.bus_irq_view().unwrap();
    assert!(
        view.irqs.iter().any(|r| {
            r.source == IrqSource::Z80Int
                && r.acknowledged
                && r.latency_ticks.is_some_and(|t| t > 0)
        }),
        "z80 ack records: {:?} totals={:?} snapshot={:?}",
        view.irqs,
        view.totals,
        view.snapshot
    );
}

#[test]
fn speculative_replay_parity_epoch_integrity_and_pbc() {
    fn hash(md: &mut System<Md>) -> top_core::StateHash {
        let (mut scratch, mut cache) = md.hash_tools();
        md.state_hash(&mut scratch, &mut cache).unwrap()
    }

    // Speculative pass must not record or inflate totals.
    let mut session = new_session(&bus_dma_rom(), 1);
    session.set_bus_irq_telemetry(true).unwrap();
    let mut scratch = new_sink();
    assert_eq!(
        session.run_frame(
            RunControl {
                video: false,
                audio: false,
                audio_never_needed: true,
                phase: ExecutionPhase::Speculative,
            },
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut scratch,
                effects: &mut Effects,
            },
        ),
        RunOutcome::FrameDone
    );
    let after_spec = session.bus_irq_view().unwrap();
    assert_eq!(after_spec.totals, BusContentionTotals::default());
    assert!(after_spec.waits.is_empty() && after_spec.irqs.is_empty());

    // The one-shot DMA finished in the speculative frame. Continuing without
    // restoring the initial state must not publish that hold retroactively.
    let mut audio = new_sink();
    audio.first = session.system.audio_position();
    assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
    let retained = session.bus_irq_view().unwrap();
    assert_eq!(retained.totals.dma_hold_count, 0);
    let epoch = retained.epoch;

    // Play parity: tracked vs untracked digests/hash/audio identical.
    let rom = bus_dma_rom();
    let mut plain = new_session(&rom, 1);
    let mut plain_audio = new_sink();
    assert_eq!(
        run_frame(&mut plain, &mut plain_audio),
        RunOutcome::FrameDone
    );
    assert_eq!(
        run_frame(&mut plain, &mut plain_audio),
        RunOutcome::FrameDone
    );
    let mut tracked = new_session(&rom, 2);
    tracked.set_bus_irq_telemetry(true).unwrap();
    tracked.set_dma_fifo_tracking(true).unwrap();
    let mut tracked_audio = new_sink();
    assert_eq!(
        run_frame(&mut tracked, &mut tracked_audio),
        RunOutcome::FrameDone
    );
    assert_eq!(
        run_frame(&mut tracked, &mut tracked_audio),
        RunOutcome::FrameDone
    );
    assert_eq!(tracked.bus_irq_view().unwrap().totals.dma_hold_count, 1);
    assert_eq!(tracked.dma_fifo_view().unwrap().transfers.len(), 1);
    assert_eq!(tracked.digests(), plain.digests());
    assert_eq!(hash(&mut tracked.system), hash(&mut plain.system));
    assert_eq!(tracked_audio.frames, plain_audio.frames);

    // Re-enable bumps epoch; integrity detaches and refuses; PBC unsupported.
    session.set_bus_irq_telemetry(false).unwrap();
    session.set_bus_irq_telemetry(true).unwrap();
    assert!(session.bus_irq_view().unwrap().epoch > epoch);
    assert_eq!(session.bus_irq_telemetry(), Some(true));
    session.set_integrity_mode(true).unwrap();
    assert_eq!(session.bus_irq_telemetry(), None);
    assert_eq!(
        session.set_bus_irq_telemetry(true),
        Err(DebugError::Refused)
    );
    assert_eq!(session.bus_irq_view(), Err(DebugError::Refused));
    assert_eq!(session.clear_bus_irq_history(), Err(DebugError::Refused));

    let mut pbc = pbc_battery();
    assert_eq!(pbc.bus_irq_telemetry(), None);
    assert_eq!(
        pbc.set_bus_irq_telemetry(true),
        Err(DebugError::Unsupported)
    );
    assert_eq!(pbc.bus_irq_view(), Err(DebugError::Unsupported));
    assert_eq!(pbc.clear_bus_irq_history(), Err(DebugError::Unsupported));
    let _ = M68K;
}

#[test]
fn forward_ring_eviction_retains_telemetry_and_rewind_resets_once() {
    let mut session = new_session(&bus_dma_rom(), 1);
    assert!(session.configure_rewind(16 * 1024 * 1024, 1));
    session.set_bus_irq_telemetry(true).unwrap();
    session.set_dma_fifo_tracking(true).unwrap();
    let mut audio = new_sink();
    session.capture_rewind().unwrap();
    let epoch = session.bus_irq_view().unwrap().epoch;
    for _ in 0..3 {
        assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
        session.capture_rewind().unwrap();
    }
    assert_eq!(session.rewind_available(), 1);
    let view = session.bus_irq_view().unwrap();
    assert_eq!(view.epoch, epoch);
    assert_eq!(view.totals.dma_hold_count, 1);
    assert_eq!(session.dma_fifo_view().unwrap().transfers.len(), 1);
    session.rewind(1).unwrap();
    let after = session.bus_irq_view().unwrap();
    assert_eq!(after.epoch, epoch + 1);
    assert_eq!(after.totals, BusContentionTotals::default());
}

#[test]
fn masked_hint_survives_higher_priority_vint() {
    let mut rom = fixture::header();
    set_vector(&mut rom, 6, HANDLER);
    sr_write(&mut rom, 0x2400);
    for reg in [0x8164, 0x8010, 0x8a00] {
        fixture::write(&mut rom, 0xc0_0004, reg, true);
    }
    fixture::emit(&mut rom, &[0x60fe]);
    place_rte(&mut rom, HANDLER as usize);
    let mut session = new_session(&rom, 1);
    session.set_bus_irq_telemetry(true).unwrap();
    let mut audio = new_sink();
    let mut first = None;
    for _ in 0..2 {
        assert_eq!(run_frame(&mut session, &mut audio), RunOutcome::FrameDone);
        let view = session.bus_irq_view().unwrap();
        let hint = view
            .snapshot
            .pending_irqs
            .iter()
            .find(|irq| irq.source == IrqSource::M68kHint)
            .unwrap();
        assert!(hint.masked);
        assert_eq!(*first.get_or_insert(hint.asserted_at), hint.asserted_at);
        assert!(
            !view
                .irqs
                .iter()
                .any(|irq| irq.source == IrqSource::M68kHint)
        );
    }
    // The first field can end before the VINT handler is entered.
    let view = session.bus_irq_view().unwrap();
    assert!(
        view.irqs
            .iter()
            .any(|irq| irq.source == IrqSource::M68kVint && irq.acknowledged),
        "{view:?}"
    );
}
