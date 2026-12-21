// SPDX-License-Identifier: MPL-2.0
//! Immutable NES debugger views and storage-only writes (ADR-0029 §8).
//!
//! `CpuBus` covers $0000–$FFFF, with mirrored WRAM and PPU ports.
//! `PpuBus` covers $0000–$3FFF. Physical spaces use zero-based offsets.
//!
//! 1. Bus peeks delegate to the board's pure route. They preserve status,
//!    read buffers, address latches, open bus and mapper clocks. [1]
//! 2. Writes land at a canonical instruction boundary and address backing
//!    storage directly. Palette and primary OAM use their hardware masks. [2]
//! 3. Physical PRG-ROM reads use cartridge image offsets. The board projects
//!    CPU read addresses through its current mapping without driving the bus.
//!    Physical CHR-ROM resolution covers fixed NROM wiring. [3]
//!
//! References (local implementation and debugger policy):
//! [1] `machine.rs:561`, `ppu_regs.rs:192`, `board.rs:255`.
//! [2] `ppu_regs.rs:295`, `docs/debug-mutation.md` §§2–3.
//! [3] `crates/top-cart/src/nes/board.rs:114`, `board.rs:376`.

use alloc::vec::Vec;
use top_6502::{AccessKind, Registers};
use top_ppu::{Ppu, PpuBus, PpuRevision};
use top_state::MemBlock;

use super::{
    Mirroring, Nes, NesBoard, NesBoardTrait, NesMachine, NesRasterPosition, ppu_regs::palette_index,
};
use crate::System;

/// Logical buses and physically indexed NES storage.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum NesMemory {
    CpuBus,
    PpuBus,
    Wram,
    PrgRom,
    PrgRam,
    ChrRom,
    ChrRam,
    Ciram,
    Palette,
    Oam,
    SecondaryOam,
    BoardRam,
}

impl NesMemory {
    /// All debugger spaces, including optional cartridge storage.
    pub const ALL: [Self; 12] = [
        Self::CpuBus,
        Self::PpuBus,
        Self::Wram,
        Self::PrgRom,
        Self::PrgRam,
        Self::ChrRom,
        Self::ChrRam,
        Self::Ciram,
        Self::Palette,
        Self::Oam,
        Self::SecondaryOam,
        Self::BoardRam,
    ];

    /// Expression and debugger space name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::CpuBus => "cpu",
            Self::PpuBus => "ppu",
            Self::Wram => "wram",
            Self::PrgRom => "prg_rom",
            Self::PrgRam => "prg_ram",
            Self::ChrRom => "chr_rom",
            Self::ChrRam => "chr_ram",
            Self::Ciram => "ciram",
            Self::Palette => "palette",
            Self::Oam => "oam",
            Self::SecondaryOam => "secondary_oam",
            Self::BoardRam => "board_ram",
        }
    }
}

/// A debugger storage edit rejected before changing the machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesEditError {
    Refused,
    Unavailable,
    InvalidAddress,
}

/// One changed byte in the physical debugger transcript.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesMemoryChange {
    pub space: NesMemory,
    pub offset: usize,
    pub before: u8,
    pub after: u8,
}

/// Immutable state at a debugger cut or synchronous probe.
#[derive(Clone, Copy)]
pub struct NesDebugView<'a>(pub(super) &'a NesMachine);

/// Sampled PPU and interrupt state for expressions and inspection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesDebugState {
    pub raster: NesRasterPosition,
    pub v: u16,
    pub t: u16,
    pub fine_x: u8,
    /// Bit 0 is IRQ, bit 1 is NMI, bit 2 is the sprite-zero hit latch.
    pub signals: u8,
}

/// An actual or predicted bus access, or a scheduler boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesDebugEvent {
    Instruction(u16),
    Cpu {
        address: u16,
        value: u8,
        write: bool,
        access: Option<AccessKind>,
    },
    Ppu {
        address: u16,
        value: u8,
        write: bool,
        render: bool,
    },
    PpuAddr {
        address: u16,
        render: bool,
        irq_clocked: bool,
        a12_low_edges: u8,
    },
    Storage {
        space: NesMemory,
        offset: usize,
        value: u8,
        write: bool,
    },
    Dmc {
        address: u16,
        value: u8,
    },
    Audio {
        stems: top_apu::ApuStems,
        expansion: super::NesExpansionAudioSample,
    },
    Raster {
        line: u16,
        dot: u16,
    },
    Signals(u8),
}

impl NesDebugEvent {
    /// Address and byte associated with an access.
    #[must_use]
    pub fn operand(self) -> Option<(u32, u8)> {
        match self {
            Self::Cpu { address, value, .. }
            | Self::Ppu { address, value, .. }
            | Self::Dmc { address, value } => Some((u32::from(address), value)),
            Self::Storage { offset, value, .. } => Some((u32::try_from(offset).ok()?, value)),
            Self::Instruction(_)
            | Self::PpuAddr { .. }
            | Self::Audio { .. }
            | Self::Raster { .. }
            | Self::Signals(_) => None,
        }
    }
}

/// NES-specific probe callback. Returns whether to offer matches at this site.
pub type NesDebugHook<X> = fn(&mut X, NesDebugView<'_>, NesDebugEvent, u64) -> bool;

impl<'a> NesDebugView<'a> {
    #[must_use]
    pub fn registers(self) -> Registers {
        self.0.registers()
    }

    #[must_use]
    pub const fn cpu_cycle(self) -> u64 {
        self.0.m2_cycle()
    }

    #[must_use]
    pub fn jammed(self) -> bool {
        self.0.cpu.jammed()
    }

    #[must_use]
    pub fn state(self) -> NesDebugState {
        let ppu = &self.0.ppu.state;
        let lines = self.0.sample_lines();
        NesDebugState {
            raster: self.0.raster_position(),
            v: ppu.v,
            t: ppu.t,
            fine_x: ppu.fine_x,
            signals: u8::from(lines.irq_low)
                | (u8::from(lines.nmi_low) << 1)
                | (u8::from(ppu.sprite0_hit()) << 2),
        }
    }

    /// Byte count, or zero when the storage is absent or unavailable.
    #[must_use]
    pub fn memory_len(self, space: NesMemory) -> usize {
        use NesMemory as M;
        match space {
            M::CpuBus => 0x1_0000,
            M::PpuBus => 0x4000,
            M::PrgRom => self.0.cart.prg_rom_len(),
            M::ChrRom if self.0.cart.nrom().is_some() => self.0.cart.chr_len(),
            M::SecondaryOam => self.0.ppu.state.secondary_oam.len(),
            _ => self.storage(space).len(),
        }
    }

    /// Direct view of installed RAM or an empty slice.
    #[must_use]
    pub fn storage(self, space: NesMemory) -> &'a [u8] {
        storage(self.0, space)
    }

    /// Resolve a live CPU address to physical RAM or the currently mapped PRG-ROM byte.
    #[must_use]
    pub fn cpu_storage(self, address: u16, write: bool) -> Option<(NesMemory, usize)> {
        use NesMemory as M;
        let off = usize::from(address);
        match address {
            0..=0x1fff => Some((M::Wram, off & 0x7ff)),
            0x6000..=0x7fff if self.0.cart.nrom().is_some() && self.memory_len(M::PrgRam) != 0 => {
                Some((M::PrgRam, (off - 0x6000) % self.memory_len(M::PrgRam)))
            }
            _ if !write => self
                .0
                .cart
                .prg_rom_offset(address)
                .map(|offset| (M::PrgRom, offset)),
            _ => None,
        }
    }

    /// Resolve a PPU bus read or backing-memory write.
    #[must_use]
    pub fn ppu_storage(self, address: u16) -> Option<(NesMemory, usize)> {
        ppu_storage(self.0, address)
    }

    /// Observe one byte without bus effects or address wrapping.
    #[must_use]
    pub fn peek(self, space: NesMemory, offset: usize) -> Option<u8> {
        use NesMemory as M;
        let addr = u16::try_from(offset).ok();
        match space {
            M::PrgRom => self.0.cart.prg_rom_byte(offset),
            _ if offset >= self.memory_len(space) => None,
            M::CpuBus => Some(self.0.peek_cpu(addr?)),
            M::PpuBus | M::ChrRom => Some(self.0.peek_ppu(addr?)),
            M::Palette => Some(self.0.peek_palette(u8::try_from(offset).ok()?)),
            _ => self.storage(space).get(offset).copied(),
        }
    }

    /// Regional timing profile for the active console (`Ntsc`, `Pal`, or `Dendy`).
    #[must_use]
    pub const fn timing(self) -> top_time::NesTimingProfile {
        self.0.config.profile.timing()
    }

    /// Coordinates `(line, dot)` of the most recently executed PPU dot on the
    /// active profile's raster grid (`341×262` NTSC, `341×312` PAL/Dendy).
    #[must_use]
    pub const fn current_dot_position(self) -> (u16, u16) {
        self.0
            .ppu
            .current_dot_position(self.0.config.profile.timing())
    }

    /// Immutable view of the shared OAM/DMC DMA arbiter scalars.
    #[must_use]
    pub const fn dma_state(self) -> &'a super::DmaState {
        self.0.dma_state()
    }

    /// Capture a strictly peek-only snapshot of live PPU registers, memory,
    /// mirroring, and CHR bank descriptors.
    #[must_use]
    pub fn ppu_snapshot(self) -> super::NesPpuSnapshot {
        super::ppu_view::capture(self.0)
    }

    /// Inspect active cartridge CHR banking metadata without mutating latches.
    #[must_use]
    pub fn chr_bank_map(self) -> super::NesChrBankMap {
        super::ppu_view::chr_bank_map(self.0)
    }

    /// Peek raw CHR pattern bytes for a mapped table/slot or physical bank
    /// without clocking mapper latches or `A12` filters.
    #[must_use]
    pub fn peek_chr_bank(self, select: super::NesChrBankSelect) -> Option<Vec<u8>> {
        super::ppu_view::peek_chr_bank(self.0, select)
    }

    /// Capture a strictly peek-only snapshot of mounted board bank maps,
    /// nametable routing, mapper IRQ counter/reload state, and latches.
    #[must_use]
    pub fn board_snapshot(self) -> super::NesBoardSnapshot {
        super::board_view::capture(self.0)
    }

    /// Capture a strictly peek-only snapshot of live 2A03/2A07 APU channels,
    /// frame counter, DMC DMA state, and merged expansion-audio channels.
    #[must_use]
    pub fn apu_snapshot(self) -> super::NesApuSnapshot {
        super::apu_view::capture(self.0)
    }

    /// Peek-only copy of the canonical 48 kHz resampler state (for phase-locked
    /// tool-only monitor remixing outside machine state).
    #[must_use]
    pub const fn mixer_snapshot(self) -> top_apu::Resampler {
        self.0.mixer
    }

    /// Active immutable boot configuration for this machine.
    #[must_use]
    pub const fn config(self) -> super::NesConfig {
        self.0.config
    }
}

fn storage(machine: &NesMachine, space: NesMemory) -> &[u8] {
    use NesMemory as M;
    let ppu = &machine.ppu;
    match space {
        M::Wram => machine.wram.bytes(),
        M::PrgRam => machine.cart.prg_ram_block().map_or(&[], MemBlock::bytes),
        M::ChrRam => machine.cart.chr_ram_block().map_or(&[], MemBlock::bytes),
        M::Ciram => &ppu.ciram.bytes()[..2048],
        M::BoardRam => &ppu.ciram.bytes()[2048..],
        M::Palette => ppu.palette.bytes(),
        M::Oam => ppu.oam.bytes(),
        M::SecondaryOam => &ppu.state.secondary_oam,
        M::CpuBus | M::PpuBus | M::PrgRom | M::ChrRom => &[],
    }
}

fn ppu_storage(machine: &NesMachine, address: u16) -> Option<(NesMemory, usize)> {
    use NesMemory as M;
    match address {
        0..=0x1fff if machine.cart.nrom().is_some() => {
            let space = if machine.cart.chr_ram_len() == 0 {
                M::ChrRom
            } else {
                M::ChrRam
            };
            Some((space, usize::from(address)))
        }
        0x2000..=0x3eff => {
            let offset = usize::from(address & 0xfff);
            let page = match machine.cart.mirroring() {
                Mirroring::Horizontal => (offset >> 11) & 1,
                Mirroring::Vertical => (offset >> 10) & 1,
                Mirroring::OneScreenLow => 0,
                Mirroring::OneScreenHigh => 1,
                Mirroring::FourScreen => offset >> 10,
            };
            let space = if page < 2 { M::Ciram } else { M::BoardRam };
            Some((space, ((page & 1) << 10) | (offset & 0x3ff)))
        }
        0x3f00..=0x3fff => Some((M::Palette, palette_index(address))),
        _ => None,
    }
}

impl System<Nes> {
    /// Borrow the immutable debugger view of the current cut.
    #[must_use]
    pub const fn nes_debug_view(&self) -> NesDebugView<'_> {
        NesDebugView(&self.machine.sys)
    }

    /// Edit bytes atomically at a canonical instruction boundary. Entries
    /// apply in list order when multiple addresses alias.
    ///
    /// # Errors
    /// Refuses a provisional or mid-instruction cut, an invalid address,
    /// cartridge ROM, unmapped space or device ports.
    pub fn nes_debug_edit(
        &mut self,
        edits: &[(NesMemory, usize, u8)],
    ) -> Result<alloc::vec::Vec<NesMemoryChange>, NesEditError> {
        if self.machine.canonical().is_err() || !self.cpu_between_instructions() {
            return Err(NesEditError::Refused);
        }
        let mut resolved = alloc::collections::BTreeMap::new();
        let view = self.nes_debug_view();
        for &(space, address, value) in edits {
            let (space, offset) = edit_target(view, space, address)?;
            let value = match space {
                NesMemory::Palette => value & 0x3f,
                NesMemory::Oam if offset & 3 == 2 => value & 0xe3,
                _ => value,
            };
            resolved.insert((space, offset), value);
        }
        let changes: alloc::vec::Vec<_> = resolved
            .into_iter()
            .filter_map(|((space, offset), after)| {
                let before = view.peek(space, offset)?;
                (before != after).then_some(NesMemoryChange {
                    space,
                    offset,
                    before,
                    after,
                })
            })
            .collect();
        if !changes.is_empty() {
            let machine = &mut self.machine.sys;
            for change in &changes {
                edit_byte(machine, change.space, change.offset, change.after);
            }
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(changes)
    }
}

fn edit_target(
    view: NesDebugView<'_>,
    space: NesMemory,
    address: usize,
) -> Result<(NesMemory, usize), NesEditError> {
    use NesMemory as M;
    if matches!(space, M::PrgRom | M::ChrRom) {
        return Err(NesEditError::Refused);
    }
    let len = view.memory_len(space);
    if len == 0 {
        return Err(NesEditError::Unavailable);
    }
    if address >= len {
        return Err(NesEditError::InvalidAddress);
    }
    match space {
        M::CpuBus if address < 0x2000 => Ok((M::Wram, address & 0x7ff)),
        M::CpuBus => Err(NesEditError::Refused),
        M::PpuBus => view
            .ppu_storage(u16::try_from(address).map_err(|_| NesEditError::InvalidAddress)?)
            .filter(|(region, _)| matches!(region, M::ChrRam | M::Ciram | M::BoardRam | M::Palette))
            .filter(|&(region, offset)| offset < view.memory_len(region))
            .ok_or(NesEditError::Refused),
        M::Palette => Ok((
            space,
            palette_index(0x3f00 | u16::try_from(address).unwrap_or(0)),
        )),
        _ => Ok((space, address)),
    }
}

fn edit_byte(machine: &mut NesMachine, space: NesMemory, offset: usize, value: u8) {
    use NesMemory as M;
    let ppu = &mut machine.ppu;
    let written = match space {
        M::Wram => machine.wram.set(offset, value),
        M::PrgRam => machine
            .cart
            .prg_ram_block_mut()
            .is_some_and(|ram| ram.set(offset, value)),
        M::ChrRam => machine
            .cart
            .chr_ram_block_mut()
            .is_some_and(|ram| ram.set(offset, value)),
        M::Ciram => ppu.ciram.set(offset, value),
        M::BoardRam => ppu.ciram.set(offset + 2048, value),
        M::Oam => ppu.oam.set(offset, value),
        M::Palette => ppu.palette.set(offset, value),
        M::SecondaryOam => {
            ppu.state.secondary_oam[offset] = value;
            true
        }
        M::CpuBus | M::PpuBus | M::PrgRom | M::ChrRom => false,
    };
    debug_assert!(written);
}

impl NesMachine {
    pub(super) fn debug_raster<X: crate::exec::Exec>(
        &self,
        exec: &mut crate::exec::Execution<'_, X>,
        hook: NesDebugHook<X>,
        at: u64,
    ) {
        if !X::OBSERVED {
            return;
        }
        let line = self.ppu.state.line;
        let dot = self.ppu.state.dot;
        if hook(
            exec.exec,
            NesDebugView(self),
            NesDebugEvent::Raster { line, dot },
            at,
        ) {
            exec.probe(&top_bus::ProbeEvent::Before {
                master: 0,
                addr: (u32::from(line) << 16) | u32::from(dot),
                kind: top_bus::CycleKind::Read,
                at,
            });
        }
    }

    pub(super) fn debug_after<X: crate::exec::Exec>(
        &self,
        exec: &mut crate::exec::Execution<'_, X>,
        hook: NesDebugHook<X>,
        at: u64,
        event: NesDebugEvent,
    ) {
        if !X::OBSERVED {
            return;
        }
        if hook(exec.exec, NesDebugView(self), event, at) {
            let (addr, value) = event.operand().unwrap_or_default();
            let kind = if matches!(
                event,
                NesDebugEvent::Cpu { write: true, .. }
                    | NesDebugEvent::Ppu { write: true, .. }
                    | NesDebugEvent::Storage { write: true, .. }
            ) {
                top_bus::CycleKind::Write
            } else {
                top_bus::CycleKind::Read
            };
            exec.probe(&top_bus::ProbeEvent::After {
                master: 0,
                addr,
                size: top_bus::Size::Byte,
                pc: Some(u32::from(self.registers().pc)),
                data: u32::from(value),
                kind,
                at,
            });
        }
    }

    pub(super) fn dma_ppu_accesses(
        &self,
        (v, oam_addr, cooldown): (u16, u8, u8),
        addr: u16,
        value: u8,
        write: bool,
    ) -> [Option<NesDebugEvent>; 2] {
        let ppu = &self.ppu.state;
        let mut events = [None; 2];
        if !(0x2000..=0x3fff).contains(&addr) {
            return events;
        }
        let timing = self.config.profile.timing();
        let (current_line, _) = self.ppu.current_dot_position(timing);
        let refreshing_oam = PpuRevision::from_timing(timing).has_forced_oam_refresh()
            && (265..=310).contains(&current_line);
        match addr & 7 {
            4 if write && ppu.oam_addr == oam_addr.wrapping_add(1)
                || !write && !ppu.rendering_line(timing) && !refreshing_oam =>
            {
                events[0] = Some(NesDebugEvent::Storage {
                    space: NesMemory::Oam,
                    offset: usize::from(oam_addr),
                    value,
                    write,
                });
            }
            7 if !write && cooldown == 0 && ppu.ppudata_read_cooldown == 6 => {
                events[0] = Some(NesDebugEvent::Ppu {
                    address: v,
                    value: ppu.read_buffer,
                    write: false,
                    render: false,
                });
                if v >= 0x3f00 {
                    let offset = palette_index(v);
                    events[1] = Some(NesDebugEvent::Storage {
                        space: NesMemory::Palette,
                        offset,
                        value: self.ppu.palette.get(offset).unwrap_or(0) & 0x3f,
                        write: false,
                    });
                }
            }
            _ => {}
        }
        events
    }
}

/// Use the same live PPU operation and immutable journal as the dot observer.
pub(super) fn ppu_register_effect(
    ppu: &mut super::ppu_regs::PpuRegs,
    board: &mut NesBoard,
    cycle: u64,
    timing: top_time::NesTimingProfile,
    addr: u16,
    action: top_6502::Direction,
    journal: &mut Vec<NesDebugEvent>,
) -> u8 {
    let v = ppu.state.v & 0x3fff;
    let (state, mut bus) = ppu_capture(ppu, board, cycle, journal);
    bus.render = false;
    bus.palette_port = (addr & 7 == 7 && v >= 0x3f00).then_some(v);
    let revision = PpuRevision::from_timing(timing);
    match action {
        top_6502::Direction::Read => Ppu::read_reg(state, addr, revision, &mut bus),
        top_6502::Direction::Write(value) => {
            Ppu::write_reg(state, addr, value, revision, &mut bus);
            value
        }
    }
}

fn ppu_capture<'a>(
    ppu: &'a mut super::ppu_regs::PpuRegs,
    board: &'a mut NesBoard,
    cycle: u64,
    journal: &'a mut Vec<NesDebugEvent>,
) -> (&'a mut super::PpuRegState, PpuBusCapture<'a>) {
    (
        &mut ppu.state,
        PpuBusCapture {
            board,
            ciram: &mut ppu.ciram,
            oam: &mut ppu.oam,
            palette: &mut ppu.palette,
            cycle,
            render: true,
            palette_port: None,
            journal,
        },
    )
}

// Captures real PPU strobes. Logical bus and physical internal-RAM accesses
// share the same ordered journal, including multiple accesses within one dot.
struct PpuBusCapture<'a> {
    board: &'a mut NesBoard,
    ciram: &'a mut MemBlock,
    oam: &'a mut MemBlock,
    palette: &'a mut MemBlock,
    cycle: u64,
    render: bool,
    palette_port: Option<u16>,
    journal: &'a mut Vec<NesDebugEvent>,
}

impl PpuBusCapture<'_> {
    fn window_start(&self, address: u16) -> usize {
        if self.ciram.len() == 4096 {
            usize::from(address & 0x0800)
        } else {
            0
        }
    }

    fn storage(&mut self, space: NesMemory, offset: usize, value: u8, write: bool) {
        self.journal.push(NesDebugEvent::Storage {
            space,
            offset,
            value,
            write,
        });
    }
}

impl PpuBus for PpuBusCapture<'_> {
    fn observe_addr(&mut self, address: u16) {
        let addr14 = address & 0x3fff;
        let mmc3_before = match &*self.board {
            NesBoard::Mmc3(board) => Some((board.config().revision, board.save_state())),
            _ => None,
        };
        let tier2_before = match &*self.board {
            NesBoard::Tier2(board) => board.peek_a12_filter(),
            _ => None,
        };
        self.board.observe_ppu_addr(addr14, self.cycle);
        let high = (addr14 & 0x1000) != 0;
        let (irq_clocked, a12_low_edges) = match (mmc3_before, tier2_before) {
            (Some((revision, before)), _) => {
                let was_high = (before.signals & 0x01) != 0;
                let clocked = match revision {
                    super::Mmc3Revision::DxRom => false,
                    super::Mmc3Revision::McAcc => !high && was_high && before.prescaler == 0,
                    super::Mmc3Revision::Standard
                    | super::Mmc3Revision::Mmc6
                    | super::Mmc3Revision::Alternate => {
                        high && !was_high && before.a12_low_edges == 3
                    }
                };
                (clocked, before.a12_low_edges)
            }
            (None, Some((was_high, low_edges, ready))) => (high && !was_high && ready, low_edges),
            (None, None) => (false, 0),
        };
        self.journal.push(NesDebugEvent::PpuAddr {
            address: addr14,
            render: self.render,
            irq_clocked,
            a12_low_edges,
        });
    }

    fn read_vram(&mut self, address: u16) -> u8 {
        let address = address & 0x3fff;
        let start = self.window_start(address);
        let window = self.ciram.bytes()[start..start + 2048]
            .try_into()
            .expect("CIRAM window fits its backing block");
        let value = self.board.read_ppu(address, window, self.cycle);
        self.journal.push(NesDebugEvent::Ppu {
            address,
            value,
            write: false,
            render: self.render,
        });
        value
    }

    fn write_vram(&mut self, address: u16, value: u8) {
        let address = address & 0x3fff;
        let start = self.window_start(address);
        let mut window = [0; 2048];
        window.copy_from_slice(&self.ciram.bytes()[start..start + 2048]);
        self.board
            .write_ppu(address, value, &mut window, self.cycle);
        let original = &self.ciram.bytes()[start..start + 2048];
        if window.as_slice() != original {
            let written = self.ciram.write(start, &window);
            debug_assert!(written);
        }
        self.journal.push(NesDebugEvent::Ppu {
            address,
            value,
            write: true,
            render: self.render,
        });
    }

    fn read_oam(&self, index: u8) -> u8 {
        self.oam.get(usize::from(index)).unwrap_or(0)
    }

    fn read_oam_mut(&mut self, index: u8) -> u8 {
        let offset = usize::from(index);
        let value = self.oam.get(offset).unwrap_or(0);
        self.storage(NesMemory::Oam, offset, value, false);
        value
    }

    fn write_oam(&mut self, index: u8, value: u8) {
        let offset = usize::from(index);
        let written = self.oam.set(offset, value);
        debug_assert!(written);
        self.storage(NesMemory::Oam, offset, value, true);
    }

    fn read_palette(&self, index: usize) -> u8 {
        self.palette.get(index & 0x1f).unwrap_or(0) & 0x3f
    }

    fn read_palette_mut(&mut self, index: usize) -> u8 {
        let offset = index & 0x1f;
        let value = self.palette.get(offset).unwrap_or(0) & 0x3f;
        self.storage(NesMemory::Palette, offset, value, false);
        value
    }

    fn write_palette(&mut self, index: usize, value: u8) {
        let offset = index & 0x1f;
        let value = value & 0x3f;
        let written = self.palette.set(offset, value);
        debug_assert!(written);
        if let Some(address) = self.palette_port {
            self.journal.push(NesDebugEvent::Ppu {
                address,
                value,
                write: true,
                render: false,
            });
        } else {
            self.storage(NesMemory::Palette, offset, value, true);
        }
    }
}

impl NesMachine {
    pub(super) fn debug_dot<X: crate::exec::Exec>(
        &mut self,
        exec: &mut crate::exec::Execution<'_, X>,
        hook: NesDebugHook<X>,
        at: u64,
        output: &mut impl top_bus::av::FrameSink,
        journal: &mut Vec<NesDebugEvent>,
    ) -> super::ppu_regs::DotEvent {
        let revision = PpuRevision::from_timing(self.config.profile.timing());
        let secondary = secondary_access(&self.ppu.state, revision);
        let rendering_dot = (self.ppu.state.line < 240
            || self.ppu.state.line == revision.pre_render_line())
            && self.ppu.state.effective_rendering();
        let (state, mut bus) =
            ppu_capture(&mut self.ppu, &mut self.cart, self.board.m2_cycle, journal);
        bus.render = rendering_dot;
        let dot = Ppu::tick_dot(state, revision, at, &mut bus, output);
        for event in journal.drain(..) {
            self.debug_after(exec, hook, at, event);
        }
        if let Some((offset, count, write)) = secondary {
            for index in offset..offset + count {
                let value = self.ppu.state.secondary_oam[index];
                self.debug_after(
                    exec,
                    hook,
                    at,
                    NesDebugEvent::Storage {
                        space: NesMemory::SecondaryOam,
                        offset: index,
                        value,
                        write,
                    },
                );
            }
        }
        dot
    }
}

// Secondary OAM is internal to the PPU state. Report the latch's accesses
// from the pre-dot pipeline phase, including stores of an unchanged byte.
// The evaluation-done bit is from top-ppu/src/state.rs and the latch phases
// are in top-ppu/src/{pipeline,sprites}.rs.
fn secondary_access(
    state: &super::PpuRegState,
    revision: PpuRevision,
) -> Option<(usize, usize, bool)> {
    let line = state.line;
    let dot = state.dot;
    let prerender = line == revision.pre_render_line();
    if prerender && dot == 1 {
        return Some((0, 32, true));
    }
    if !state.effective_rendering() || (line >= 240 && !prerender) {
        return None;
    }
    match dot {
        0 | 321..=340 => Some((0, 1, false)),
        2..=64 if line < 240 && dot & 1 == 0 => Some((usize::from((dot - 2) >> 1), 1, true)),
        66..=256 if line < 240 && dot & 1 == 0 => {
            const EVALUATION_DONE: u8 = 1 << 4;
            let evaluating = state.render_flags & EVALUATION_DONE == 0;
            let write = evaluating && (state.eval_copy_rem != 0 || state.eval_sec_count < 8);
            Some((usize::from(state.eval_sec_idx & 0x1f), 1, write))
        }
        257..=320 => {
            let slot_dot = dot - 257;
            let offset = usize::from(slot_dot >> 3) * 4 + usize::from((slot_dot & 7).min(3));
            Some((offset, 1, false))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Play;
    use alloc::vec;
    use core::num::NonZeroU64;
    use top_time::Time;

    fn system(chr_rom: bool, mapper: u8) -> System<Nes> {
        let mut rom = vec![0; 16 + 0x8000 + usize::from(chr_rom) * 0x2000];
        rom[..4].copy_from_slice(b"NES\x1a");
        rom[4] = 2;
        rom[5] = u8::from(chr_rom);
        rom[6] = mapper << 4 | 0x0a;
        rom[8] = 1;
        rom[16..19].copy_from_slice(&[0x4c, 0, 0x80]);
        rom[16 + 0x7ffc..16 + 0x7ffe].copy_from_slice(&[0, 0x80]);
        System::nes_power_on_ines(super::super::NesConfig::ntsc(), &rom, NonZeroU64::MIN).unwrap()
    }

    #[test]
    fn space_geometry_and_immutable_peeks_cover_rom_ram_and_four_screen() {
        for chr_rom in [false, true] {
            let mut system = system(chr_rom, 0);
            let config = system.nes_config();
            let at = config.profile.timebase().vblank_start_line();
            let edge = (u64::from(at) * 341 + 2) * config.profile.timebase().ppu_dot_ticks();
            assert!(matches!(
                system.nes_run_until_video(&mut Play, Time::nes(edge), &mut ()),
                crate::RunOutcome::Reached(_)
            ));
            let view = system.nes_debug_view();
            for (space, len) in NesMemory::ALL.into_iter().zip([
                65536,
                16384,
                2048,
                32768,
                8192,
                if chr_rom { 8192 } else { 0 },
                if chr_rom { 0 } else { 8192 },
                2048,
                32,
                256,
                32,
                2048,
            ]) {
                assert_eq!(view.memory_len(space), len, "{space:?}");
                assert!(view.peek(space, len).is_none());
                if len != 0 {
                    assert!(view.peek(space, len - 1).is_some());
                }
            }
            assert!(view.state().raster.vblank);
            let before = system.machine.sys.ppu.state;
            assert_eq!(view.peek(NesMemory::CpuBus, 0x2002).unwrap() & 0x80, 0x80);
            assert_eq!(
                view.peek(NesMemory::CpuBus, 0x2007),
                Some(before.read_buffer)
            );
            assert_eq!(system.machine.sys.ppu.state, before);
        }
    }

    #[test]
    fn mapper_peeks_preserve_irq_filter_and_registers() {
        let mut system = system(true, 4);
        system.machine.sys.cart.write_cpu(0x8000, 0x86, 0);
        system.machine.sys.cart.write_cpu(0x8001, 0x01, 1);
        let before = system.machine.sys.cart.save_state().mmc3;
        let view = system.nes_debug_view();
        for address in [0x0000, 0x1000, 0x0000, 0x3000] {
            assert!(view.peek(NesMemory::PpuBus, address).is_some());
        }
        assert!(view.peek(NesMemory::CpuBus, 0x8000).is_some());
        assert_eq!(system.machine.sys.cart.save_state().mmc3, before);
    }
    #[derive(Default)]
    struct Signals(u8);

    impl crate::Rewind for Signals {
        type Mark = u8;
        fn mark(&mut self) -> Self::Mark {
            self.0
        }
        fn rewind(&mut self, &mark: &u8) {
            self.0 = mark;
        }
    }

    impl top_bus::Observer for Signals {
        const ENABLED: bool = true;
        type Reason = Vec<crate::RuleMatch<()>>;
        fn event(&mut self, _: u8, _: &top_bus::Event) {}
        fn apply(&mut self, _: u16, _: &top_bus::Apply) {}
        fn reserve(&mut self, _: u16, _: &top_bus::Reservation) {}
        fn probe(&mut self, _: &top_bus::ProbeEvent, _: bool) -> top_bus::Flow<Self::Reason> {
            top_bus::Flow::Continue
        }
    }

    fn collect_signals(
        inspect: &mut crate::Inspect<Signals>,
        _: NesDebugView<'_>,
        event: NesDebugEvent,
        _: u64,
    ) -> bool {
        if let NesDebugEvent::Signals(bits) = event {
            inspect.obs.0 |= bits;
        }
        false
    }

    #[test]
    fn scheduler_observes_nmi_irq_and_sprite_zero_transitions() {
        let mut system = system(false, 0);
        let machine = &mut system.machine.sys;
        let chr = machine.cart.chr_ram_block_mut().unwrap();
        assert!(chr.write(16, &[0xff; 8]));
        assert!(chr.write(0x1020, &[0xff; 16]));
        assert!(machine.ppu.ciram.write(0, &[1; 960]));
        assert!(machine.ppu.oam.write(0, &[10, 2, 0, 16]));
        for sprite in 1..64 {
            assert!(machine.ppu.oam.set(sprite * 4, 0xff));
        }
        machine.ppu.state.ctrl = 0x88;
        machine.ppu.state.mask = 0x1e;
        let mut inspect = crate::Inspect::trace(Signals::default(), crate::TableKind::Exact);
        inspect.stopping = true;
        let mut recovery = system.slot();
        let mut equality = system.slot();
        for _ in 0..3 {
            let at = system.next_frame_cut();
            let result = system.run_debug_frame(
                &mut inspect,
                at,
                &mut super::super::NesFrameWorkspace {
                    recovery: &mut recovery,
                    equality: &mut equality,
                },
                (None, None),
                &mut DebugOutput,
                Some(collect_signals),
            );
            assert!(result.frame_cut);
        }
        assert_eq!(inspect.obs.0, 7);
    }

    struct DebugOutput;

    impl top_bus::av::FrameSink for DebugOutput {
        fn span(&mut self, _: top_bus::av::Span, _: &[top_bus::av::PixelCode]) {}
    }

    impl crate::Rewind for DebugOutput {
        type Mark = ();
        fn mark(&mut self) {}
        fn rewind(&mut self, (): &()) {}
    }
}
