// SPDX-License-Identifier: MPL-2.0
//! Session-side Atari Lynx event viewer and 16 MHz frame-budget collector (`#424`).
//!
//! Routes strictly through [`super::lynx::LynxSharedObserver`] (`Inspect<Mux>`),
//! staging raw hardware observations into a rewindable journal during tentative
//! passes and committing them into bounded frame snapshots
//! ([`top_host_api::LynxEventsView`]) only once a pass is retained. Never
//! serialized into savestates and never alters machine state or digests.

use alloc::{collections::VecDeque, vec::Vec};

use top_core::{
    Apply, CycleKind, System, Time,
    lynx::{Lynx, LynxDebugExt, lynx_event_trace as trace},
};
use top_host_api::{
    LYNX_NOMINAL_LINE_TICKS, LynxBusOwner, LynxBusSpan, LynxEventFrame, LynxEventKind,
    LynxEventsView, LynxFrameBudget, LynxFrameEvent, LynxLineTimeline, LynxSleepWakeReason,
    MAX_LYNX_EVENT_FRAMES, MAX_LYNX_FRAME_EVENTS, MAX_LYNX_LINE_SPANS,
};

/// Maximum scanlines retained per frame (105 nominal + headroom for custom Timer 2).
const MAX_FRAME_LINES: usize = 320;
/// Hard cap on pending facts staged during one tentative pass.
const MAX_PENDING_FACTS: usize = 524_288;

/// Side-effect-free machine state sampled at capture start or pass end.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LynxTailState {
    pub(crate) in_flight_grant: Option<u64>,
    pub(crate) sleeping: bool,
    pub(crate) powered: bool,
    pub(crate) visible: bool,
    pub(crate) raster: u8,
    pub(crate) expected_line_ticks: u32,
    pub(crate) pc: u16,
    pub(crate) scb: u16,
    pub(crate) sprsys: u8,
}

impl LynxTailState {
    #[must_use]
    pub(crate) fn sample(system: &System<Lynx>) -> Self {
        let cpu = system.lynx_cpu_debug();
        let mikey = system.lynx_mikey_debug();
        let suzy = system.lynx_suzy_debug();
        let tim0 = mikey.timers[0];
        let expected_line_ticks = (16_u32 << (tim0.control & 7)) * (u32::from(tim0.backup) + 1);
        Self {
            in_flight_grant: system.lynx_in_flight_grant(),
            sleeping: cpu.sleeping,
            powered: mikey.sysctl & 2 != 0,
            visible: mikey.lcd.visible(),
            raster: mikey.lcd.raster(),
            expected_line_ticks: if expected_line_ticks == 0 {
                LYNX_NOMINAL_LINE_TICKS
            } else {
                expected_line_ticks
            },
            pc: cpu.registers.pc,
            scb: suzy.scb,
            sprsys: suzy.sprsys,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Fact {
    Insn {
        pc: u16,
    },
    CpuCycle {
        request: u64,
        grant: u64,
        effect: u64,
        end: u64,
        target: u16,
        kind: CycleKind,
        addr: u16,
        data: u8,
    },
    LineStart {
        at: u64,
        expected_ticks: u32,
        raster: u8,
        visible: bool,
    },
    BusClaim {
        at: u64,
        stall_start: u64,
        ticks: u8,
        lcd_dma: bool,
        dma_addr: u16,
        during_sleep: bool,
    },
    SleepEnter {
        at: u64,
        scb: u16,
        sprsys: u8,
    },
    SuzyLcdGrant {
        at: u64,
        total_stolen: u32,
        granted: u32,
    },
    SuzyDone {
        at: u64,
        scb: u16,
        sprsys: u8,
    },
    IrqWake {
        at: u64,
        pending: u8,
    },
    TimerIrq {
        at: u64,
        sources: u8,
        pending: u8,
        enabled_mask: u8,
        newly_latched: u8,
        software: bool,
    },
    PowerChange {
        at: u64,
        powered: bool,
    },
}

#[derive(Clone, Copy, Debug)]
struct LineMeta {
    expected_ticks: u32,
    raster: u8,
    visible: bool,
}

#[derive(Clone, Copy, Debug)]
struct BusClaimWindow {
    start: u64,
    end: u64,
    lcd_dma: bool,
}

#[derive(Clone, Copy, Debug)]
struct ActiveSleep {
    start_tick: u64,
    scb: u16,
    sprsys: u8,
    pc: u16,
    start_line: u16,
    start_line_tick: u32,
    raster: u8,
    visible: bool,
    total_ticks: u32,
    lcd_dma_ticks: u32,
    handshake_ticks: u32,
}

struct StoredFrame {
    frame_index: Option<u64>,
    start: Time,
    end: Time,
    complete: bool,
    budget: LynxFrameBudget,
    events: Vec<LynxFrameEvent>,
    lines: Vec<LynxLineTimeline>,
    lost: u64,
}

/// Bounded, rewind-safe collector for the Atari Lynx event viewer and frame budget.
pub(crate) struct LynxEventsCollector {
    epoch: u64,
    next_seq: u64,
    frames: VecDeque<StoredFrame>,
    open: Option<StoredFrame>,
    open_started_at_boundary: bool,
    last_observed_cut: Option<Time>,
    evicted_frames: u64,
    gaps: u64,
    cursor: u64,
    current_pc: u16,
    powered: bool,
    line_meta: LineMeta,
    active_sleep: Option<ActiveSleep>,
    suzy_dma_rem: u32,
    suzy_handshake_rem: u32,
    awake_claims: VecDeque<BusClaimWindow>,
    pending: Vec<Fact>,
    needs_sync: bool,
}

impl LynxEventsCollector {
    #[must_use]
    pub(crate) fn new(epoch: u64, at_cut: Time, initial: LynxTailState) -> Self {
        let mut collector = Self {
            epoch,
            next_seq: 0,
            frames: VecDeque::new(),
            open: None,
            open_started_at_boundary: at_cut.edge == 0,
            last_observed_cut: None,
            evicted_frames: 0,
            gaps: 0,
            cursor: at_cut.edge,
            current_pc: initial.pc,
            powered: initial.powered,
            line_meta: LineMeta {
                expected_ticks: initial.expected_line_ticks,
                raster: initial.raster,
                visible: initial.visible,
            },
            active_sleep: None,
            suzy_dma_rem: 0,
            suzy_handshake_rem: 0,
            awake_claims: VecDeque::new(),
            pending: Vec::new(),
            needs_sync: false,
        };
        if initial.sleeping {
            collector.active_sleep = Some(ActiveSleep {
                start_tick: at_cut.edge,
                scb: initial.scb,
                sprsys: initial.sprsys,
                pc: initial.pc,
                start_line: 0,
                start_line_tick: 0,
                raster: initial.raster,
                visible: initial.visible,
                total_ticks: 0,
                lcd_dma_ticks: 0,
                handshake_ticks: 0,
            });
        }
        collector
    }

    pub(crate) fn clear(&mut self, epoch: u64, at_cut: Time, initial: LynxTailState) {
        *self = Self::new(epoch, at_cut, initial);
    }

    pub(crate) fn discontinuity(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.next_seq = 0;
        self.frames.clear();
        self.open = None;
        self.open_started_at_boundary = false;
        self.last_observed_cut = None;
        self.evicted_frames = 0;
        self.gaps = 0;
        self.active_sleep = None;
        self.suzy_dma_rem = 0;
        self.suzy_handshake_rem = 0;
        self.awake_claims.clear();
        self.pending.clear();
        self.needs_sync = true;
    }

    pub(crate) fn sync_if_needed(&mut self, at_cut: Time, state: LynxTailState) {
        if !self.needs_sync {
            return;
        }
        self.needs_sync = false;
        self.cursor = at_cut.edge;
        self.current_pc = state.pc;
        self.powered = state.powered;
        self.line_meta = LineMeta {
            expected_ticks: state.expected_line_ticks,
            raster: state.raster,
            visible: state.visible,
        };
        if state.sleeping {
            self.active_sleep = Some(ActiveSleep {
                start_tick: at_cut.edge,
                scb: state.scb,
                sprsys: state.sprsys,
                pc: state.pc,
                start_line: 0,
                start_line_tick: 0,
                raster: state.raster,
                visible: state.visible,
                total_ticks: 0,
                lcd_dma_ticks: 0,
                handshake_ticks: 0,
            });
        }
    }

    #[must_use]
    pub(crate) fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub(crate) fn rewind(&mut self, len: usize) {
        self.pending.truncate(len);
    }

    pub(crate) fn discard(&mut self) {
        self.pending.clear();
    }

    fn stage(&mut self, fact: Fact) {
        if self.pending.len() < MAX_PENDING_FACTS {
            self.pending.push(fact);
        }
    }

    pub(crate) fn stage_insn(&mut self, pc: u16) {
        self.stage(Fact::Insn { pc });
    }

    #[allow(clippy::too_many_arguments)] // Flat fields of `top_bus::Event::Cycle`.
    pub(crate) fn stage_cpu_cycle(
        &mut self,
        request: u64,
        grant: u64,
        effect: u64,
        end: u64,
        target: u16,
        kind: CycleKind,
        addr: u16,
        data: u8,
    ) {
        self.stage(Fact::CpuCycle {
            request,
            grant,
            effect,
            end,
            target,
            kind,
            addr,
            data,
        });
    }

    pub(crate) fn stage_bus_apply(&mut self, event: &Apply) {
        match event.order {
            trace::LINE_START => {
                let [raster, _visible_lines, visible, _field_edge] = event.written.to_le_bytes();
                self.stage(Fact::LineStart {
                    at: event.at.edge,
                    expected_ticks: event.addr,
                    raster,
                    visible: visible != 0,
                });
            }
            trace::BUS_CLAIM => {
                let dma_addr = u16::try_from(event.addr & 0xffff).expect("masked Lynx DMA address");
                let lcd_dma = (event.addr >> 16) != 0;
                let stall_start = event.at.edge.saturating_add(u64::from(event.written));
                let [ticks, _raster, during_sleep, _] = event.sampled.to_le_bytes();
                self.stage(Fact::BusClaim {
                    at: event.at.edge,
                    stall_start,
                    ticks,
                    lcd_dma,
                    dma_addr,
                    during_sleep: during_sleep != 0,
                });
            }
            trace::SLEEP_ENTER => {
                self.stage(Fact::SleepEnter {
                    at: event.at.edge,
                    scb: u16::try_from(event.addr & 0xffff).expect("masked SCB address"),
                    sprsys: u8::try_from(event.written & 0xff).expect("masked SPRSYS"),
                });
            }
            trace::SUZY_LCD_GRANT => {
                self.stage(Fact::SuzyLcdGrant {
                    at: event.at.edge,
                    total_stolen: event.written,
                    granted: event.sampled,
                });
            }
            trace::POWER_CHANGE => {
                self.stage(Fact::PowerChange {
                    at: event.at.edge,
                    powered: event.written != 0,
                });
            }
            _ => {}
        }
    }

    pub(crate) fn stage_irq_apply(&mut self, event: &Apply) {
        let [newly_latched, software, ..] = event.sampled.to_le_bytes();
        self.stage(Fact::TimerIrq {
            at: event.at.edge,
            sources: event.order,
            pending: u8::try_from(event.addr & 0xff).expect("masked INTSET"),
            enabled_mask: u8::try_from(event.written & 0xff).expect("masked IRQ mask"),
            newly_latched,
            software: software != 0,
        });
    }

    pub(crate) fn stage_suzy_done(&mut self, event: &Apply) {
        self.stage(Fact::SuzyDone {
            at: event.at.edge,
            scb: u16::try_from(event.addr & 0xffff).expect("masked SCB address"),
            sprsys: u8::try_from(event.written & 0xff).expect("masked SPRSYS"),
        });
    }

    pub(crate) fn stage_irq_wake(&mut self, event: &Apply) {
        self.stage(Fact::IrqWake {
            at: event.at.edge,
            pending: u8::try_from(event.written & 0xff).expect("masked IRQ pending"),
        });
    }

    /// Fold one retained pass `[from, cut)` into the open frame and budget model.
    #[allow(clippy::too_many_lines)] // Sweep-line commit across all hardware fact kinds.
    pub(crate) fn commit_pass(&mut self, from: Time, cut: Time, tail: LynxTailState) {
        if cut.edge <= from.edge {
            self.pending.clear();
            return;
        }

        if let Some(last_cut) = self.last_observed_cut
            && last_cut != from
        {
            self.open = None;
            self.open_started_at_boundary = false;
            self.active_sleep = None;
            self.suzy_dma_rem = 0;
            self.suzy_handshake_rem = 0;
            self.awake_claims.clear();
            self.gaps = self.gaps.saturating_add(1);
        }
        self.last_observed_cut = Some(cut);
        self.cursor = from.edge;

        if self.open.is_none() {
            let mut frame = StoredFrame {
                frame_index: None,
                start: from,
                end: cut,
                complete: self.open_started_at_boundary,
                budget: LynxFrameBudget::default(),
                events: Vec::new(),
                lines: Vec::new(),
                lost: 0,
            };
            frame.lines.push(LynxLineTimeline {
                line: 0,
                raster: self.line_meta.raster,
                visible: self.line_meta.visible,
                start_tick: from.edge,
                duration_ticks: 0,
                expected_ticks: self.line_meta.expected_ticks,
                complete: false,
                ..LynxLineTimeline::default()
            });
            if let Some(sleep) = &mut self.active_sleep {
                sleep.start_tick = from.edge;
                sleep.start_line = 0;
                sleep.start_line_tick = 0;
                sleep.raster = self.line_meta.raster;
                sleep.visible = self.line_meta.visible;
                sleep.total_ticks = 0;
                sleep.lcd_dma_ticks = 0;
                sleep.handshake_ticks = 0;
                frame.budget.sleep_intervals = frame.budget.sleep_intervals.saturating_add(1);
            }
            self.open = Some(frame);
        } else if let Some(frame) = &mut self.open {
            frame.end = cut;
        }

        let mut pending = core::mem::take(&mut self.pending);
        let mut cpu_cycles: Vec<(u64, u64)> = Vec::new();
        for &fact in &pending {
            if let Fact::CpuCycle { grant, end, .. } = fact {
                let mut s = grant.max(from.edge);
                let e = end.min(cut.edge);
                if let Some(&(_, prev_e)) = cpu_cycles.last() {
                    s = s.max(prev_e);
                }
                if s < e {
                    cpu_cycles.push((s, e));
                }
            }
        }
        if let Some(grant) = tail.in_flight_grant {
            let mut s = grant.max(from.edge);
            if let Some(&(_, prev_e)) = cpu_cycles.last() {
                s = s.max(prev_e);
            }
            if s < cut.edge {
                cpu_cycles.push((s, cut.edge));
            }
        }

        let mut cpu_idx = 0usize;
        for fact in pending.drain(..) {
            match fact {
                Fact::Insn { pc } => {
                    self.current_pc = pc;
                }
                Fact::LineStart {
                    at,
                    expected_ticks,
                    raster,
                    visible,
                } => {
                    if at >= cut.edge {
                        continue;
                    }
                    self.advance_cursor(at, &cpu_cycles, &mut cpu_idx);
                    self.line_meta = LineMeta {
                        expected_ticks: if expected_ticks == 0 {
                            LYNX_NOMINAL_LINE_TICKS
                        } else {
                            expected_ticks
                        },
                        raster,
                        visible,
                    };
                    self.open_next_line(at);
                }
                Fact::TimerIrq {
                    at,
                    sources,
                    pending: pending_mask,
                    enabled_mask,
                    newly_latched,
                    software,
                } => {
                    if at >= cut.edge {
                        continue;
                    }
                    self.advance_cursor(at, &cpu_cycles, &mut cpu_idx);
                    if let Some(frame) = &mut self.open {
                        for bit in 0..8usize {
                            if (sources & (1_u8 << bit)) != 0 {
                                frame.budget.irq_counts[bit] =
                                    frame.budget.irq_counts[bit].saturating_add(1);
                            }
                        }
                    }
                    self.push_event(
                        at,
                        self.current_pc,
                        LynxEventKind::TimerIrq {
                            sources,
                            enabled_mask,
                            newly_latched,
                            pending: pending_mask,
                            software,
                            woke_cpu: false,
                        },
                    );
                }
                Fact::BusClaim {
                    at,
                    stall_start,
                    ticks,
                    lcd_dma,
                    dma_addr,
                    during_sleep,
                } => {
                    if at >= cut.edge {
                        continue;
                    }
                    self.advance_cursor(at, &cpu_cycles, &mut cpu_idx);
                    let stall_end = stall_start.saturating_add(u64::from(ticks));
                    self.awake_claims.push_back(BusClaimWindow {
                        start: stall_start,
                        end: stall_end,
                        lcd_dma,
                    });
                    if let Some(frame) = &mut self.open {
                        if lcd_dma {
                            frame.budget.lcd_dma_bursts =
                                frame.budget.lcd_dma_bursts.saturating_add(1);
                        } else {
                            frame.budget.refresh_count =
                                frame.budget.refresh_count.saturating_add(1);
                        }
                    }
                    let kind = if lcd_dma {
                        LynxEventKind::LcdDma {
                            dma_addr,
                            duration_ticks: u16::from(ticks),
                            during_sleep,
                        }
                    } else {
                        LynxEventKind::DramRefresh {
                            duration_ticks: u16::from(ticks),
                            during_sleep,
                        }
                    };
                    self.push_event(at, self.current_pc, kind);
                }
                Fact::IrqWake { at, pending: mask } => {
                    if at >= cut.edge {
                        continue;
                    }
                    self.advance_cursor(at, &cpu_cycles, &mut cpu_idx);
                    if let Some(frame) = &mut self.open
                        && let Some(last) = frame.events.last_mut()
                        && last.tick == at
                        && let LynxEventKind::TimerIrq { woke_cpu, .. } = &mut last.kind
                    {
                        *woke_cpu = true;
                    }
                    self.close_active_sleep(LynxSleepWakeReason::Irq { pending: mask }, false);
                }
                Fact::CpuCycle {
                    request,
                    grant,
                    effect,
                    end,
                    target,
                    kind,
                    addr,
                    data,
                } => {
                    if effect >= cut.edge {
                        continue;
                    }
                    if matches!(
                        target,
                        trace::TARGET_MIKEY | trace::TARGET_SUZY | trace::TARGET_MAP
                    ) {
                        self.advance_cursor(effect, &cpu_cycles, &mut cpu_idx);
                        let wait_ticks =
                            u16::try_from(grant.saturating_sub(request)).unwrap_or(u16::MAX);
                        let duration_ticks =
                            u16::try_from(end.saturating_sub(grant)).unwrap_or(u16::MAX);
                        self.push_event(
                            effect,
                            self.current_pc,
                            LynxEventKind::RegisterAccess {
                                address: addr,
                                value: data,
                                write: kind.is_write(),
                                wait_ticks,
                                duration_ticks,
                            },
                        );
                    }
                }
                Fact::SleepEnter { at, scb, sprsys } => {
                    let sleep_start = at.saturating_add(1).min(cut.edge);
                    self.advance_cursor(sleep_start, &cpu_cycles, &mut cpu_idx);
                    let (start_line, start_line_tick, raster, visible) =
                        self.current_line_coords(sleep_start);
                    if let Some(frame) = &mut self.open {
                        frame.budget.sleep_intervals =
                            frame.budget.sleep_intervals.saturating_add(1);
                    }
                    self.active_sleep = Some(ActiveSleep {
                        start_tick: sleep_start,
                        scb,
                        sprsys,
                        pc: self.current_pc,
                        start_line,
                        start_line_tick,
                        raster,
                        visible,
                        total_ticks: 0,
                        lcd_dma_ticks: 0,
                        handshake_ticks: 0,
                    });
                }
                Fact::SuzyLcdGrant {
                    at,
                    total_stolen,
                    granted,
                } => {
                    if at >= cut.edge {
                        continue;
                    }
                    self.advance_cursor(at, &cpu_cycles, &mut cpu_idx);
                    self.suzy_dma_rem = granted;
                    self.suzy_handshake_rem = total_stolen.saturating_sub(granted);
                }
                Fact::SuzyDone { at, scb, sprsys } => {
                    let sleep_end = at.saturating_add(1).min(cut.edge);
                    self.advance_cursor(sleep_end, &cpu_cycles, &mut cpu_idx);
                    if let Some(sleep) = &mut self.active_sleep {
                        sleep.scb = scb;
                        sleep.sprsys = sprsys;
                    }
                    self.close_active_sleep(LynxSleepWakeReason::SuzyDone, true);
                    self.suzy_dma_rem = 0;
                    self.suzy_handshake_rem = 0;
                }
                Fact::PowerChange { at, powered } => {
                    let effective = at.saturating_add(1).min(cut.edge);
                    self.advance_cursor(effective, &cpu_cycles, &mut cpu_idx);
                    self.powered = powered;
                }
            }
        }
        self.advance_cursor(cut.edge, &cpu_cycles, &mut cpu_idx);
        self.current_pc = tail.pc;
        self.powered = tail.powered;
        self.pending = pending;
    }

    /// Seal the open frame at logical field boundary `sequence` and `end`.
    pub(crate) fn finish_frame(&mut self, sequence: u64, end: Time) {
        let Some(mut frame) = self.open.take() else {
            self.open_started_at_boundary = true;
            return;
        };
        if frame.end != end {
            self.open = Some(frame);
            return;
        }
        if let Some(last_line) = frame.lines.last_mut() {
            last_line.complete = true;
        }
        if let Some(sleep) = self.active_sleep {
            let mut seq = self.next_seq;
            push_sleep_events(
                &mut frame,
                &mut seq,
                sleep,
                LynxSleepWakeReason::Open,
                false,
            );
            self.next_seq = seq;
        }
        frame.events.sort_by_key(|ev| (ev.tick, ev.seq));
        frame.frame_index = Some(sequence);
        if self.frames.len() >= MAX_LYNX_EVENT_FRAMES {
            let _ = self.frames.pop_front();
            self.evicted_frames = self.evicted_frames.saturating_add(1);
        }
        self.frames.push_back(frame);
        self.open_started_at_boundary = true;
    }

    /// Build an owned snapshot of finalized frames and any live open partial frame.
    #[must_use]
    pub(crate) fn view(&self, cut: Time) -> LynxEventsView {
        let mut frames = Vec::with_capacity(self.frames.len() + usize::from(self.open.is_some()));
        for stored in &self.frames {
            frames.push(LynxEventFrame {
                frame_index: stored.frame_index,
                start: stored.start,
                end: stored.end,
                complete: stored.complete,
                budget: stored.budget,
                events: stored.events.clone(),
                lines: stored.lines.clone(),
                lost: stored.lost,
            });
        }
        if let Some(open) = &self.open {
            let mut events = open.events.clone();
            if let Some(sleep) = self.active_sleep
                && sleep.total_ticks > 0
            {
                let mut synth_seq = self.next_seq;
                let (sleep_ev, suzy_ev) =
                    build_sleep_events(&mut synth_seq, sleep, LynxSleepWakeReason::Open, false);
                events.push(sleep_ev);
                events.push(suzy_ev);
            }
            events.sort_by_key(|ev| (ev.tick, ev.seq));
            frames.push(LynxEventFrame {
                frame_index: None,
                start: open.start,
                end: open.end,
                complete: false,
                budget: open.budget,
                events,
                lines: open.lines.clone(),
                lost: open.lost,
            });
        }
        LynxEventsView {
            epoch: self.epoch,
            cut,
            frames,
            evicted_frames: self.evicted_frames,
            gaps: self.gaps,
        }
    }

    fn open_next_line(&mut self, at: u64) {
        let Some(frame) = &mut self.open else {
            return;
        };
        if let Some(last) = frame.lines.last_mut() {
            if last.duration_ticks == 0 && last.start_tick == at {
                last.raster = self.line_meta.raster;
                last.visible = self.line_meta.visible;
                last.expected_ticks = self.line_meta.expected_ticks;
                if let Some(sleep) = &mut self.active_sleep
                    && sleep.total_ticks == 0
                    && sleep.start_tick == at
                {
                    sleep.start_line = last.line;
                    sleep.start_line_tick = 0;
                    sleep.raster = last.raster;
                    sleep.visible = last.visible;
                }
                return;
            }
            last.complete = true;
        }
        if frame.lines.len() >= MAX_FRAME_LINES {
            return;
        }
        let next_line = u16::try_from(frame.lines.len()).unwrap_or(u16::MAX);
        frame.lines.push(LynxLineTimeline {
            line: next_line,
            raster: self.line_meta.raster,
            visible: self.line_meta.visible,
            start_tick: at,
            duration_ticks: 0,
            expected_ticks: self.line_meta.expected_ticks,
            complete: false,
            ..LynxLineTimeline::default()
        });
        if let Some(sleep) = &mut self.active_sleep
            && sleep.total_ticks == 0
            && sleep.start_tick == at
        {
            sleep.start_line = next_line;
            sleep.start_line_tick = 0;
            sleep.raster = self.line_meta.raster;
            sleep.visible = self.line_meta.visible;
        }
    }

    fn current_line_coords(&self, tick: u64) -> (u16, u32, u8, bool) {
        if let Some(frame) = &self.open
            && let Some(line) = frame.lines.last()
        {
            let offset = u32::try_from(tick.saturating_sub(line.start_tick)).unwrap_or(u32::MAX);
            return (line.line, offset, line.raster, line.visible);
        }
        (0, 0, self.line_meta.raster, self.line_meta.visible)
    }

    fn push_event(&mut self, tick: u64, pc: u16, kind: LynxEventKind) {
        let (line, line_tick, raster, visible) = self.current_line_coords(tick);
        let Some(frame) = &mut self.open else {
            return;
        };
        if frame.events.len() < MAX_LYNX_FRAME_EVENTS {
            let seq = self.next_seq;
            self.next_seq = seq.wrapping_add(1);
            frame.events.push(LynxFrameEvent {
                seq,
                tick,
                line,
                line_tick,
                raster,
                visible,
                pc,
                kind,
            });
        } else {
            frame.lost = frame.lost.saturating_add(1);
        }
    }

    fn close_active_sleep(&mut self, wake: LynxSleepWakeReason, completed: bool) {
        let Some(sleep) = self.active_sleep.take() else {
            return;
        };
        let Some(frame) = &mut self.open else {
            return;
        };
        let mut seq = self.next_seq;
        push_sleep_events(frame, &mut seq, sleep, wake, completed);
        self.next_seq = seq;
    }

    fn advance_cursor(&mut self, target: u64, cpu_cycles: &[(u64, u64)], cpu_idx: &mut usize) {
        let mut t = self.cursor;
        while t < target {
            if self.active_sleep.is_some() {
                let len32 = u32::try_from(target - t).unwrap_or(u32::MAX);
                if self.suzy_dma_rem > 0 {
                    let take = len32.min(self.suzy_dma_rem);
                    self.suzy_dma_rem -= take;
                    self.credit_ticks(t, take, LynxBusOwner::LcdDma, true, false, true);
                    if let Some(sleep) = &mut self.active_sleep {
                        sleep.total_ticks = sleep.total_ticks.saturating_add(take);
                        sleep.lcd_dma_ticks = sleep.lcd_dma_ticks.saturating_add(take);
                    }
                    t += u64::from(take);
                } else if self.suzy_handshake_rem > 0 {
                    let take = len32.min(self.suzy_handshake_rem);
                    self.suzy_handshake_rem -= take;
                    self.credit_ticks(t, take, LynxBusOwner::Suzy, true, true, false);
                    if let Some(sleep) = &mut self.active_sleep {
                        sleep.total_ticks = sleep.total_ticks.saturating_add(take);
                        sleep.handshake_ticks = sleep.handshake_ticks.saturating_add(take);
                    }
                    t += u64::from(take);
                } else {
                    self.credit_ticks(t, len32, LynxBusOwner::Suzy, true, false, false);
                    if let Some(sleep) = &mut self.active_sleep {
                        sleep.total_ticks = sleep.total_ticks.saturating_add(len32);
                    }
                    t += u64::from(len32);
                }
                continue;
            }

            while *cpu_idx < cpu_cycles.len() && cpu_cycles[*cpu_idx].1 <= t {
                *cpu_idx += 1;
            }
            while self.awake_claims.front().is_some_and(|w| w.end <= t) {
                let _ = self.awake_claims.pop_front();
            }

            if let Some(&(cs, ce)) = cpu_cycles.get(*cpu_idx)
                && cs <= t
            {
                let seg_end = ce.min(target);
                let take = u32::try_from(seg_end - t).unwrap_or(u32::MAX);
                self.credit_ticks(t, take, LynxBusOwner::Cpu, false, false, false);
                t += u64::from(take);
                continue;
            }

            let next_cpu = cpu_cycles
                .get(*cpu_idx)
                .map_or(target, |&(cs, _)| cs.min(target));

            if self.powered
                && let Some(claim) = self.awake_claims.front().copied()
                && claim.start <= t
            {
                let seg_end = claim.end.min(next_cpu).min(target);
                if seg_end > t {
                    let take = u32::try_from(seg_end - t).unwrap_or(u32::MAX);
                    let owner = if claim.lcd_dma {
                        LynxBusOwner::LcdDma
                    } else {
                        LynxBusOwner::Refresh
                    };
                    self.credit_ticks(t, take, owner, false, false, false);
                    t += u64::from(take);
                    continue;
                }
            }

            let next_claim = if self.powered {
                self.awake_claims
                    .front()
                    .map_or(target, |w| w.start.min(target))
            } else {
                target
            };
            let seg_end = next_cpu.min(next_claim).min(target).max(t + 1).min(target);
            let take = u32::try_from(seg_end - t).unwrap_or(u32::MAX);
            self.credit_ticks(t, take, LynxBusOwner::Idle, false, false, false);
            t += u64::from(take);
        }
        self.cursor = t;
    }

    #[allow(clippy::fn_params_excessive_bools)] // Private tick accounting helper.
    fn credit_ticks(
        &mut self,
        start_tick: u64,
        ticks: u32,
        owner: LynxBusOwner,
        cpu_sleeping: bool,
        suzy_handshake: bool,
        suzy_lcd_dma: bool,
    ) {
        if ticks == 0 {
            return;
        }
        let Some(frame) = &mut self.open else {
            return;
        };
        let ticks64 = u64::from(ticks);
        let budget = &mut frame.budget;
        budget.total_ticks = budget.total_ticks.saturating_add(ticks64);
        match owner {
            LynxBusOwner::Cpu => budget.cpu_ticks = budget.cpu_ticks.saturating_add(ticks64),
            LynxBusOwner::Suzy => budget.suzy_ticks = budget.suzy_ticks.saturating_add(ticks64),
            LynxBusOwner::LcdDma => {
                budget.lcd_dma_ticks = budget.lcd_dma_ticks.saturating_add(ticks64);
            }
            LynxBusOwner::Refresh => {
                budget.refresh_ticks = budget.refresh_ticks.saturating_add(ticks64);
            }
            LynxBusOwner::Idle => budget.idle_ticks = budget.idle_ticks.saturating_add(ticks64),
        }
        if cpu_sleeping {
            budget.cpu_sleep_ticks = budget.cpu_sleep_ticks.saturating_add(ticks64);
        } else {
            budget.cpu_awake_ticks = budget.cpu_awake_ticks.saturating_add(ticks64);
            if matches!(owner, LynxBusOwner::LcdDma | LynxBusOwner::Refresh) {
                budget.cpu_stalled_ticks = budget.cpu_stalled_ticks.saturating_add(ticks64);
            }
        }
        if suzy_handshake {
            budget.suzy_dma_handshake_ticks =
                budget.suzy_dma_handshake_ticks.saturating_add(ticks64);
        }
        if suzy_lcd_dma {
            budget.suzy_lcd_dma_ticks = budget.suzy_lcd_dma_ticks.saturating_add(ticks64);
        }

        if let Some(line) = frame.lines.last_mut() {
            let span_start = u32::try_from(start_tick.saturating_sub(line.start_tick))
                .unwrap_or(line.duration_ticks);
            line.duration_ticks = line.duration_ticks.saturating_add(ticks);
            match owner {
                LynxBusOwner::Cpu => line.cpu_ticks = line.cpu_ticks.saturating_add(ticks),
                LynxBusOwner::Suzy => line.suzy_ticks = line.suzy_ticks.saturating_add(ticks),
                LynxBusOwner::LcdDma => {
                    line.lcd_dma_ticks = line.lcd_dma_ticks.saturating_add(ticks);
                }
                LynxBusOwner::Refresh => {
                    line.refresh_ticks = line.refresh_ticks.saturating_add(ticks);
                }
                LynxBusOwner::Idle => line.idle_ticks = line.idle_ticks.saturating_add(ticks),
            }
            if cpu_sleeping {
                line.cpu_sleep_ticks = line.cpu_sleep_ticks.saturating_add(ticks);
            }
            if let Some(prev) = line.spans.last_mut()
                && prev.owner == owner
                && prev.cpu_sleeping == cpu_sleeping
                && prev.start_tick.saturating_add(prev.duration_ticks) == span_start
            {
                prev.duration_ticks = prev.duration_ticks.saturating_add(ticks);
            } else if line.spans.len() < MAX_LYNX_LINE_SPANS {
                line.spans.push(LynxBusSpan {
                    start_tick: span_start,
                    duration_ticks: ticks,
                    owner,
                    cpu_sleeping,
                });
            }
        }
    }
}

fn build_sleep_events(
    next_seq: &mut u64,
    sleep: ActiveSleep,
    wake: LynxSleepWakeReason,
    completed: bool,
) -> (LynxFrameEvent, LynxFrameEvent) {
    let sleep_seq = *next_seq;
    *next_seq = sleep_seq.wrapping_add(1);
    let suzy_seq = *next_seq;
    *next_seq = suzy_seq.wrapping_add(1);
    let sleep_ev = LynxFrameEvent {
        seq: sleep_seq,
        tick: sleep.start_tick,
        line: sleep.start_line,
        line_tick: sleep.start_line_tick,
        raster: sleep.raster,
        visible: sleep.visible,
        pc: sleep.pc,
        kind: LynxEventKind::CpuSleep {
            scb: sleep.scb,
            duration_ticks: sleep.total_ticks,
            wake,
        },
    };
    let suzy_ev = LynxFrameEvent {
        seq: suzy_seq,
        tick: sleep.start_tick,
        line: sleep.start_line,
        line_tick: sleep.start_line_tick,
        raster: sleep.raster,
        visible: sleep.visible,
        pc: sleep.pc,
        kind: LynxEventKind::SuzyRun {
            scb: sleep.scb,
            sprsys: sleep.sprsys,
            duration_ticks: sleep.total_ticks.saturating_sub(sleep.lcd_dma_ticks),
            lcd_dma_ticks: sleep.lcd_dma_ticks,
            handshake_ticks: sleep.handshake_ticks,
            completed,
        },
    };
    (sleep_ev, suzy_ev)
}

fn push_sleep_events(
    frame: &mut StoredFrame,
    next_seq: &mut u64,
    sleep: ActiveSleep,
    wake: LynxSleepWakeReason,
    completed: bool,
) {
    let (sleep_ev, suzy_ev) = build_sleep_events(next_seq, sleep, wake, completed);
    for ev in [sleep_ev, suzy_ev] {
        if frame.events.len() < MAX_LYNX_FRAME_EVENTS {
            frame.events.push(ev);
        } else {
            frame.lost = frame.lost.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tail(pc: u16) -> LynxTailState {
        LynxTailState {
            in_flight_grant: None,
            sleeping: false,
            powered: true,
            visible: true,
            raster: 0,
            expected_line_ticks: LYNX_NOMINAL_LINE_TICKS,
            pc,
            scb: 0,
            sprsys: 0,
        }
    }

    #[test]
    fn collector_accounts_cpu_suzy_dma_refresh_and_evictions() {
        let mut col = LynxEventsCollector::new(1, Time::lynx(0), tail(0x0200));

        // Frame 1: 100 ticks = 20 CPU + 28 LCD DMA + 4 Refresh + 48 Suzy (sleeping).
        col.stage_insn(0x0200);
        col.stage_cpu_cycle(
            0,
            0,
            19,
            20,
            trace::TARGET_MIKEY,
            CycleKind::Write,
            0xfd91,
            0,
        );
        col.stage(Fact::BusClaim {
            at: 20,
            stall_start: 20,
            ticks: 28,
            lcd_dma: true,
            dma_addr: 0x2000,
            during_sleep: false,
        });
        col.stage(Fact::BusClaim {
            at: 48,
            stall_start: 48,
            ticks: 4,
            lcd_dma: false,
            dma_addr: 0x2000,
            during_sleep: false,
        });
        col.stage(Fact::SleepEnter {
            at: 51,
            scb: 0x1000,
            sprsys: 1,
        });
        col.stage(Fact::SuzyDone {
            at: 99,
            scb: 0x1000,
            sprsys: 0,
        });

        col.commit_pass(Time::lynx(0), Time::lynx(100), tail(0x0203));
        col.finish_frame(1, Time::lynx(100));

        let view = col.view(Time::lynx(100));
        assert_eq!(view.frames.len(), 1);
        let budget = view.frames[0].budget;
        assert!(budget.is_balanced());
        assert_eq!(budget.total_ticks, 100);
        assert_eq!(budget.cpu_ticks, 20);
        assert_eq!(budget.lcd_dma_ticks, 28);
        assert_eq!(budget.refresh_ticks, 4);
        assert_eq!(budget.suzy_ticks, 48);
        assert_eq!(budget.cpu_sleep_ticks, 48);
        assert_eq!(budget.cpu_stalled_ticks, 32);
        assert_eq!(budget.idle_ticks, 0);

        // Two more frames trigger eviction of frame 1.
        for idx in 2..=3u64 {
            let start = Time::lynx((idx - 1) * 100);
            let end = Time::lynx(idx * 100);
            col.stage_cpu_cycle(
                start.edge,
                start.edge,
                end.edge - 1,
                end.edge,
                trace::TARGET_RAM,
                CycleKind::Fetch,
                0x0200,
                0xea,
            );
            col.commit_pass(start, end, tail(0x0200));
            col.finish_frame(idx, end);
        }
        let after = col.view(Time::lynx(300));
        assert_eq!(after.frames.len(), MAX_LYNX_EVENT_FRAMES);
        assert_eq!(after.evicted_frames, 1);
        assert_eq!(after.frames[0].frame_index, Some(2));
        assert_eq!(after.frames[1].frame_index, Some(3));
    }
}
