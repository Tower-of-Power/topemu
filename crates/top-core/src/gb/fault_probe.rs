// SPDX-License-Identifier: MPL-2.0
//! Passive Game Boy guest faults (#838, ADR-0025). Used by the standalone
//! SM83 debugger on DMG and CGB board rows.
//!
//! | Address | Witness |
//! |---|---|
//! | $0000–$7FFF, $A000–$BFFF | Cartridge bank selection, SRAM gate |
//! | $0134–$014D | Header checksum |
//! | $8000–$9FFF, $FE00–$FEFF | VRAM and OAM arbitration, DMG IDU drives |
//! | $C000–$FDFF, $FF80–$FFFE | Physical WRAM and HRAM initialisation |
//! | $FF40, $FF46, $FF69/$FF6B | LCD power, DMA ownership, palette data gate |
//!
//! 1. Bus rules observe the decoder at the CPU strobe, including redirected
//!    transfers. The IDU rule observes the actual corruption event [1,2].
//! 2. A suppressed HALT fetch increment and an illegal-opcode lock come from
//!    SM83 retirement. STOP warns on monochrome and on native colour when
//!    KEY1 is unarmed, IE enables a source or P1 selects a group [1,3].
//! 3. SRAM left enabled means a gated, battery-backed SRAM write gate was
//!    opened by the guest and remains open at a logical frame boundary.
//!    A save routine that spans a boundary can legitimately produce this warning.
//! 4. RAM tracking follows granted physical byte accesses, including WRAM
//!    echo aliases. Cold-start tracking ends on a reset, load or host edit.
//!    Only opcode/operand, data and stack reads count as uses [1,3].
//! 5. A fixed or driven $FF is distinct from $FF sampled on an undriven
//!    cartridge bus. Header bounds are checked before physical mirroring [4].
//!
//! Existing U-2001 covers the CGB switch duration. Diagnostics report the
//! core's model outcomes and do not resolve hardware timing unknowns.
//!
//! [1] `crates/top-core/src/gb/board.rs:145`, `:1237` and `crates/top-core/src/gb/mod.rs:1910`, `:2315`.
//! [2] `crates/top-gb-ppu/src/lib.rs:348`, `:362`.
//! [3] `crates/top-sm83/src/lib.rs:421`, `:520`.
//! [4] `crates/top-cart/src/gb/mod.rs:229`; `crates/top-core/src/gb/cart/mod.rs:1260`.
//!
//! Stage 2 implementation from in-repo specifications and tests.

use alloc::{vec, vec::Vec};
use top_bus::guest::{
    GuestAccess, GuestCause, GuestCpu, GuestDetail, GuestDiagnostic, GuestDiagnosticKind as Rule,
};
use top_sm83::{Completion, Dormant, Idu, Kind, Proposal, Role};

use super::{
    ArbitrationStrobe, BootRom, Bus, CpuAccessDecision, GbMapperKind, Machine,
    board::{bus_of, dma_blocks_oam, ppu_blocks_vram, same_source_bus},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Mark {
    reported: u64,
    found_len: usize,
    journal_len: usize,
    ram_armed: bool,
    pc: Option<u16>,
    sram_enable: Option<GuestCause>,
}

#[derive(Debug)]
pub(super) struct FaultProbe {
    state: Mark,
    found: Vec<GuestDiagnostic>,
    delivered: usize,
    written: Vec<bool>,
    journal: Vec<usize>,
    rom_limit: Option<usize>,
    ram_limit: Option<usize>,
    checksum_bad: bool,
}

impl FaultProbe {
    pub(super) fn new(machine: &Machine, cold: bool) -> Self {
        let cart = &machine.cart;
        let rom = cart.rom();
        let base = if cart.config().mapper == GbMapperKind::Mmm01 && !cart.config().menu_at_start {
            rom.len().saturating_sub(0x8000)
        } else {
            0
        };
        let header = rom.get(base + 0x134..=base + 0x14d);
        let rom_limit = header.and_then(|header| match header[0x14] {
            code @ 0..=8 => Some(0x8000 << code),
            0x52 => Some(72 * 0x4000),
            0x53 => Some(80 * 0x4000),
            0x54 => Some(96 * 0x4000),
            _ => None,
        });
        // MBC2 has built-in nibble RAM independent of the external RAM size byte.
        let sram_limit = if cart.config().mapper == GbMapperKind::Mbc2 {
            Some(512)
        } else {
            header.and_then(|header| {
                [0, 2048, 8192, 32768, 131_072, 65_536]
                    .get(usize::from(header[0x15]))
                    .copied()
            })
        };
        let checksum_bad = header.is_some_and(|header| {
            let expected = header[..25]
                .iter()
                .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
            header[25] != expected
        });
        Self {
            state: Mark {
                ram_armed: cold,
                ..Mark::default()
            },
            found: Vec::new(),
            delivered: 0,
            written: if cold {
                vec![false; machine.wram.bytes().len() + machine.hram.bytes().len()]
            } else {
                Vec::new()
            },
            journal: Vec::new(),
            rom_limit,
            ram_limit: sram_limit,
            checksum_bad,
        }
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            found_len: self.found.len(),
            journal_len: self.journal.len(),
            ..self.state
        }
    }

    pub(super) fn rewind(&mut self, to: Mark) {
        debug_assert!(to.journal_len <= self.journal.len());
        self.state = to;
        self.found.truncate(to.found_len);
        for index in self.journal.drain(to.journal_len..) {
            self.written[index] = false;
        }
    }

    pub(super) fn commit(&mut self) {
        self.journal.clear();
    }

    pub(super) const fn ram_armed(&self) -> bool {
        self.state.ram_armed
    }

    pub(super) const fn reset(&mut self) {
        self.state.ram_armed = false;
        self.state.pc = None;
        self.state.sram_enable = None;
    }

    pub(super) fn rearm(&mut self) {
        self.state.reported = 0;
        self.found.clear();
        self.delivered = 0;
    }

    pub(super) fn found(&self) -> &[GuestDiagnostic] {
        self.found.as_slice()
    }

    pub(super) fn take(&mut self) -> Vec<GuestDiagnostic> {
        // The session drains findings after the pass, outside any mark/rewind pair.
        let pending = self.found[self.delivered..].to_vec();
        self.delivered = self.found.len();
        pending
    }

    pub(super) const fn instruction(&mut self, pc: u16) {
        self.state.pc = Some(pc);
    }

    fn emit(
        &mut self,
        kind: Rule,
        access: GuestAccess,
        address: u16,
        at: u64,
        cause: Option<GuestCause>,
    ) {
        let bit = 1u64 << (kind as u8);
        if self.state.reported & bit == 0 {
            self.state.reported |= bit;
            self.found.push(GuestDiagnostic {
                kind,
                access,
                cpu: GuestCpu::Sm83,
                address: u32::from(address),
                at,
                cause,
                detail: GuestDetail::None,
            });
        }
    }

    fn pc(&self, fallback: u16) -> u16 {
        self.state.pc.unwrap_or(fallback)
    }

    fn cause(&self, addr: u16, value: u8, at: u64) -> GuestCause {
        GuestCause {
            pc: self.state.pc.map(u32::from),
            address: u32::from(addr),
            value: u32::from(value),
            at,
        }
    }

    pub(super) fn header(&mut self, at: u64) {
        if self.checksum_bad {
            self.emit(
                Rule::GbBadHeaderChecksum,
                GuestAccess::Read,
                0x014d,
                at,
                None,
            );
        }
    }

    pub(super) fn frame_end(&mut self, at: u64) {
        if let Some(cause) = self.state.sram_enable {
            self.emit(
                Rule::GbSramLeftEnabled,
                GuestAccess::Write,
                0xa000,
                at,
                Some(cause),
            );
        }
    }

    pub(super) fn sram_control(
        &mut self,
        enabled: bool,
        was_enabled: bool,
        addr: u16,
        value: u8,
        at: u64,
    ) {
        if !enabled {
            self.state.sram_enable = None;
        } else if !was_enabled {
            self.state.sram_enable = Some(self.cause(addr, value, at));
        }
    }

    pub(super) fn corruption(&mut self, addr: u16, idu: Idu, at: u64) {
        if matches!(idu, Idu::Inc | Idu::Dec) {
            self.emit(
                Rule::GbOamCorruption,
                GuestAccess::Write,
                addr,
                at,
                Some(self.cause(addr, 0, at)),
            );
        }
    }

    pub(super) fn retired(
        &mut self,
        machine: &Machine,
        proposal: Proposal,
        completion: Completion,
        stop: bool,
        at: u64,
    ) {
        if matches!(machine.cpu.dormant(), Some(Dormant::Locked)) && proposal.role == Role::Opcode {
            self.emit(
                Rule::GbIllegalOpcode,
                GuestAccess::Fetch,
                proposal.addr,
                at,
                None,
            );
        }
        if proposal.role != Role::Dummy {
            return;
        }
        let pc = self.pc(proposal.addr.wrapping_sub(1));
        if machine.cpu.proposal().is_some_and(|next| {
            next.kind == Kind::Fetch && next.role == Role::Opcode && next.idu == Idu::None
        }) {
            self.emit(Rule::GbHaltBug, GuestAccess::Fetch, pc, at, None);
        }
        if stop {
            if machine.profile().is_monochrome() {
                self.emit(Rule::GbStopOnDmg, GuestAccess::Fetch, pc, at, None);
            } else if machine.is_native_cgb()
                && (!matches!(completion, Completion::SpeedSwitch { .. })
                    || machine.board.ie_reg & 0x1f != 0
                    || machine.joypad.select != 0x30)
            {
                self.emit(Rule::GbInvalidSpeedSwitch, GuestAccess::Fetch, pc, at, None);
            }
        }
    }

    pub(super) fn open_bus_fetch(&mut self, addr: u16, at: u64) {
        self.emit(Rule::GbOpenBusRst38, GuestAccess::Fetch, addr, at, None);
    }

    pub(super) fn arbitrate(
        &mut self,
        strobe: &ArbitrationStrobe,
        proposal: Proposal,
        decision: CpuAccessDecision,
        at: u64,
    ) {
        if matches!(decision, CpuAccessDecision::Hold) {
            return;
        }
        let bus = bus_of(strobe.profile, proposal.addr);
        let write = proposal.kind == Kind::Write;
        let rule = match bus {
            Bus::Vram if write && ppu_blocks_vram(strobe, proposal.kind) => {
                Rule::GbVramWriteInMode3
            }
            Bus::Oam if dma_blocks_oam(strobe, proposal.kind) => Rule::GbDmaBusConflict,
            Bus::Oam if write && !strobe.ppu_oam_write_open => Rule::GbOamWriteInLockedMode,
            Bus::Vram if ppu_blocks_vram(strobe, proposal.kind) => return,
            _ if same_source_bus(strobe, proposal.addr) => Rule::GbDmaBusConflict,
            _ => return,
        };
        self.access(rule, proposal, proposal.addr, at);
    }

    fn access(&mut self, rule: Rule, proposal: Proposal, addr: u16, at: u64) {
        let access = match proposal.kind {
            Kind::Fetch => GuestAccess::Fetch,
            Kind::Write => GuestAccess::Write,
            _ => GuestAccess::Read,
        };
        self.emit(
            rule,
            access,
            addr,
            at,
            Some(self.cause(proposal.addr, proposal.data, at)),
        );
    }

    pub(super) fn transfer(&mut self, machine: &Machine, proposal: Proposal, addr: u16, at: u64) {
        let write = proposal.kind == Kind::Write;
        match addr {
            0x0000..=0x7fff if !write => {
                let overlay =
                    machine.board.boot_overlay && BootRom::covers_addr(machine.profile(), addr);
                if !overlay
                    && self.rom_limit.is_some_and(|limit| {
                        machine
                            .cart
                            .selected_rom_offset(addr)
                            .is_some_and(|offset| offset >= limit)
                    })
                {
                    self.access(Rule::GbBankOutOfRange, proposal, addr, at);
                }
            }
            0xa000..=0xbfff => {
                if machine.cart.sram_gate_blocks(addr, !write) {
                    self.access(Rule::GbSramDisabledAccess, proposal, addr, at);
                } else if machine
                    .cart
                    .selected_sram_bank(addr)
                    .is_some_and(|(bank, size)| {
                        self.ram_limit
                            .is_some_and(|limit| usize::from(bank) * size >= limit)
                    })
                {
                    self.access(Rule::GbBankOutOfRange, proposal, addr, at);
                }
            }
            0xc000..=0xfdff if self.state.ram_armed => {
                self.ram(proposal, machine.wram_offset(addr), addr, at);
            }
            0xff80..=0xfffe if self.state.ram_armed => {
                let offset = machine.wram.bytes().len() + usize::from(addr - 0xff80);
                self.ram(proposal, offset, addr, at);
            }
            0xff40
                if write
                    && proposal.data & 0x80 == 0
                    && machine.ppu.lcd_enabled()
                    && machine.ppu.physical_mode() != 1 =>
            {
                self.access(Rule::GbLcdOffOutsideVblank, proposal, addr, at);
            }
            0xff69 | 0xff6b if machine.ppu.cram_visible() && !machine.ppu.cram_open() => {
                self.access(Rule::GbCgbPaletteInMode3, proposal, addr, at);
            }
            _ => {}
        }
    }

    fn ram(&mut self, proposal: Proposal, offset: usize, addr: u16, at: u64) {
        if self.written[offset] {
            return;
        }
        if proposal.kind == Kind::Write {
            self.written[offset] = true;
            self.journal.push(offset);
        } else if matches!(
            proposal.role,
            Role::Opcode | Role::Operand | Role::Data | Role::Stack
        ) {
            self.access(Rule::GbUninitialisedRam, proposal, addr, at);
        }
    }
}
