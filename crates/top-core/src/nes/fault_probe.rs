// SPDX-License-Identifier: MPL-2.0
//! Passive NES guest faults (#730), for NES, Famicom and Dendy profiles.
//! The observer samples real CPU receipts, mapper/PPU state, and completed
//! controller strobe edges. Its state lives outside the machine and savestate.
//!
//! | Address | Witness |
//! |---|---|
//! | $0000–$1FFF | First write and consumed reads of mirrored 2 KiB WRAM |
//! | $2000–$3FFF | Mirrored PPU ports, raster, warm-up, `VBlank` and sprite-0 |
//! | $4014 | OAM DMA started on a rendering line |
//! | $4015–$4017 | DMC sample activity, OUT0 and controller D0 |
//! | $6000–$7FFF | Mapper PRG-RAM write gate on battery-backed cartridges |
//! | $8000–$FFFF | MMC3 IRQ enable (also samples PPUCTRL pattern selection) |
//! | CPU instruction stream | Actual opcode fetch and sprite-0 wait loop |
//!
//! ## Behaviour and quirks
//!
//! 1. Observe $2006/$2007 writes during visible or pre-render scanlines with
//!    BG or sprite rendering enabled. For reset warm-up, only writes ignored
//!    by the PPU's gate ($2000/$2001/$2005/$2006) count. The NMI rule observes
//!    an accepted $2000 bit-7 rising edge with `VBlank` already set. \[1]
//! 2. Arm WRAM tracking only on a fresh timeline through the exclusive cut
//!    before the first possible opcode grant. Opcode, operand, data, stack
//!    pull and OAM DMA reads consume bytes. CPU writes through any
//!    mirror establish initialisation. Warm reset preserves WRAM history.
//!    Restores and host edits invalidate it. \[2]\[4]
//! 3. On RP2A03, a consumed serial port read (OUT0 low) with DMC bytes still
//!    to fetch, or after a DMC hold of that read, opens a 512-M2 window. Two
//!    fresh OUT0 high-to-low acquisitions of equal length (1–8 bits) and
//!    identical D0 samples in succession are the observed repeat-consensus pattern. It
//!    tolerates retries within the window and cannot mistake successive bits
//!    from one strobe for a reread. Expiry without consensus reports the
//!    original access. This is a bounded heuristic for re-latch and reread
//!    routines. It does not infer a software comparison or recognise phase
//!    synchronisation to OAM DMA. \[2]\[3]
//! 4. Warn on executed ANE/XAA, LXA, SHA/AHX, TAS, SHY or SHX ($8B, $AB,
//!    $93/$9F, $9B, $9C, $9E). Operand bytes, discarded fetches and stable
//!    undocumented operations are excluded. \[4]
//! 5. With 8×8 sprites, BG at $1000 and sprites at $0000 produce atypical
//!    A12 timing for an enabled MMC3-family IRQ. Check at programming writes
//!    and the first visible dot, covering captures started after IRQ setup.
//!    In 8×16 mode PPUCTRL bit 3 does not select the sprite table. \[1]\[5]
//! 6. Sprite-0 miss requires at least two iterations of the same visible-line
//!    BIT of mirrored PPUSTATUS followed by BVC back to the BIT, with bit 6
//!    clear. Report at the first post-render dot if the hit latch is still
//!    clear. Ordinary `VBlank` polling, a single status test and a completed
//!    wait do not qualify. Alternate sprite-0 wait idioms are outside this
//!    heuristic. \[1]
//! 7. A write to battery-backed PRG-RAM is checked against the board's live
//!    gate. MMC1's serial latch, MMC3/MMC6 protection, FME-7 RAM/ROM selection
//!    and VRC2/4 WRAM enable are sampled before the write. \[5]–\[8]
//! 8. On a line with rendering active, a $2004 write stores nothing and moves
//!    OAMADDR by four (hw-measured). An OAM DMA started there is a run of such
//!    writes. A $2003 write there can copy or corrupt an OAM row, and the
//!    model shows only the pointer change (U-1116). The forced refresh of the
//!    RP2C07 with rendering off is not covered. \[1]
//! 9. Clearing both PPUMASK rendering bits on visible lines 0–239, dots 65–256,
//!    stops the PPU in sprite evaluation. That can leave OAMADDR moved and
//!    corrupt a row (single-source model, U-1116). Turning rendering off in
//!    dots 257–340 or in `VBlank` is not reported. \[1]
//!
//! ## Known unknowns
//!
//! U-1116 covers the row and phase of OAM corruption. U-1110 (exact warm-up release alignment) and U-1400/U-1401 (part-dependent
//! unstable opcodes) remain as documented by the PPU and CPU specifications.
//!
//! ## References
//!
//! \[1] S-NES-PPU, `crates/top-ppu/src/lib.rs:61`, `:94`, `:134`, `:175`, `:317`, `:349`, `:360` (see confidence per section).
//! \[2] S-NES-SYS, `crates/top-core/src/nes/mod.rs:63`, `:106`, `:293` and `crates/top-core/src/nes/machine.rs:439`.
//! \[3] S-NES-APU, `crates/top-apu/src/lib.rs:379`, `:457` and `crates/top-core/src/nes/dma.rs:32`.
//! \[4] S-6502, `crates/top-6502/src/lib.rs:666`, `:751` (oracle and silicon confidence in §§8–9).
//! \[5] `crates/top-cart/src/nes/mmc3.rs:402`, `:419`, `:451`.
//! \[6] `crates/top-cart/src/nes/mmc1.rs:381`.
//! \[7] `crates/top-cart/src/nes/fme7.rs:15`, `:367`.
//! \[8] `crates/top-cart/src/nes/vrc24.rs:27`, `:510`.
//!
//! Stage 2 implementation from in-repo specifications and tests.

use alloc::vec::Vec;
use top_6502::{AccessKind, Proposal};
use top_bus::guest::{
    GuestAccess, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Rule, GuestLatch,
};

use super::{Nes, NesBoard, NesConsoleProfile, NesExt, NesMachine, RicohCpu, machine::WRAM_LEN};
use crate::System;

const INITIAL_RESET_M2: u64 = 7;
const CONSENSUS_M2: u64 = 512;
/// PPUMASK bits that show the background or the sprites.
const RENDERING: u8 = 0x18;
/// Dots of a visible line where the PPU evaluates the sprites of the next one.
const EVALUATION_DOTS: core::ops::RangeInclusive<u16> = 65..=256;
const _: () = assert!(WRAM_LEN.is_power_of_two() && WRAM_LEN >= 8);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct PadPoll {
    bits: u8,
    reads: u8,
    latched: bool,
}

impl PadPoll {
    fn sample(&mut self, value: u8) {
        if self.reads < 8 {
            self.bits |= (value & 1) << self.reads;
        }
        self.reads = self.reads.saturating_add(1);
    }
}

#[derive(Clone, Copy, Default)]
struct PadWatch {
    previous: PadPoll,
    current: PadPoll,
    risk: Option<(u64, GuestDiagnostic)>,
    completed_consensus: bool,
}

impl PadWatch {
    fn relatch(&mut self) {
        if self.current.reads != 0 {
            self.completed_consensus = self.agrees();
            self.previous = self.current;
        }
        self.current = PadPoll {
            bits: 0,
            reads: 0,
            latched: true,
        };
    }

    fn expire(&mut self, m2: u64) -> Option<GuestDiagnostic> {
        let (deadline, diagnostic) = self.risk?;
        if m2 < deadline {
            return None;
        }
        let consensus = self.agrees() || (self.current.reads == 0 && self.completed_consensus);
        *self = Self::default();
        (!consensus).then_some(diagnostic)
    }

    fn agrees(&self) -> bool {
        self.current.latched
            && (1..=8).contains(&self.current.reads)
            && self.current == self.previous
    }
}

#[derive(Clone, Copy, Default)]
struct SpriteWatch {
    pending: Option<GuestDiagnostic>,
    last_pc: Option<u16>,
    repeated: Option<GuestDiagnostic>,
}

impl SpriteWatch {
    fn branch(&mut self, target: u16) {
        if let Some(poll) = self.pending.take()
            && matches!(poll.detail, GuestDetail::Nes { pc: Some(pc), .. } if pc == target)
        {
            if self.last_pc == Some(target) {
                self.repeated = Some(poll);
            }
            self.last_pc = Some(target);
        }
    }
}

#[derive(Clone)]
struct Tracking {
    latch: GuestLatch,
    written: [u8; WRAM_LEN / 8],
    ram_armed: bool,
    instruction: Option<(u16, u8)>,
    pads: [PadWatch; 2],
    out_high: bool,
    dmc_held_port: Option<u16>,
    sprite: SpriteWatch,
}

pub(super) struct Mark {
    tracking: Tracking,
    found_len: usize,
}

/// Opt-in NES guest observations. One finding per rule until cleared.
///
/// Keep one probe per execution timeline. Call `invalidate` after a
/// host edit or an external restore. Scheduler-internal replays rewind
/// the probe automatically.
pub struct NesFaultProbe {
    tracking: Tracking,
    found: Vec<GuestDiagnostic>,
    delivered: usize,
}

impl NesFaultProbe {
    /// Start an observation at the current canonical cut.
    #[must_use]
    pub fn new(system: &System<Nes>) -> Self {
        let initial_reset_ticks =
            INITIAL_RESET_M2 * system.nes_config().profile.timebase().cpu_ticks();
        Self {
            tracking: Tracking {
                latch: GuestLatch::default(),
                written: [0; WRAM_LEN / 8],
                ram_armed: system.cut().edge <= initial_reset_ticks && system.debug_epoch() == 0,
                instruction: None,
                pads: [PadWatch::default(); 2],
                out_high: system.machine().joy.out_latched & 1 != 0,
                dmc_held_port: None,
                sprite: SpriteWatch::default(),
            },
            found: Vec::new(),
            delivered: 0,
        }
    }

    /// Whether the observer has a complete history of guest WRAM writes.
    #[must_use]
    pub const fn ram_armed(&self) -> bool {
        self.tracking.ram_armed
    }

    /// Findings retained from canonical execution.
    #[must_use]
    pub fn found(&self) -> &[GuestDiagnostic] {
        &self.found
    }

    /// Deliver only the findings since the last drain.
    pub fn take(&mut self) -> Vec<GuestDiagnostic> {
        let pending = self.found.iter().skip(self.delivered).copied().collect();
        self.delivered = self.found.len();
        pending
    }

    /// Clear findings and allow every rule to report again.
    pub fn clear(&mut self) {
        self.tracking.latch = GuestLatch::default();
        self.found.clear();
        self.delivered = 0;
    }

    /// Invalidate RAM provenance and observations that span multiple accesses.
    pub fn invalidate(&mut self) {
        self.tracking.ram_armed = false;
        self.reset_pending();
    }

    pub(super) fn reset_pending(&mut self) {
        self.tracking.instruction = None;
        self.tracking.pads = [PadWatch::default(); 2];
        self.tracking.out_high = false;
        self.tracking.dmc_held_port = None;
        self.tracking.sprite = SpriteWatch::default();
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            tracking: self.tracking.clone(),
            found_len: self.found.len(),
        }
    }

    pub(super) fn rewind(&mut self, mark: &Mark) {
        self.tracking = mark.tracking.clone();
        self.found.truncate(mark.found_len);
    }

    fn emit(&mut self, diagnostic: GuestDiagnostic) {
        if self.tracking.latch.fire(diagnostic.kind) {
            self.found.push(diagnostic);
        }
    }

    fn wram_write(&mut self, address: u16) {
        if self.ram_armed() {
            let offset = usize::from(address) & (WRAM_LEN - 1);
            let bit = 1u8 << (offset & 7);
            self.tracking.written[offset >> 3] |= bit;
        }
    }

    pub(super) fn wram_read(&mut self, machine: &NesMachine, bus: BusAccess) {
        if self.ram_armed() && self.tracking.latch.wants(Rule::NesUninitialisedRam) {
            let offset = usize::from(bus.address) & (WRAM_LEN - 1);
            let bit = 1u8 << (offset & 7);
            if self.tracking.written[offset >> 3] & bit == 0 {
                self.emit(bus.diagnostic(machine, Rule::NesUninitialisedRam, None));
            }
        }
    }

    pub(super) fn cpu_write_before(&mut self, machine: &NesMachine, bus: BusAccess) {
        let address = bus.address;
        match address {
            0x0000..=0x1fff => self.wram_write(address),
            0x2000..=0x3fff => self.ppu_write(machine, bus),
            0x4014 if rendering_line(machine) => {
                self.emit(bus.diagnostic(machine, Rule::NesOamWriteWhileRendering, None));
            }
            0x6000..=0x7fff => {
                if self.tracking.latch.wants(Rule::NesBatteryRamWriteBlocked)
                    && let Some(mapper) = blocked_battery_mapper(&machine.cart, address)
                {
                    self.emit(bus.diagnostic(
                        machine,
                        Rule::NesBatteryRamWriteBlocked,
                        Some(mapper),
                    ));
                }
            }
            _ => {}
        }
    }

    fn ppu_write(&mut self, machine: &NesMachine, bus: BusAccess) {
        let state = &machine.ppu.state;
        let reg = bus.address & 7;
        if rendering_line(machine) {
            match reg {
                1 if bus.value & RENDERING == 0
                    && state.line < 240
                    && EVALUATION_DOTS.contains(&machine.raster_position().dot) =>
                {
                    self.emit(bus.diagnostic(machine, Rule::NesRenderingOffInEvaluation, None));
                }
                3 | 4 => {
                    self.emit(bus.diagnostic(machine, Rule::NesOamWriteWhileRendering, None));
                }
                6 | 7 => {
                    self.emit(bus.diagnostic(machine, Rule::NesPpuWriteWhileRendering, None));
                }
                _ => {}
            }
        }
        if state.in_warm_up() {
            if matches!(reg, 0 | 1 | 5 | 6) {
                self.emit(bus.diagnostic(machine, Rule::NesPpuWriteDuringWarmUp, None));
            }
        } else if reg == 0 && state.vblank() && state.ctrl & 0x80 == 0 && bus.value & 0x80 != 0 {
            self.emit(bus.diagnostic(machine, Rule::NesNmiEnabledInVblank, None));
        }
    }

    fn mmc3_pattern_tables(&mut self, machine: &NesMachine, bus: BusAccess) {
        // Bit 5 selects 8×16 sprites, which take their table from OAM tile bit 0.
        if machine.ppu.state.ctrl & 0x38 == 0x10
            && let NesBoard::Mmc3(board) = &machine.cart
            && board.irq_enabled()
        {
            self.emit(bus.diagnostic(machine, Rule::NesMmc3InvertedPatternTables, Some("MMC3")));
        }
    }

    pub(super) fn cpu_effect_after(
        &mut self,
        machine: &NesMachine,
        req: Proposal,
        value: u8,
        at: u64,
    ) {
        let address = req.pin_address;
        match req.direction {
            top_6502::Direction::Read => {
                let access = if req.kind == AccessKind::Opcode {
                    GuestAccess::Fetch
                } else {
                    GuestAccess::Read
                };
                let bus = self.access(address, value, access, at);
                self.cpu_read(machine, req, bus);
            }
            // $E007 selects the PPU I/O window and the low three register bits.
            top_6502::Direction::Write(_)
                if address & 0xe007 == 0x2000 || address & 0xe001 == 0xe001 =>
            {
                let bus = self.access(address, value, GuestAccess::Write, at);
                self.mmc3_pattern_tables(machine, bus);
            }
            top_6502::Direction::Write(_) => {}
        }
    }

    fn cpu_read(&mut self, machine: &NesMachine, req: Proposal, mut bus: BusAccess) {
        let dmc_held = self.tracking.dmc_held_port.take() == Some(bus.address);
        match req.kind {
            AccessKind::Opcode => {
                self.tracking.instruction = Some((req.logical_address, bus.value));
                bus.pc = Some(req.logical_address);
                if matches!(bus.value, 0x8b | 0x93 | 0x9b..=0x9c | 0x9e..=0x9f | 0xab) {
                    self.emit(bus.diagnostic(machine, Rule::NesUnstableOpcode, None));
                }
                if bus.value != 0x50 {
                    self.tracking.sprite.pending = None;
                }
            }
            AccessKind::DiscardedOpcode => {
                self.tracking.instruction = None;
                self.tracking.sprite.pending = None;
                return;
            }
            AccessKind::DummyRead => return,
            _ => {}
        }

        match bus.address {
            0x0000..=0x1fff => self.wram_read(machine, bus),
            0x2000..=0x3fff if bus.address & 7 == 2 && req.kind == AccessKind::DataRead => {
                self.observe_sprite_poll(machine, bus);
            }
            0x4016 | 0x4017 if machine.joy.out_latched & 1 == 0 => {
                self.observe_controller(machine, bus, dmc_held);
            }
            _ => {}
        }
        if req.kind == AccessKind::Operand
            && self
                .tracking
                .instruction
                .is_some_and(|(_, opcode)| opcode == 0x50)
        {
            let relative = i16::from(i8::from_ne_bytes([bus.value]));
            let target = bus.address.wrapping_add(1).wrapping_add_signed(relative);
            self.tracking.sprite.branch(target);
        }
    }

    fn observe_sprite_poll(&mut self, machine: &NesMachine, bus: BusAccess) {
        if machine.ppu.state.line < 240
            && bus.value & 0x40 == 0
            && self
                .tracking
                .instruction
                .is_some_and(|(_, opcode)| opcode == 0x2c)
        {
            self.tracking.sprite.pending =
                Some(bus.diagnostic(machine, Rule::NesSpriteZeroMiss, None));
        }
    }

    pub(super) fn dmc_hold(&mut self, address: u16) {
        if matches!(address, 0x4016 | 0x4017) {
            self.tracking.dmc_held_port = Some(address);
        }
    }

    fn observe_controller(&mut self, machine: &NesMachine, bus: BusAccess, held: bool) {
        if !matches!(
            machine.config.profile,
            NesConsoleProfile::Nes001
                | NesConsoleProfile::Nes101
                | NesConsoleProfile::FamicomRf
                | NesConsoleProfile::AvFamicom
        ) || !self.tracking.latch.wants(Rule::NesDmcControllerRead)
        {
            return;
        }
        let port = usize::from(bus.address == 0x4017);
        let watch = &mut self.tracking.pads[port];
        watch.current.sample(bus.value);
        if watch.risk.is_none() && (held || machine.apu.peek_status(0) & 0x10 != 0) {
            watch.previous = PadPoll::default();
            watch.completed_consensus = false;
            watch.risk = Some((
                machine.m2_cycle().saturating_add(CONSENSUS_M2),
                bus.diagnostic(machine, Rule::NesDmcControllerRead, None),
            ));
        }
    }

    pub(super) fn cpu_boundary(&mut self, machine: &NesMachine) {
        let high = machine.joy.out_latched & 1 != 0;
        let falling = self.tracking.out_high && !high;
        self.tracking.out_high = high;
        let m2 = machine.m2_cycle();
        let expired = self.tracking.pads.each_mut().map(|watch| {
            let diagnostic = watch.expire(m2);
            if falling {
                watch.relatch();
            }
            diagnostic
        });
        for diagnostic in expired.into_iter().flatten() {
            self.emit(diagnostic);
        }
    }

    pub(super) fn raster(&mut self, machine: &NesMachine, at: u64) {
        match machine.ppu.state.line {
            0 => {
                self.tracking.sprite = SpriteWatch::default();
                let bus =
                    BusAccess::new(None, 0x2000, machine.ppu.state.ctrl, GuestAccess::Read, at);
                self.mmc3_pattern_tables(machine, bus);
            }
            240 if !machine.ppu.state.sprite0_hit() => {
                if let Some(poll) = self.tracking.sprite.repeated.take() {
                    self.emit(poll);
                }
            }
            _ => {}
        }
    }

    pub(super) fn access(
        &self,
        address: u16,
        value: u8,
        access: GuestAccess,
        at: u64,
    ) -> BusAccess {
        BusAccess::new(
            self.tracking.instruction.map(|(pc, _)| pc),
            address,
            value,
            access,
            at,
        )
    }
}

const fn rendering_line(machine: &NesMachine) -> bool {
    machine
        .ppu
        .state
        .rendering_line(machine.config.profile.timing())
}

fn blocked_battery_mapper(cart: &NesBoard, address: u16) -> Option<&'static str> {
    let blocked = match cart {
        NesBoard::Mmc3(board) => (!board.prg_ram_write_enabled(address)).then_some("MMC3/MMC6"),
        NesBoard::Mmc1(board) => (!board.prg_ram_write_enabled(address)).then_some("MMC1"),
        NesBoard::Fme7(board) => (!board.ram_window_enabled()).then_some("FME-7"),
        NesBoard::Vrc24(board) => (!board.wram_enabled()).then_some("VRC2/4"),
        NesBoard::Vrc6(board) => (!board.wram_enabled()).then_some("VRC6"),
        NesBoard::Vrc7(board) => (!board.wram_enabled()).then_some("VRC7"),
        NesBoard::Mmc5(board) => (!board.prg_ram_write_enabled()).then_some("MMC5"),
        NesBoard::Tier2(board) => board.prg_ram_write_blocked(address).then_some("Tier 2"),
        NesBoard::Nrom(_)
        | NesBoard::Discrete(_)
        | NesBoard::Mmc24(_)
        | NesBoard::N163(_)
        | NesBoard::Fds(_) => None,
        #[cfg(test)]
        NesBoard::StandInMmc3(_) | NesBoard::StandInMmc5(_) | NesBoard::StandInFds(_) => {
            return None;
        }
    };
    blocked.filter(|_| cart.battery() && cart.prg_ram_len() != 0)
}

#[derive(Clone, Copy)]
pub(super) struct BusAccess {
    pc: Option<u16>,
    address: u16,
    value: u8,
    access: GuestAccess,
    at: u64,
}

impl BusAccess {
    pub(super) const fn new(
        pc: Option<u16>,
        address: u16,
        value: u8,
        access: GuestAccess,
        at: u64,
    ) -> Self {
        Self {
            pc,
            address,
            value,
            access,
            at,
        }
    }

    fn diagnostic(
        self,
        machine: &NesMachine,
        kind: Rule,
        mapper: Option<&'static str>,
    ) -> GuestDiagnostic {
        let raster = machine.raster_position();
        GuestDiagnostic {
            kind,
            cpu: match machine.cpu {
                RicohCpu::Rp2a03(_) => GuestCpu::Rp2a03,
                RicohCpu::Rp2a07(_) => GuestCpu::Rp2a07,
            },
            access: self.access,
            address: u32::from(self.address),
            at: self.at,
            cause: None,
            detail: GuestDetail::Nes {
                pc: self.pc,
                value: self.value,
                line: raster.line,
                dot: raster.dot,
                mapper,
            },
        }
    }
}
