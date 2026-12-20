// SPDX-License-Identifier: MPL-2.0
//! Integration tests for the Atari Lynx event viewer and 16 MHz frame budget (`#424`).

use core::num::NonZeroU64;

use top_core::{
    cartridge::lynx::{ResolveOptions, resolve},
    lynx::LynxConfig,
};
use top_host_api::{
    CoreSession, DebugError, ExecutionPhase, FrameOutputs, LYNX_NOMINAL_FRAME_LINES,
    LYNX_NOMINAL_FRAME_TICKS, LYNX_NOMINAL_LINE_TICKS, LynxEventKind, LynxSleepWakeReason, Probe,
    Rule, RuleSelector, RunControl, RunOutcome, VideoOut, WorkspaceCommand, lynx as api,
    lynx_irq_source,
};
use top_session::{
    FrameDigests, IntegrityClaim, LynxCollectorFlags, LynxInitialSaves, LynxSession,
};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const LOAD_ADDR: u16 = 0x0200;

struct Sink;

impl top_host_api::AudioSink for Sink {
    fn push(&mut self, _: top_host_api::PcmBatch<'_>) {}
}

impl top_host_api::EffectSink for Sink {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

const CONTROL: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn bll(code: &[u8]) -> Vec<u8> {
    let len = u16::try_from(10 + code.len())
        .expect("synthetic BLL payload fits in u16")
        .to_be_bytes();
    let [load_lo, load_hi] = LOAD_ADDR.to_le_bytes();
    let mut image = vec![
        0x80, 0x08, load_hi, load_lo, len[0], len[1], b'B', b'S', b'9', b'3',
    ];
    image.extend_from_slice(code);
    image
}

fn boot_bll(code: &[u8]) -> LynxSession {
    let image = bll(code);
    let cart = resolve(&image, ResolveOptions::default()).unwrap();
    LynxSession::boot(
        &cart,
        LynxConfig::default(),
        None,
        LynxInitialSaves::default(),
        None,
        INSTANCE,
    )
    .unwrap()
}

fn run_frame(session: &mut LynxSession) -> RunOutcome {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    session.run_frame(CONTROL, &mut out)
}

fn finish_field(session: &mut LynxSession) {
    assert_eq!(run_frame(session), RunOutcome::FrameDone);
}

fn evidence(session: &mut LynxSession) -> (top_host_api::Time, u64, Option<FrameDigests>) {
    (
        session.cut(),
        session.state_hash().unwrap(),
        session.digests(),
    )
}

fn emit_store(code: &mut Vec<u8>, addr: u16, value: u8) {
    let [lo, hi] = addr.to_le_bytes();
    code.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]);
}

fn emit_stz(code: &mut Vec<u8>, addr: u16) {
    let [lo, hi] = addr.to_le_bytes();
    code.extend_from_slice(&[0x9c, lo, hi]);
}

fn emit_branch(code: &mut Vec<u8>, opcode: u8, target_offset: usize) {
    let origin = isize::try_from(code.len() + 2).unwrap();
    let target = isize::try_from(target_offset).unwrap();
    let rel = i8::try_from(target - origin).expect("branch in range");
    code.extend_from_slice(&[opcode, rel.to_le_bytes()[0]]);
}

/// Depth-1 active SCB with fresh 8-byte palette and immediate terminal offset `$00`
/// (`top-suzy` quirk 6: 38 setup + 56 offset/control = 94 debt ticks + 1 release tick = 95).
fn suzy_known_load_program(disable_lcd_dma: bool) -> (Vec<u8>, u16) {
    const SCB: u16 = 0x1000;
    const SRC: u16 = 0x1200;

    let mut code = Vec::new();
    code.push(0x78); // SEI
    if disable_lcd_dma {
        emit_store(&mut code, 0xfd92, 0x08); // DISPCTL: color, DMA off
    } else {
        emit_store(&mut code, 0xfd92, 0x09); // DISPCTL: color, DMA on
    }
    emit_stz(&mut code, 0xfc08); // VIDBASL = $00
    emit_store(&mut code, 0xfc09, 0x40); // VIDBASH = $40
    emit_store(&mut code, 0xfc90, 0x01); // SUZYBUSEN = 1

    // Main per-frame loop: arm SCB, wait for VBlank line 1 (TIM2CNT == 103),
    // trigger CPUSLEEP before the first 256-tick DRAM refresh, wait to leave line 1.
    let loop_top = code.len();
    emit_stz(&mut code, 0xfc10); // SCBNEXTL = $00
    emit_store(&mut code, 0xfc11, 0x10); // SCBNEXTH = $10 ($1000)
    emit_stz(&mut code, 0xfd90); // SDONEACK = 0
    emit_store(&mut code, 0xfc91, 0x01); // SPRGO = 1

    let wait_vbl1 = code.len();
    code.extend_from_slice(&[0xad, 0x0a, 0xfd]); // LDA TIM2CNT
    code.extend_from_slice(&[0xc9, 103]); // CMP #103
    emit_branch(&mut code, 0xd0, wait_vbl1); // BNE wait_vbl1

    let sleep_pc = LOAD_ADDR + u16::try_from(code.len()).unwrap();
    emit_stz(&mut code, 0xfd91); // STZ CPUSLEEP ($FD91)

    let wait_leave = code.len();
    code.extend_from_slice(&[0xad, 0x0a, 0xfd]); // LDA TIM2CNT
    code.extend_from_slice(&[0xc9, 103]); // CMP #103
    emit_branch(&mut code, 0xf0, wait_leave); // BEQ wait_leave

    emit_branch(&mut code, 0x80, loop_top); // BRA loop_top

    // Pad payload to place SCB at $1000 and terminal source byte $00 at $1200.
    code.resize(usize::from(SRC - LOAD_ADDR) + 1, 0);
    let scb: [u8; 23] = [
        0xc4, 0x90,
        0x20, // SPRCTL0 (4bpp normal), SPRCTL1 (literal, depth 1, reload pal), SPRCOLL (no collide)
        0x00, 0x00, // SCBNEXT = $0000 (terminal)
        0x00, 0x12, // SPRDLINE = $1200 ($1200 == $00 -> immediate terminal offset)
        0x00, 0x00, // HPOSSTRT = 0
        0x00, 0x00, // VPOSSTRT = 0
        0x00, 0x01, // SPRHSIZ = $0100
        0x00, 0x01, // SPRVSIZ = $0100
        0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, // 8-byte pen table
    ];
    let scb_off = usize::from(SCB - LOAD_ADDR);
    code[scb_off..scb_off + scb.len()].copy_from_slice(&scb);
    code[usize::from(SRC - LOAD_ADDR)] = 0x00;

    (code, sleep_pc)
}

#[test]
fn lynx_events_opt_in_zero_cost_and_canonical_digest_invariance() {
    let (code, _) = suzy_known_load_program(false);

    let mut baseline = boot_bll(&code);
    let mut baseline_evidence = Vec::new();
    for _ in 0..3 {
        finish_field(&mut baseline);
        baseline_evidence.push(evidence(&mut baseline));
    }

    let mut observed = boot_bll(&code);
    assert!(!observed.lynx_events_tracking());
    assert_eq!(observed.lynx_events_view(), Err(DebugError::Unavailable));
    assert!(!observed.debugger_armed());

    WorkspaceCommand::LynxEvents(true)
        .apply(observed.probe().unwrap())
        .unwrap();
    assert!(observed.lynx_events_tracking());
    assert!(observed.debugger_armed());
    assert!(
        observed
            .lynx_collectors()
            .contains(LynxCollectorFlags::EVENT_VIEWER)
    );

    for expected in &baseline_evidence {
        finish_field(&mut observed);
        assert_eq!(evidence(&mut observed), *expected);
    }

    let view = observed.lynx_events_view().unwrap();
    assert_eq!(view.gaps, 0);
    assert_eq!(view.evicted_frames, 1);
    assert_eq!(view.frames.len(), 2);
    assert!(view.frames[1].complete);
    assert!(view.frames[1].budget.is_balanced());

    let prev_epoch = view.epoch;
    WorkspaceCommand::ClearLynxEvents
        .apply(observed.probe().unwrap())
        .unwrap();
    let cleared = observed.lynx_events_view().unwrap();
    assert_eq!(cleared.epoch, prev_epoch + 1);
    assert!(cleared.frames.is_empty());

    observed.set_lynx_events(false).unwrap();
    assert!(!observed.lynx_events_tracking());
    assert!(!observed.debugger_armed());
    assert_eq!(observed.lynx_events_view(), Err(DebugError::Unavailable));
}

#[test]
fn lynx_events_opening_leaves_integrity_claim_cleanly() {
    // Use a synthetic boot ROM + raw 64 KiB cart? Even simpler: BLL refuses claim entry
    // on boot, so we test `open_lynx_event_viewer` on an ordinary session plus verify
    // `LynxCollectorFlags::EVENT_VIEWER` bit partitioning (`1 << 9`).
    assert_eq!(LynxCollectorFlags::EVENT_VIEWER.bits(), 1 << 9);
    assert!(
        LynxCollectorFlags::ALL.contains(LynxCollectorFlags::EVENT_VIEWER),
        "EVENT_VIEWER must be included in LynxCollectorFlags::ALL"
    );

    let (code, _) = suzy_known_load_program(true);
    let mut session = boot_bll(&code);
    session.open_lynx_event_viewer().unwrap();
    assert_eq!(session.active_integrity_claim(), None);
    assert!(session.lynx_events_tracking());
    assert_eq!(
        session.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );
}

#[test]
#[allow(clippy::too_many_lines)] // Verifies both Mikey LCD DMA and Suzy spec cost models end-to-end.
fn lynx_frame_budget_matches_suzy_and_mikey_spec_cost_model() {
    // Part 1: Pure CPU + Mikey LCD DMA (standard 60 Hz: 105 lines * 2544 = 267,120 ticks).
    // 11 LCD DMA bursts on line 0 + 101 * 10 = 1,021 bursts * 28 = 28,588 ticks;
    // 3 VBlank lines * 9 refreshes = 27 refreshes * 4 = 108 ticks;
    // CPU owns all remaining 238,424 ticks.
    let cpu_only = [0x78_u8, 0x80, 0xfe]; // SEI; BRA $0201
    let mut base_dma = boot_bll(&cpu_only);
    let mut obs_dma = boot_bll(&cpu_only);
    obs_dma.set_lynx_events(true).unwrap();

    for _ in 0..3 {
        finish_field(&mut base_dma);
        finish_field(&mut obs_dma);
        assert_eq!(evidence(&mut obs_dma), evidence(&mut base_dma));
    }

    let dma_view = obs_dma.lynx_events_view().unwrap();
    let dma_frame = dma_view.frames.last().unwrap();
    let dma_budget = dma_frame.budget;
    assert!(dma_frame.complete);
    assert!(dma_budget.is_balanced());
    assert_eq!(dma_budget.total_ticks, LYNX_NOMINAL_FRAME_TICKS);
    assert_eq!(dma_budget.lcd_dma_bursts, 1_021);
    assert_eq!(dma_budget.lcd_dma_ticks, 1_021 * 28);
    assert_eq!(dma_budget.refresh_count, 27);
    assert_eq!(dma_budget.refresh_ticks, 27 * 4);
    assert_eq!(dma_budget.suzy_ticks, 0);
    assert_eq!(dma_budget.cpu_sleep_ticks, 0);
    assert_eq!(dma_budget.cpu_stalled_ticks, 1_021 * 28 + 27 * 4);
    assert_eq!(
        dma_budget.cpu_ticks,
        LYNX_NOMINAL_FRAME_TICKS - 1_021 * 28 - 27 * 4
    );
    assert_eq!(dma_budget.idle_ticks, 0);
    assert_eq!(dma_frame.lines.len(), usize::from(LYNX_NOMINAL_FRAME_LINES));
    assert!(
        dma_frame
            .lines
            .iter()
            .all(|line| line.duration_ticks == LYNX_NOMINAL_LINE_TICKS)
    );
    assert_eq!(dma_budget.irq_counts[0], 105); // Timer 0 HBlank
    assert_eq!(dma_budget.irq_counts[2], 1); // Timer 2 VBlank

    // Part 2: Known Suzy SCB (depth-1 active SCB with fresh palette, terminal offset $00)
    // with LCD DMA disabled (DISPCTL = $08):
    // Spec cost: 38 setup + 56 offset/control = 94 Suzy debt ticks + 1 release tick = 95 ticks.
    // All 105 lines run standalone DRAM refresh: 105 * 9 = 945 refreshes * 4 = 3,780 ticks.
    let (suzy_code, sleep_pc) = suzy_known_load_program(true);
    let mut base_suzy = boot_bll(&suzy_code);
    let mut obs_suzy = boot_bll(&suzy_code);
    obs_suzy.set_lynx_events(true).unwrap();

    for _ in 0..3 {
        finish_field(&mut base_suzy);
        finish_field(&mut obs_suzy);
        assert_eq!(evidence(&mut obs_suzy), evidence(&mut base_suzy));
    }

    let suzy_view = obs_suzy.lynx_events_view().unwrap();
    let suzy_frame = suzy_view.frames.last().unwrap();
    let b = suzy_frame.budget;
    assert!(suzy_frame.complete);
    assert!(b.is_balanced());
    assert_eq!(b.total_ticks, LYNX_NOMINAL_FRAME_TICKS);
    assert_eq!(b.lcd_dma_bursts, 0);
    assert_eq!(b.lcd_dma_ticks, 0);
    assert_eq!(b.refresh_count, 945);
    assert_eq!(b.refresh_ticks, 945 * 4);
    assert_eq!(b.suzy_ticks, 95);
    assert_eq!(b.suzy_dma_handshake_ticks, 0);
    assert_eq!(b.cpu_sleep_ticks, 95);
    assert_eq!(b.sleep_intervals, 1);
    assert_eq!(b.cpu_stalled_ticks, 945 * 4);
    assert_eq!(b.cpu_ticks, LYNX_NOMINAL_FRAME_TICKS - 945 * 4 - 95);
    assert_eq!(b.idle_ticks, 0);

    // Verify click-to-PC / listing navigation metadata on the CpuSleep & SuzyRun events.
    let sleep_ev = suzy_frame
        .events
        .iter()
        .find(|ev| matches!(ev.kind, LynxEventKind::CpuSleep { .. }))
        .expect("CpuSleep event recorded");
    assert_eq!(sleep_ev.pc, sleep_pc);
    assert_eq!(
        sleep_ev.kind,
        LynxEventKind::CpuSleep {
            scb: 0x1000,
            duration_ticks: 95,
            wake: LynxSleepWakeReason::SuzyDone,
        }
    );
    let rows = obs_suzy
        .probe()
        .unwrap()
        .listing(api::CPU, sleep_ev.pc_address(), 1)
        .unwrap();
    assert_eq!(rows[0].text, "STZ $FD91");

    let suzy_ev = suzy_frame
        .events
        .iter()
        .find(|ev| matches!(ev.kind, LynxEventKind::SuzyRun { .. }))
        .expect("SuzyRun event recorded");
    assert_eq!(suzy_ev.pc, sleep_pc);
    assert_eq!(
        suzy_ev.kind,
        LynxEventKind::SuzyRun {
            scb: 0x1000,
            sprsys: 0,
            duration_ticks: 95,
            lcd_dma_ticks: 0,
            handshake_ticks: 0,
            completed: true,
        }
    );
}

#[test]
fn lynx_events_captures_mid_sprite_irq_wake_and_resleep() {
    const SCB: u16 = 0x1000;
    const SRC: u16 = 0x1200;
    const STRIDE: u16 = 17;

    let mut code = Vec::new();
    code.push(0x78); // SEI: IRQ wakes CPUSLEEP without vectoring
    emit_stz(&mut code, 0xfc08);
    emit_store(&mut code, 0xfc09, 0x40);
    emit_store(&mut code, 0xfc90, 0x01); // SUZYBUSEN = 1
    // Arm Timer 6: 1 us prescaler, backup = 7 (128 ticks/IRQ), reload + count + IRQ enable.
    emit_store(&mut code, 0xfd18, 7); // TIM6BKUP
    emit_store(&mut code, 0xfd19, 0x98); // TIM6CTLA: INT_EN | RELOAD | COUNT | 1us

    // Launch a 20-row literal sprite and re-sleep on each Timer 6 IRQ wake until SPRSYS.0 == 0.
    emit_stz(&mut code, 0xfc10);
    emit_store(&mut code, 0xfc11, 0x10);
    emit_stz(&mut code, 0xfd90); // SDONEACK
    emit_store(&mut code, 0xfc91, 0x01); // SPRGO = 1

    let resleep = code.len();
    emit_store(&mut code, 0xfd80, 0x40); // INTRST: clear Timer 6 IRQ
    emit_stz(&mut code, 0xfd91); // CPUSLEEP = 0
    code.extend_from_slice(&[0xad, 0x92, 0xfc]); // LDA SPRSYS
    code.extend_from_slice(&[0x29, 0x01]); // AND #$01 (SPRITE_IN_PROGRESS)
    emit_branch(&mut code, 0xd0, resleep); // BNE resleep

    // Disable Timer 6 once sprite completes and spin.
    emit_stz(&mut code, 0xfd19);
    emit_store(&mut code, 0xfd80, 0x40);
    let spin = code.len();
    emit_branch(&mut code, 0x80, spin);

    code.resize(usize::from(SRC + 20 * STRIDE + 1 - LOAD_ADDR), 0);
    let scb: [u8; 15] = [
        0xc4, 0x98, 0x20, 0x00, 0x00, 0x00, 0x12, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01,
    ];
    let scb_off = usize::from(SCB - LOAD_ADDR);
    code[scb_off..scb_off + scb.len()].copy_from_slice(&scb);
    for row in 0..20_u16 {
        let off = usize::from(SRC + row * STRIDE - LOAD_ADDR);
        code[off] = 17;
        code[off + 1..off + usize::from(STRIDE)].fill(0x55);
    }

    let mut baseline = boot_bll(&code);
    let mut observed = boot_bll(&code);
    observed.set_lynx_events(true).unwrap();

    for _ in 0..2 {
        finish_field(&mut baseline);
        finish_field(&mut observed);
        assert_eq!(evidence(&mut observed), evidence(&mut baseline));
    }

    let view = observed.lynx_events_view().unwrap();
    let frame = view
        .frames
        .iter()
        .find(|f| f.budget.sleep_intervals >= 2)
        .expect("captured frame with mid-sprite IRQ wake and re-sleep");
    assert!(frame.budget.is_balanced());
    assert!(frame.budget.suzy_ticks > 0);
    assert!(frame.budget.cpu_sleep_ticks >= frame.budget.suzy_ticks);
    assert!(frame.budget.irq_counts[6] > 0);
    assert!(frame.events.iter().any(|ev| matches!(
        ev.kind,
        LynxEventKind::TimerIrq { sources, woke_cpu: true, .. }
            if (sources & lynx_irq_source::TIMER6) != 0
    )));
    assert!(frame.events.iter().any(|ev| matches!(
        ev.kind,
        LynxEventKind::CpuSleep {
            wake: LynxSleepWakeReason::Irq { .. },
            ..
        }
    )));
    assert!(frame.events.iter().any(|ev| matches!(
        ev.kind,
        LynxEventKind::CpuSleep {
            wake: LynxSleepWakeReason::SuzyDone,
            ..
        }
    )));
}

#[test]
fn lynx_events_mid_frame_stop_and_checkpoint_restore_preserve_budget() {
    let (code, sleep_pc) = suzy_known_load_program(true);
    let mut session = boot_bll(&code);
    session.set_lynx_events(true).unwrap();

    // Advance past partial frame 0 and frame 1 so frame 2 starts on a clean field boundary.
    finish_field(&mut session);
    finish_field(&mut session);

    let bp = session
        .probe()
        .unwrap()
        .set_rule(Rule {
            source: api::CPU,
            selector: RuleSelector::Instruction {
                pc: u32::from(sleep_pc),
            },
        })
        .unwrap();

    let RunOutcome::Stopped(stop) = run_frame(&mut session) else {
        panic!("expected breakpoint stop at sleep_pc");
    };
    assert_eq!(stop.stops[0].rule_id, bp);

    // Mid-frame snapshot exposes the open partial frame with a balanced budget.
    let partial = session.lynx_events_view().unwrap();
    let open = partial.frames.last().unwrap();
    assert_eq!(open.frame_index, None);
    assert!(!open.complete);
    assert!(open.budget.is_balanced());

    let mut checkpoint = session.checkpoint().unwrap();
    session.probe().unwrap().clear_rule(bp).unwrap();
    finish_field(&mut session);

    let finished = session.lynx_events_view().unwrap();
    let frame_a = finished.frames.last().unwrap().clone();
    assert!(frame_a.complete);
    assert!(frame_a.budget.is_balanced());
    assert_eq!(frame_a.budget.suzy_ticks, 95);
    assert_eq!(frame_a.budget.total_ticks, LYNX_NOMINAL_FRAME_TICKS);

    // Restoring checkpoint bumps epoch and re-completing produces a balanced frame.
    let prev_epoch = finished.epoch;
    session.restore_checkpoint(&mut checkpoint).unwrap();
    let after_restore = session.lynx_events_view().unwrap();
    assert!(after_restore.epoch > prev_epoch);
    assert!(after_restore.frames.is_empty());

    finish_field(&mut session);
    let post = session.lynx_events_view().unwrap();
    let frame_b = post.frames.last().unwrap();
    assert!(frame_b.budget.is_balanced());
    assert_eq!(frame_b.budget.suzy_ticks, 95);
}
