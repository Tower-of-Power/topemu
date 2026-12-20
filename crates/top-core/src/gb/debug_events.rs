// SPDX-License-Identifier: MPL-2.0
//! Opt-in Game Boy / Game Boy Color frame event and per-line PPU Mode-3
//! penalty collector inside `top-core` (`#828`).
//!
//! # Contract
//!
//! - **Zero overhead when disabled**: all hooks in `Machine::advance_observed`
//!   are gated behind `const DEBUG: bool` and [`super::GbCollectorFlags::FRAME_EVENTS`].
//! - **Observation only**: never mutates guest memory, registers, timings, or
//!   canonical A/V digests, and is never serialized into savestates.
//! - **Exact ADR-0013 rewind**: event and line buffers are strictly append-only
//!   during a pass; all scalar tracking state is `Copy` inside [`GbEventCollectorMark`],
//!   so rollback restores the collector bit-for-bit.

use alloc::vec::Vec;
use top_gb_ppu::{GbPpu, ObjServicePhase};
use top_sm83::{Kind, Proposal};
use top_time::GbTimebase;

use super::{ArbitrationStrobe, Bus, CpuAccessDecision, GbBankedAddress, GbDmaState, bus_of};

/// Hard cap on raw events buffered per retained pass before draining to the session.
pub const MAX_RAW_FRAME_EVENTS: usize = 32_768;
/// Hard cap on completed scanlines buffered per pass before draining to the session.
pub const MAX_RAW_PASS_LINES: usize = 512;
/// Nominal Mode-3 length in dots with `SCX & 7 == 0`, no window, and no sprites.
const BASE_MODE3_DOTS: u16 = 172;

/// Bit flags for raw `STAT` / `VBlank` source events (mirrors `top_host_api::gb_stat_source`).
pub mod gb_raw_stat_source {
    pub const HBLANK: u8 = 1 << 0;
    pub const VBLANK: u8 = 1 << 1;
    pub const OAM: u8 = 1 << 2;
    pub const LYC: u8 = 1 << 3;
    pub const DMG_WRITE_BUG: u8 = 1 << 4;
    pub const VBLANK_IRQ: u8 = 1 << 5;
}

/// Blocked CPU memory target recorded by [`GbEventCollector`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbRawBlockedTarget {
    Vram,
    Oam,
}

/// Hardware arbitration cause of a blocked CPU access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbRawBlockReason {
    Ppu,
    OamDma,
    PpuAndOamDma,
}

/// One raw frame-grid event recorded by [`GbEventCollector`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbRawEventKind {
    IoWrite {
        address: u16,
        value: u8,
    },
    BlockedAccess {
        target: GbRawBlockedTarget,
        address: u16,
        write: bool,
        value: u8,
        reason: GbRawBlockReason,
        ppu_mode: u8,
    },
    StatSource {
        sources: u8,
        enabled_mask: u8,
        irq_fired: bool,
        blocked_by_wire: bool,
        ly: u8,
        lyc: u8,
    },
    OamDma {
        source_page: u8,
        bytes: u16,
        duration_dots: u16,
        completed: bool,
        restarted: bool,
    },
    HdmaBlock {
        src: u16,
        dst: u16,
        vbk: u8,
        bytes: u16,
        duration_dots: u16,
        completed: bool,
    },
    Gdma {
        src: u16,
        dst: u16,
        vbk: u8,
        blocks: u16,
        bytes: u16,
        duration_dots: u16,
        completed: bool,
    },
}

/// One raw timestamped event positioned on the 456 × 154 frame grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbRawEvent {
    pub tick: u64,
    pub line: u8,
    pub dot: u16,
    pub lcd_enabled: bool,
    pub pc: u16,
    pub bank: u16,
    pub kind: GbRawEventKind,
}

/// Raw per-line Mode-3 penalty breakdown attributed directly from pixel-FIFO transitions.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbRawMode3Penalties {
    pub scx_dots: u16,
    pub window_dots: u16,
    pub sprite_dots: u16,
    pub other_dots: u16,
    pub window_triggers: u8,
    pub sprites_selected: u8,
    pub sprites_fetched: u8,
    pub scx_at_start: u8,
}

/// Raw per-line PPU mode durations and Mode-3 growth penalties.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbRawLine {
    pub line: u8,
    pub total_dots: u16,
    pub mode2_start: u16,
    pub mode2_dots: u16,
    pub mode3_start: u16,
    pub mode3_dots: u16,
    pub mode0_dots: u16,
    pub mode1_dots: u16,
    pub lcd_enabled: bool,
    pub complete: bool,
    pub first_line_after_lcd_on: bool,
    pub penalties: GbRawMode3Penalties,
}

/// In-progress OAM DMA transfer tracked across M-cycles for rewind-safe span reporting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbActiveOamDma {
    pub start_tick: u64,
    pub start_line: u8,
    pub start_dot: u16,
    pub lcd_enabled: bool,
    pub pc: u16,
    pub bank: u16,
    pub source_page: u8,
    pub bytes: u16,
    pub restarted: bool,
}

/// In-progress CGB GDMA or HDMA burst tracked across dots for rewind-safe span reporting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbActiveVramDma {
    pub start_tick: u64,
    pub start_line: u8,
    pub start_dot: u16,
    pub lcd_enabled: bool,
    pub pc: u16,
    pub bank: u16,
    pub is_hdma: bool,
    pub src: u16,
    pub dst: u16,
    pub vbk: u8,
    pub blocks: u16,
    pub bytes: u16,
}

/// Snapshot drained out of [`GbEventCollector`] by the session after each retained pass.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GbDrainedFrameEvents {
    pub events: Vec<GbRawEvent>,
    pub dropped_events: u64,
    pub lines: Vec<GbRawLine>,
    pub open_line: Option<GbRawLine>,
    pub active_oam_dma: Option<GbActiveOamDma>,
    pub active_vram_dma: Option<GbActiveVramDma>,
}

const PRE_FIRST_LINE: u8 = 1 << 0;
const PRE_MODE3_ACTIVE: u8 = 1 << 1;
const PRE_MODE3_WINDOW: u8 = 1 << 2;
const PRE_MODE3_WX0_STALL: u8 = 1 << 3;

/// Pre-step PPU snapshot taken immediately before `GbPpu::step_dot` when capture is active.
#[derive(Clone, Copy, Debug)]
pub(super) struct GbPpuDotPre {
    line: u8,
    dot: u16,
    line_dots: u16,
    scx: u8,
    mode3_lead_in: u8,
    mode3_cursor: i16,
    mode3_obj_phase: ObjServicePhase,
    flags: u8,
}

impl GbPpuDotPre {
    #[must_use]
    pub(super) const fn sample(ppu: &GbPpu) -> Self {
        let mut flags = 0u8;
        if ppu.first_line_after_enable() {
            flags |= PRE_FIRST_LINE;
        }
        if ppu.mode3.active {
            flags |= PRE_MODE3_ACTIVE;
        }
        if ppu.mode3.window_active {
            flags |= PRE_MODE3_WINDOW;
        }
        if ppu.mode3.wx0_stall_pending {
            flags |= PRE_MODE3_WX0_STALL;
        }
        Self {
            line: ppu.line,
            dot: ppu.dot,
            line_dots: ppu.line_dots(),
            scx: ppu.scx,
            mode3_lead_in: ppu.mode3.lead_in,
            mode3_cursor: ppu.mode3.cursor,
            mode3_obj_phase: ppu.mode3.obj_phase,
            flags,
        }
    }

    const fn first_line_after_enable(self) -> bool {
        (self.flags & PRE_FIRST_LINE) != 0
    }

    const fn mode3_active(self) -> bool {
        (self.flags & PRE_MODE3_ACTIVE) != 0
    }

    const fn mode3_window_active(self) -> bool {
        (self.flags & PRE_MODE3_WINDOW) != 0
    }

    const fn mode3_wx0_stall(self) -> bool {
        (self.flags & PRE_MODE3_WX0_STALL) != 0
    }
}

/// Pre-flush `STAT` state captured right before `GbPpu::flush_irqs`.
#[derive(Clone, Copy, Debug)]
pub(super) struct GbStatPre {
    old_wire: bool,
    dmg_bug: bool,
}

impl GbStatPre {
    #[must_use]
    pub(super) const fn sample(ppu: &GbPpu) -> Self {
        Self {
            old_wire: ppu.stat_wire,
            dmg_bug: ppu.glitches.dmg_stat_bug_ticks > 0,
        }
    }
}

/// Pre-strobe beam coordinates captured right before `execute_bus_access`.
#[derive(Clone, Copy, Debug)]
pub(super) struct GbBeamSample {
    pub(super) line: u8,
    pub(super) dot: u16,
    pub(super) lcd_enabled: bool,
}

impl GbBeamSample {
    #[must_use]
    pub(super) const fn from_ppu(ppu: &GbPpu) -> Self {
        Self {
            line: ppu.line,
            dot: ppu.dot,
            lcd_enabled: ppu.lcd_enabled(),
        }
    }
}

/// Pre-M-cycle-end OAM DMA snapshot used to detect M2 starts, completions, and restarts.
#[derive(Clone, Copy, Debug)]
pub(super) struct GbOamDmaPre {
    pub(super) transferring: bool,
    pub(super) had_pending: bool,
}

impl GbOamDmaPre {
    #[must_use]
    pub(super) const fn sample(dma: &GbDmaState) -> Self {
        Self {
            transferring: dma.transferring,
            had_pending: dma.pending_page.is_some(),
        }
    }
}

/// Metadata supplied when a CGB GDMA/HDMA burst begins holding the CPU.
#[derive(Clone, Copy, Debug)]
pub(super) struct GbVramDmaBurstInfo {
    pub(super) tick: u64,
    pub(super) beam: GbBeamSample,
    pub(super) is_hdma: bool,
    pub(super) src: u16,
    pub(super) dst: u16,
    pub(super) vbk: u8,
    pub(super) blocks: u16,
    pub(super) fallback_pc: GbBankedAddress,
}

/// Exact rewind snapshot for [`GbEventCollector`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct GbEventCollectorMark {
    events_len: usize,
    dropped_events: u64,
    lines_len: usize,
    open_line: Option<GbRawLine>,
    current_insn: Option<GbBankedAddress>,
    last_dma_write_pc: Option<GbBankedAddress>,
    last_hdma_write_pc: Option<GbBankedAddress>,
    active_oam_dma: Option<GbActiveOamDma>,
    active_vram_dma: Option<GbActiveVramDma>,
    prev_stat_mask: u8,
    stat_seeded: bool,
    last_dot_at: Option<u64>,
    last_dot_beam: (u8, u16),
}

/// Non-generic, rewind-safe frame event and Mode-3 penalty collector owned by [`super::GbSharedObserver`].
#[derive(Debug, Default)]
pub(super) struct GbEventCollector {
    events: Vec<GbRawEvent>,
    dropped_events: u64,
    lines: Vec<GbRawLine>,
    open_line: Option<GbRawLine>,
    current_insn: Option<GbBankedAddress>,
    last_dma_write_pc: Option<GbBankedAddress>,
    last_hdma_write_pc: Option<GbBankedAddress>,
    active_oam_dma: Option<GbActiveOamDma>,
    active_vram_dma: Option<GbActiveVramDma>,
    prev_stat_mask: u8,
    stat_seeded: bool,
    last_dot_at: Option<u64>,
    last_dot_beam: (u8, u16),
}

impl GbEventCollector {
    pub(super) fn clear_all(&mut self) {
        self.events.clear();
        self.dropped_events = 0;
        self.lines.clear();
        self.open_line = None;
        self.current_insn = None;
        self.last_dma_write_pc = None;
        self.last_hdma_write_pc = None;
        self.active_oam_dma = None;
        self.active_vram_dma = None;
        self.prev_stat_mask = 0;
        self.stat_seeded = false;
        self.last_dot_at = None;
        self.last_dot_beam = (0, 0);
    }

    /// Drain completed events and scanlines accumulated since the last drain,
    /// while preserving in-progress scanline and DMA state across passes.
    pub(super) fn take_drained(&mut self) -> GbDrainedFrameEvents {
        GbDrainedFrameEvents {
            events: core::mem::take(&mut self.events),
            dropped_events: core::mem::take(&mut self.dropped_events),
            lines: core::mem::take(&mut self.lines),
            open_line: self.open_line,
            active_oam_dma: self.active_oam_dma,
            active_vram_dma: self.active_vram_dma,
        }
    }

    #[must_use]
    pub(super) const fn mark(&self) -> GbEventCollectorMark {
        GbEventCollectorMark {
            events_len: self.events.len(),
            dropped_events: self.dropped_events,
            lines_len: self.lines.len(),
            open_line: self.open_line,
            current_insn: self.current_insn,
            last_dma_write_pc: self.last_dma_write_pc,
            last_hdma_write_pc: self.last_hdma_write_pc,
            active_oam_dma: self.active_oam_dma,
            active_vram_dma: self.active_vram_dma,
            prev_stat_mask: self.prev_stat_mask,
            stat_seeded: self.stat_seeded,
            last_dot_at: self.last_dot_at,
            last_dot_beam: self.last_dot_beam,
        }
    }

    pub(super) fn rewind(&mut self, mark: &GbEventCollectorMark) {
        self.events.truncate(mark.events_len);
        self.dropped_events = mark.dropped_events;
        self.lines.truncate(mark.lines_len);
        self.open_line = mark.open_line;
        self.current_insn = mark.current_insn;
        self.last_dma_write_pc = mark.last_dma_write_pc;
        self.last_hdma_write_pc = mark.last_hdma_write_pc;
        self.active_oam_dma = mark.active_oam_dma;
        self.active_vram_dma = mark.active_vram_dma;
        self.prev_stat_mask = mark.prev_stat_mask;
        self.stat_seeded = mark.stat_seeded;
        self.last_dot_at = mark.last_dot_at;
        self.last_dot_beam = mark.last_dot_beam;
    }

    pub(super) const fn on_insn_start(&mut self, banked: GbBankedAddress) {
        self.current_insn = Some(banked);
    }

    const fn effective_pc(&self, fallback: GbBankedAddress) -> GbBankedAddress {
        match self.current_insn {
            Some(pc) => pc,
            None => fallback,
        }
    }

    fn push_event(&mut self, event: GbRawEvent) {
        if self.events.len() < MAX_RAW_FRAME_EVENTS {
            self.events.push(event);
        } else {
            self.dropped_events = self.dropped_events.saturating_add(1);
        }
    }

    fn push_line(&mut self, line: GbRawLine) {
        if self.lines.len() < MAX_RAW_PASS_LINES {
            self.lines.push(line);
        }
    }

    pub(super) fn on_lcd_off(&mut self) {
        if let Some(mut open) = self.open_line.take() {
            open.complete = false;
            self.push_line(open);
        }
        self.prev_stat_mask = 0;
        self.stat_seeded = false;
    }

    pub(super) fn on_ppu_dot(&mut self, at: u64, pre: GbPpuDotPre, ppu: &GbPpu) {
        self.last_dot_at = Some(at);
        self.last_dot_beam = (pre.line, pre.dot);

        if self.open_line.is_none_or(|row| row.line != pre.line) {
            if let Some(prev) = self.open_line.take() {
                self.push_line(prev);
            }
            self.open_line = Some(GbRawLine {
                line: pre.line,
                lcd_enabled: true,
                first_line_after_lcd_on: pre.first_line_after_enable() && pre.line == 0,
                ..GbRawLine::default()
            });
        }

        let Some(row) = self.open_line.as_mut() else {
            return;
        };
        row.total_dots = row.total_dots.saturating_add(1);

        if pre.line >= 144 {
            row.mode1_dots = row.mode1_dots.saturating_add(1);
        } else {
            update_visible_line_dot(row, pre, ppu);
        }

        if pre.dot.saturating_add(1) >= pre.line_dots {
            row.complete = true;
            if let Some(done) = self.open_line.take() {
                self.push_line(done);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_bus_access(
        &mut self,
        at: u64,
        beam: GbBeamSample,
        proposal: Proposal,
        data: u8,
        decision: CpuAccessDecision,
        strobe: ArbitrationStrobe,
        fallback_pc: GbBankedAddress,
    ) {
        let issuer = self.effective_pc(fallback_pc);
        let is_write = proposal.kind == Kind::Write;

        // Every I/O register write (`$FF00–$FF7F` and `$FFFF` `IE`).
        if is_write
            && matches!(proposal.addr, 0xff00..=0xff7f | 0xffff)
            && matches!(decision, CpuAccessDecision::Grant)
        {
            if proposal.addr == 0xff46 {
                self.last_dma_write_pc = Some(issuer);
            } else if proposal.addr == 0xff55 {
                self.last_hdma_write_pc = Some(issuer);
            }
            self.push_event(GbRawEvent {
                tick: at,
                line: beam.line,
                dot: beam.dot,
                lcd_enabled: beam.lcd_enabled,
                pc: issuer.addr,
                bank: issuer.bank,
                kind: GbRawEventKind::IoWrite {
                    address: proposal.addr,
                    value: data,
                },
            });
            return;
        }

        // Every blocked VRAM or OAM access (`Drop` for write, `ReadFf` for read/fetch).
        if !matches!(
            decision,
            CpuAccessDecision::Drop | CpuAccessDecision::ReadFf
        ) {
            return;
        }
        let bus = bus_of(strobe.profile, proposal.addr);
        let (target, reason) = match bus {
            Bus::Vram => (GbRawBlockedTarget::Vram, GbRawBlockReason::Ppu),
            Bus::Oam => {
                let dma_blocked = strobe.oam_dma_transferring
                    || (is_write && strobe.oam_dma_warmup_oam_write_blocked);
                let ppu_blocked = if is_write {
                    !strobe.ppu_oam_write_open
                } else {
                    !strobe.ppu_oam_read_open
                };
                let reason = match (ppu_blocked, dma_blocked) {
                    (true, true) => GbRawBlockReason::PpuAndOamDma,
                    (false, true) => GbRawBlockReason::OamDma,
                    _ => GbRawBlockReason::Ppu,
                };
                (GbRawBlockedTarget::Oam, reason)
            }
            _ => return,
        };
        self.push_event(GbRawEvent {
            tick: at,
            line: beam.line,
            dot: beam.dot,
            lcd_enabled: beam.lcd_enabled,
            pc: issuer.addr,
            bank: issuer.bank,
            kind: GbRawEventKind::BlockedAccess {
                target,
                address: proposal.addr,
                write: is_write,
                value: if is_write { proposal.data } else { 0xff },
                reason,
                ppu_mode: strobe.ppu_mode,
            },
        });
    }

    pub(super) fn on_stat_flush(
        &mut self,
        at: u64,
        pre: GbStatPre,
        ppu: &GbPpu,
        vblank_irq: bool,
        stat_irq: bool,
        fallback_pc: GbBankedAddress,
    ) {
        if !ppu.lcd_enabled() {
            self.prev_stat_mask = 0;
            self.stat_seeded = false;
            return;
        }
        let current_mask = stat_source_mask(ppu);
        let enabled_mask = (ppu.stat_enable >> 3) & 0x0f;
        let prev_mask = if self.stat_seeded {
            self.prev_stat_mask
        } else {
            self.stat_seeded = true;
            current_mask
        };
        self.prev_stat_mask = current_mask;

        let rising = current_mask & !prev_mask;
        let rising_enabled = rising & enabled_mask;
        let lyc_rising = (rising & gb_raw_stat_source::LYC) != 0;
        let blocked_by_wire = !stat_irq && pre.old_wire && rising_enabled != 0;

        if !(stat_irq || blocked_by_wire || lyc_rising || vblank_irq) {
            return;
        }

        let mut sources = if stat_irq || blocked_by_wire {
            if rising_enabled != 0 {
                rising_enabled
            } else {
                current_mask & enabled_mask
            }
        } else {
            0
        };
        if lyc_rising {
            sources |= gb_raw_stat_source::LYC;
        }
        if pre.dmg_bug && stat_irq {
            sources |= gb_raw_stat_source::DMG_WRITE_BUG;
        }
        if vblank_irq {
            sources |= gb_raw_stat_source::VBLANK_IRQ;
        }
        if stat_irq && sources == 0 {
            sources = current_mask & enabled_mask;
        }

        let (line, dot) = self.beam_at_tick(at, ppu);
        let issuer = self.effective_pc(fallback_pc);
        self.push_event(GbRawEvent {
            tick: at,
            line,
            dot,
            lcd_enabled: true,
            pc: issuer.addr,
            bank: issuer.bank,
            kind: GbRawEventKind::StatSource {
                sources,
                enabled_mask,
                irq_fired: stat_irq || vblank_irq,
                blocked_by_wire,
                ly: ppu.exposed_ly,
                lyc: ppu.lyc,
            },
        });
    }

    pub(super) fn on_oam_dma_end_m_cycle(
        &mut self,
        at: u64,
        beam: GbBeamSample,
        pre: GbOamDmaPre,
        dma: &GbDmaState,
        fallback_pc: GbBankedAddress,
    ) {
        let restarted_now =
            pre.transferring && dma.transferring && pre.had_pending && dma.pending_page.is_none();
        if pre.transferring && (!dma.transferring || restarted_now) {
            self.finish_oam_dma(at, !restarted_now);
        }
        if (!pre.transferring && dma.transferring) || restarted_now {
            let issuer = self
                .last_dma_write_pc
                .unwrap_or_else(|| self.effective_pc(fallback_pc));
            self.active_oam_dma = Some(GbActiveOamDma {
                start_tick: at,
                start_line: beam.line,
                start_dot: beam.dot,
                lcd_enabled: beam.lcd_enabled,
                pc: issuer.addr,
                bank: issuer.bank,
                source_page: dma.active_page,
                bytes: 0,
                restarted: restarted_now,
            });
        }
    }

    pub(super) const fn on_oam_dma_byte(&mut self) {
        if let Some(active) = self.active_oam_dma.as_mut() {
            active.bytes = active.bytes.saturating_add(1);
        }
    }

    pub(super) fn finish_oam_dma(&mut self, at: u64, completed: bool) {
        let Some(active) = self.active_oam_dma.take() else {
            return;
        };
        let duration_dots = dots_between(active.start_tick, at);
        self.push_event(GbRawEvent {
            tick: active.start_tick,
            line: active.start_line,
            dot: active.start_dot,
            lcd_enabled: active.lcd_enabled,
            pc: active.pc,
            bank: active.bank,
            kind: GbRawEventKind::OamDma {
                source_page: active.source_page,
                bytes: active.bytes,
                duration_dots,
                completed,
                restarted: active.restarted,
            },
        });
    }

    pub(super) fn on_vram_dma_start(&mut self, info: GbVramDmaBurstInfo) {
        let issuer = self
            .last_hdma_write_pc
            .unwrap_or_else(|| self.effective_pc(info.fallback_pc));
        self.active_vram_dma = Some(GbActiveVramDma {
            start_tick: info.tick,
            start_line: info.beam.line,
            start_dot: info.beam.dot,
            lcd_enabled: info.beam.lcd_enabled,
            pc: issuer.addr,
            bank: issuer.bank,
            is_hdma: info.is_hdma,
            src: info.src,
            dst: info.dst,
            vbk: info.vbk,
            blocks: info.blocks,
            bytes: 0,
        });
    }

    pub(super) const fn on_vram_dma_byte(&mut self) {
        if let Some(active) = self.active_vram_dma.as_mut() {
            active.bytes = active.bytes.saturating_add(1);
        }
    }

    pub(super) fn on_vram_dma_end(&mut self, at: u64) {
        let Some(active) = self.active_vram_dma.take() else {
            return;
        };
        let duration_dots = dots_between(active.start_tick, at);
        let kind = if active.is_hdma {
            GbRawEventKind::HdmaBlock {
                src: active.src,
                dst: active.dst,
                vbk: active.vbk,
                bytes: active.bytes,
                duration_dots,
                completed: true,
            }
        } else {
            GbRawEventKind::Gdma {
                src: active.src,
                dst: active.dst,
                vbk: active.vbk,
                blocks: active.blocks,
                bytes: active.bytes,
                duration_dots,
                completed: true,
            }
        };
        self.push_event(GbRawEvent {
            tick: active.start_tick,
            line: active.start_line,
            dot: active.start_dot,
            lcd_enabled: active.lcd_enabled,
            pc: active.pc,
            bank: active.bank,
            kind,
        });
    }

    const fn beam_at_tick(&self, at: u64, ppu: &GbPpu) -> (u8, u16) {
        match self.last_dot_at {
            Some(dot_at) => {
                if dot_at == at {
                    self.last_dot_beam
                } else {
                    (ppu.line, ppu.dot)
                }
            }
            None => (ppu.line, ppu.dot),
        }
    }
}

fn update_visible_line_dot(row: &mut GbRawLine, pre: GbPpuDotPre, ppu: &GbPpu) {
    let mode3_started =
        !pre.mode3_active() && (ppu.mode3.active || (ppu.mode3_end_dot == pre.dot && pre.dot != 0));
    if mode3_started {
        row.mode3_start = pre.dot;
        row.penalties.sprites_selected = ppu.oam_line.count;
        row.penalties.scx_at_start = pre.scx;
        if ppu.mode3.window_active {
            row.penalties.window_triggers = row.penalties.window_triggers.saturating_add(1);
        }
    }

    if pre.mode3_active() {
        attribute_mode3_dot(&mut row.penalties, pre, ppu);
    }

    if !pre.first_line_after_enable() && pre.dot >= 4 && pre.dot < 84 {
        if pre.dot == 4 {
            row.mode2_start = 4;
        }
        row.mode2_dots = row.mode2_dots.saturating_add(1);
    } else if ppu.mode3.active
        || (pre.mode3_active()
            && ppu.mode3_end_dot == 0
            && pre.dot.saturating_add(1) >= pre.line_dots)
    {
        row.mode3_dots = row.mode3_dots.saturating_add(1);
    } else {
        row.mode0_dots = row.mode0_dots.saturating_add(1);
    }

    let mode3_finished = pre.mode3_active() && !ppu.mode3.active && ppu.mode3_end_dot == pre.dot;
    if mode3_finished {
        let growth = row.mode3_dots.saturating_sub(BASE_MODE3_DOTS);
        let explained = row
            .penalties
            .scx_dots
            .saturating_add(row.penalties.window_dots)
            .saturating_add(row.penalties.sprite_dots);
        row.penalties.other_dots = growth.saturating_sub(explained);
    }
}

fn attribute_mode3_dot(penalties: &mut GbRawMode3Penalties, pre: GbPpuDotPre, ppu: &GbPpu) {
    if !pre.mode3_window_active() && ppu.mode3.window_active {
        penalties.window_triggers = penalties.window_triggers.saturating_add(1);
    }
    if pre.mode3_lead_in > 0 {
        return;
    }
    if pre.mode3_obj_phase != ObjServicePhase::Idle || ppu.mode3.obj_phase != ObjServicePhase::Idle
    {
        penalties.sprite_dots = penalties.sprite_dots.saturating_add(1);
        if pre.mode3_obj_phase == ObjServicePhase::Group4
            && ppu.mode3.obj_phase == ObjServicePhase::Idle
        {
            penalties.sprites_fetched = penalties.sprites_fetched.saturating_add(1);
        }
    } else if pre.mode3_wx0_stall() || ppu.mode3.wx0_stall_pending {
        penalties.window_dots = penalties.window_dots.saturating_add(1);
    } else if ppu.mode3.cursor == pre.mode3_cursor {
        if ppu.mode3.window_active || pre.mode3_window_active() {
            penalties.window_dots = penalties.window_dots.saturating_add(1);
        } else if pre.mode3_cursor < -8 {
            penalties.scx_dots = penalties.scx_dots.saturating_add(1);
        } else {
            penalties.other_dots = penalties.other_dots.saturating_add(1);
        }
    } else if pre.mode3_cursor < -8 && ppu.mode3.cursor < -7 {
        penalties.scx_dots = penalties.scx_dots.saturating_add(1);
    }
}

const fn stat_source_mask(ppu: &GbPpu) -> u8 {
    let mut mask = 0u8;
    if (ppu.stat_sources & 0x01) != 0 {
        mask |= gb_raw_stat_source::HBLANK;
    }
    if (ppu.stat_sources & 0x02) != 0 {
        mask |= gb_raw_stat_source::VBLANK;
    }
    if (ppu.stat_sources & 0x0c) != 0 {
        mask |= gb_raw_stat_source::OAM;
    }
    if ppu.lyc_irq_level {
        mask |= gb_raw_stat_source::LYC;
    }
    mask
}

fn dots_between(start_tick: u64, end_tick: u64) -> u16 {
    let dots = end_tick.saturating_sub(start_tick) / GbTimebase::DOT;
    u16::try_from(dots.max(1)).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collector_mark_and_rewind_restores_events_and_active_state() {
        let mut collector = GbEventCollector::default();
        let pc = GbBankedAddress::new(super::super::GbMemoryRegion::Rom0, 0, 0x0150);
        collector.on_insn_start(pc);
        collector.push_event(GbRawEvent {
            tick: 16,
            line: 0,
            dot: 4,
            lcd_enabled: true,
            pc: 0x0150,
            bank: 0,
            kind: GbRawEventKind::IoWrite {
                address: 0xff43,
                value: 5,
            },
        });
        let mark = collector.mark();
        collector.push_event(GbRawEvent {
            tick: 32,
            line: 0,
            dot: 8,
            lcd_enabled: true,
            pc: 0x0152,
            bank: 0,
            kind: GbRawEventKind::IoWrite {
                address: 0xff40,
                value: 0x91,
            },
        });
        collector.on_vram_dma_start(GbVramDmaBurstInfo {
            tick: 40,
            beam: GbBeamSample {
                line: 0,
                dot: 10,
                lcd_enabled: true,
            },
            is_hdma: true,
            src: 0xc000,
            dst: 0x8000,
            vbk: 0,
            blocks: 1,
            fallback_pc: pc,
        });
        assert_eq!(collector.events.len(), 2);
        assert!(collector.active_vram_dma.is_some());

        collector.rewind(&mark);
        assert_eq!(collector.events.len(), 1);
        assert!(collector.active_vram_dma.is_none());
    }
}
