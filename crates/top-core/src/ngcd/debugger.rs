// SPDX-License-Identifier: MPL-2.0
//! Debugger access to a Neo Geo CD at an exclusive cut.
//!
//! The stoppable run follows ADR-0013 §§2–3. The read views borrow storage and
//! decode the 68000 map without strobing a device: a peek at a port answers
//! nothing rather than a value that would differ from the bus read. The audio
//! of a stoppable run is published once, for the retained prefix only.
use super::{HYPOTHESIS_SOURCE, MAIN, Ngcd, NgcdMachine, SOUND, TABLE, board};
use crate::{
    Composition, DebugRegisterChange, DebugRegisterId, DebugRegisterPoke, DebugRegisterPokeError,
    DebugWriteMemoryError, Exec, Execution, Inspect, Rewind, RuleMatch, RunOutcome, System,
    exec::{
        Boundary, DebugHistory, Pass, RunMark, flatten, match_announced, site_order, take_ties,
    },
};
use alloc::vec::Vec;
use top_bus::Observer;
use top_lspc::Fetch;
use top_state::Slot;
use top_time::Time;

/// A Neo Geo CD processor, in the order of its bus masters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgcdCpu {
    /// The 68000 main CPU.
    Main,
    /// The Z80 sound CPU.
    Sound,
}

/// Physical storage the debugger borrows at a cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgcdDebugMemory {
    /// 2 MiB program RAM at `0x000000`.
    Program,
    /// The installed system ROM, mapped at `0xc00000`.
    SystemRom,
    /// Both palette banks, bank 0 first.
    Palette,
    /// 4 MiB sprite tile RAM, reached through the upload window.
    Sprite,
    /// 1 MiB ADPCM sample RAM.
    Pcm,
    /// 128 KiB fix-layer RAM.
    Fix,
    /// 64 KiB Z80 RAM.
    SoundRam,
    /// The built-in memory card.
    Card,
    /// Backup RAM decoded at `0xd00000`.
    Backup,
}

fn z80_value(regs: &top_z80::Registers, reg: top_z80::DebugRegister) -> u64 {
    use top_z80::DebugRegister as ZReg;
    match reg {
        ZReg::A => u64::from(regs.a),
        ZReg::F => u64::from(regs.f),
        ZReg::Bc => u64::from(regs.bc),
        ZReg::De => u64::from(regs.de),
        ZReg::Hl => u64::from(regs.hl),
        ZReg::AfAlt => u64::from(regs.af_alt),
        ZReg::BcAlt => u64::from(regs.bc_alt),
        ZReg::DeAlt => u64::from(regs.de_alt),
        ZReg::HlAlt => u64::from(regs.hl_alt),
        ZReg::Ix => u64::from(regs.ix),
        ZReg::Iy => u64::from(regs.iy),
        ZReg::Sp => u64::from(regs.sp),
        ZReg::Pc => u64::from(regs.pc),
        ZReg::I => u64::from(regs.i),
        ZReg::R => u64::from(regs.r),
        ZReg::Im => u64::from(regs.im),
        ZReg::Iff1 => u64::from(regs.iff1),
        ZReg::Iff2 => u64::from(regs.iff2),
        ZReg::Wz | ZReg::Q | ZReg::Ei | ZReg::P => 0,
    }
}

/// The space a debugger edit names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgcdWriteSpace {
    /// A physical block, addressed by byte offset into its backing storage.
    Storage(NgcdDebugMemory),
    /// The 68000 map, resolved to program RAM backing only.
    Main,
    /// The Z80 map, all of it RAM.
    Sound,
}

/// One contiguous byte range for [`System::ngcd_debug_write_memory`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgcdMemoryWrite {
    pub space: NgcdWriteSpace,
    pub address: u64,
    pub bytes: Vec<u8>,
}

/// One changed range of an admitted edit: the submitted space and address with
/// the exact stored before and after images.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgcdMemoryChange {
    pub space: NgcdWriteSpace,
    pub address: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

pub(super) fn retain_boundary<X: Exec>(
    exec: &mut Execution<'_, X>,
    master: u8,
    at: u64,
    handler_pc: Option<u32>,
) {
    let index = usize::from(master) * 2 + usize::from(handler_pc.is_some());
    exec.boundaries[index] = Some(Boundary::with_time(
        master,
        exec.time(at),
        handler_pc,
        exec.irq_at[usize::from(master)],
    ));
}

impl System<Ngcd> {
    /// The debugger epoch. An edit that changes the machine advances it, which
    /// invalidates retained receipts and the history of the stop.
    #[must_use]
    pub const fn ngcd_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    /// The raster grid the event viewer places a tick on (T-NEO-DBG4): ticks per dot, dots
    /// per line, lines per field and the physical line the field cut falls on. These are
    /// the LSPC's own constants, so a viewer's line and dot agree with the beam.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // 384, 264 and 248 fit.
    pub const fn ngcd_beam_grid() -> (u64, u32, u32, u32) {
        (
            top_lspc::BoardGrid::NGCD.dot(),
            top_lspc::DOTS as u32,
            top_lspc::LINES as u32,
            top_lspc::FIELD_CUT_LINE as u32,
        )
    }

    /// The watchdog period in NGCD ticks, for the bus telemetry panel.
    #[must_use]
    pub const fn ngcd_watchdog_ticks() -> u64 {
        board::WATCHDOG_TICKS
    }

    /// The program RAM offset behind a 68000 address, when it decodes to RAM.
    #[must_use]
    pub fn ngcd_debug_program_offset(&self, address: u32) -> Option<usize> {
        let sys = &self.machine.sys;
        board::Memory::debug_main_ram(&sys.controls, usize::try_from(address).ok()?)
            .map(|(_, offset)| offset)
    }

    /// Write bytes into RAM at this canonical cut, atomically.
    ///
    /// Writable: program, sprite, PCM, fix and Z80 RAM, and the 68000 and Z80
    /// maps where they decode to those. System ROM, palette RAM, the memory card
    /// and backup RAM answer `Refused`: ROM is never a byte poke, the card and
    /// backup RAM belong to the save path, and palette RAM is a video device
    /// view. A 68000 map byte that is not program RAM (a port, the vector
    /// overlay, an upload window) answers `Refused` too. A write into the four
    /// bytes at the 68000's instruction boundary refills its prefetch.
    ///
    /// Only bytes that differ are reported, merged into contiguous changes. An
    /// edit that changes nothing is `Ok` and moves no epoch.
    ///
    /// # Errors
    /// The refusal reason. Nothing is applied on error.
    ///
    /// # Panics
    /// Only if a range validated here is inconsistent with its storage.
    pub fn ngcd_debug_write_memory(
        &mut self,
        writes: &[NgcdMemoryWrite],
    ) -> Result<Vec<NgcdMemoryChange>, DebugWriteMemoryError> {
        use alloc::collections::BTreeSet;

        if self.machine.canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        let mut resolved: Vec<(usize, usize, u8, usize, usize)> = Vec::new();
        let mut seen = BTreeSet::new();
        for (index, write) in writes.iter().enumerate() {
            for (i, &byte) in write.bytes.iter().enumerate() {
                let address = write
                    .address
                    .checked_add(i as u64)
                    .ok_or(DebugWriteMemoryError::InvalidTarget)?;
                let (block, offset) = self.resolve_write(write.space, address)?;
                if !seen.insert((block, offset)) {
                    return Err(DebugWriteMemoryError::InvalidTarget);
                }
                resolved.push((block, offset, byte, index, i));
            }
        }
        let memory = &self.machine.sys.memory;
        let mut changes: Vec<NgcdMemoryChange> = Vec::new();
        let mut moved: Vec<(usize, usize, u8)> = Vec::new();
        for &(block, offset, after, index, i) in &resolved {
            let before = memory.ram[block].bytes()[offset];
            if before == after {
                continue;
            }
            moved.push((block, offset, after));
            let write = &writes[index];
            let address = write.address + i as u64;
            if let Some(last) = changes.last_mut()
                && last.space == write.space
                && last.address + last.before.len() as u64 == address
            {
                last.before.push(before);
                last.after.push(after);
            } else {
                changes.push(NgcdMemoryChange {
                    space: write.space,
                    address,
                    before: alloc::vec![before],
                    after: alloc::vec![after],
                });
            }
        }
        // A byte of the 68000's four-byte instruction window needs the window
        // image after the edit, read before anything moves.
        let mut refill = None;
        if let Some(pc) = self.machine.sys.main.debug_boundary_running_pc() {
            let sys = &self.machine.sys;
            let mut window = [0u8; 4];
            let mut touched = false;
            for (i, slot) in (0..4u32).zip(window.iter_mut()) {
                let address = pc.wrapping_add(i) & 0xff_ffff;
                let ram = board::Memory::debug_main_ram(&sys.controls, address as usize);
                let edited = ram.and_then(|(block, offset)| {
                    moved
                        .iter()
                        .find(|&&(b, o, _)| b == block && o == offset)
                        .map(|&(.., after)| after)
                });
                touched |= edited.is_some();
                *slot = match edited {
                    Some(byte) => byte,
                    None => sys
                        .memory
                        .debug_main_byte(&sys.controls, address as usize)
                        .ok_or(DebugWriteMemoryError::Unavailable)?,
                };
            }
            if touched {
                refill = Some((
                    u16::from_be_bytes([window[0], window[1]]),
                    u16::from_be_bytes([window[2], window[3]]),
                ));
            }
        }
        for (block, offset, after) in moved {
            let ok = self.machine.sys.memory.ram[block].write(offset, &[after]);
            assert!(ok, "a validated debugger write stays inside its block");
        }
        if let Some((ir_ird, irc)) = refill {
            self.machine.sys.main.debug_refill_prefetch(ir_ird, irc);
        }
        if !changes.is_empty() {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(changes)
    }

    fn resolve_write(
        &self,
        space: NgcdWriteSpace,
        address: u64,
    ) -> Result<(usize, usize), DebugWriteMemoryError> {
        let sys = &self.machine.sys;
        let offset = usize::try_from(address).map_err(|_| DebugWriteMemoryError::InvalidTarget)?;
        let (block, limit) = match space {
            NgcdWriteSpace::Storage(storage) => {
                let block = match storage {
                    NgcdDebugMemory::Program => board::PROGRAM,
                    NgcdDebugMemory::Sprite => board::SPRITE,
                    NgcdDebugMemory::Pcm => board::PCM,
                    NgcdDebugMemory::Fix => board::FIX,
                    NgcdDebugMemory::SoundRam => board::SOUND_RAM,
                    NgcdDebugMemory::SystemRom
                    | NgcdDebugMemory::Palette
                    | NgcdDebugMemory::Card
                    | NgcdDebugMemory::Backup => return Err(DebugWriteMemoryError::Refused),
                };
                (block, sys.memory.ram[block].bytes().len())
            }
            NgcdWriteSpace::Main => {
                if address > 0xff_ffff {
                    return Err(DebugWriteMemoryError::InvalidTarget);
                }
                return board::Memory::debug_main_ram(&sys.controls, offset)
                    .ok_or(DebugWriteMemoryError::Refused);
            }
            NgcdWriteSpace::Sound => (board::SOUND_RAM, 0x1_0000),
        };
        if offset >= limit {
            return Err(DebugWriteMemoryError::InvalidTarget);
        }
        Ok((block, offset))
    }

    /// Poke a batch of architectural registers at this canonical cut,
    /// atomically. Both CPUs are validated first, so a refusal applies nothing.
    /// The epoch advances once when any projected value changed.
    ///
    /// # Errors
    /// The refusal reason. Nothing is applied on error.
    ///
    /// # Panics
    /// Only if a value validated here no longer fits its register.
    #[allow(clippy::too_many_lines)] // One atomic validate/apply pipeline, as on the Mega Drive.
    pub fn ngcd_debug_poke_registers(
        &mut self,
        pokes: &[DebugRegisterPoke],
    ) -> Result<Vec<DebugRegisterChange>, DebugRegisterPokeError> {
        use top_m68000::DebugRegister as MReg;
        use top_z80::DebugRegister as ZReg;

        if self.machine.canonical().is_err() {
            return Err(DebugRegisterPokeError::Provisional);
        }
        let mut m68k: Vec<(MReg, u64)> = Vec::new();
        let mut z80: Vec<(ZReg, u64)> = Vec::new();
        for poke in pokes {
            match poke.id {
                DebugRegisterId::M68k(reg) => {
                    let wide = match reg {
                        MReg::D(_) | MReg::A(_) | MReg::Usp | MReg::Ssp | MReg::A7 => {
                            poke.value > 0xffff_ffff
                        }
                        MReg::Sr | MReg::Ird | MReg::Irc | MReg::Au => false,
                        MReg::Pc => poke.value > 0x00ff_ffff || poke.value & 1 != 0,
                    };
                    if wide {
                        return Err(DebugRegisterPokeError::InvalidTarget);
                    }
                    m68k.push((reg, poke.value));
                }
                DebugRegisterId::Z80(reg) => {
                    let wide = match reg {
                        ZReg::A | ZReg::F | ZReg::I | ZReg::R | ZReg::Im => poke.value > 0xff,
                        ZReg::Iff1 | ZReg::Iff2 => poke.value > 1,
                        ZReg::Bc
                        | ZReg::De
                        | ZReg::Hl
                        | ZReg::AfAlt
                        | ZReg::BcAlt
                        | ZReg::DeAlt
                        | ZReg::HlAlt
                        | ZReg::Ix
                        | ZReg::Iy
                        | ZReg::Sp
                        | ZReg::Pc => poke.value > 0xffff,
                        ZReg::Wz | ZReg::Q | ZReg::Ei | ZReg::P => false,
                    };
                    if wide {
                        return Err(DebugRegisterPokeError::InvalidTarget);
                    }
                    z80.push((reg, poke.value));
                }
            }
        }
        let regs: Vec<MReg> = m68k.iter().map(|&(reg, _)| reg).collect();
        if !regs.is_empty() {
            self.machine
                .sys
                .main
                .debug_validate_registers(&regs)
                .map_err(|error| match error {
                    top_m68000::DebugPokeError::Unavailable => DebugRegisterPokeError::Unavailable,
                    top_m68000::DebugPokeError::Refused => DebugRegisterPokeError::Refused,
                    top_m68000::DebugPokeError::InvalidTarget => {
                        DebugRegisterPokeError::InvalidTarget
                    }
                })?;
        }
        if !z80.is_empty() {
            self.machine
                .sys
                .sound
                .debug_validate_registers(&z80)
                .map_err(|error| match error {
                    top_z80::DebugPokeError::Unavailable => DebugRegisterPokeError::Unavailable,
                    top_z80::DebugPokeError::Refused => DebugRegisterPokeError::Refused,
                    top_z80::DebugPokeError::InvalidTarget => DebugRegisterPokeError::InvalidTarget,
                })?;
        }
        // A PC poke refills the 68000 prefetch from the side-effect-free window.
        let refill = m68k
            .iter()
            .rev()
            .find(|&&(reg, _)| reg == MReg::Pc)
            .map(
                |&(_, pc)| -> Result<(u32, u16, u16), DebugRegisterPokeError> {
                    let pc = u32::try_from(pc).expect("a validated PC fits 24 bits");
                    let mut image = [0u8; 4];
                    for (i, byte) in (0..4u32).zip(image.iter_mut()) {
                        *byte = self
                            .ngcd_debug_main_byte(pc.wrapping_add(i) & 0xff_ffff)
                            .ok_or(DebugRegisterPokeError::Unavailable)?;
                    }
                    Ok((
                        pc,
                        u16::from_be_bytes([image[0], image[1]]),
                        u16::from_be_bytes([image[2], image[3]]),
                    ))
                },
            )
            .transpose()?;

        let m_before = self.machine.sys.main.registers();
        let pc_before = u64::from(self.machine.sys.main.debug_pc() & 0xff_ffff);
        let z_before = self.machine.sys.sound.state().regs;
        let applied: Vec<(MReg, u32)> = m68k
            .iter()
            .map(|&(reg, value)| (reg, u32::try_from(value & 0xffff_ffff).expect("masked")))
            .collect();
        self.machine
            .sys
            .main
            .debug_apply_registers(&applied, refill);
        self.machine.sys.sound.debug_apply_registers(&z80);
        let m_after = self.machine.sys.main.registers();
        let pc_after = u64::from(self.machine.sys.main.debug_pc() & 0xff_ffff);
        let z_after = self.machine.sys.sound.state().regs;

        let mut changes = Vec::new();
        let mut push = |id: DebugRegisterId, before: u64, after: u64| {
            if before != after {
                changes.push(DebugRegisterChange { id, before, after });
            }
        };
        for i in 0..8u8 {
            push(
                DebugRegisterId::M68k(MReg::D(i)),
                u64::from(m_before.d[usize::from(i)]),
                u64::from(m_after.d[usize::from(i)]),
            );
        }
        for i in 0..7u8 {
            push(
                DebugRegisterId::M68k(MReg::A(i)),
                u64::from(m_before.a[usize::from(i)]),
                u64::from(m_after.a[usize::from(i)]),
            );
        }
        push(
            DebugRegisterId::M68k(MReg::Usp),
            u64::from(m_before.usp),
            u64::from(m_after.usp),
        );
        push(
            DebugRegisterId::M68k(MReg::Ssp),
            u64::from(m_before.ssp),
            u64::from(m_after.ssp),
        );
        push(
            DebugRegisterId::M68k(MReg::Sr),
            u64::from(m_before.sr),
            u64::from(m_after.sr),
        );
        push(DebugRegisterId::M68k(MReg::Pc), pc_before, pc_after);
        for reg in [
            ZReg::A,
            ZReg::F,
            ZReg::Bc,
            ZReg::De,
            ZReg::Hl,
            ZReg::AfAlt,
            ZReg::BcAlt,
            ZReg::DeAlt,
            ZReg::HlAlt,
            ZReg::Ix,
            ZReg::Iy,
            ZReg::Sp,
            ZReg::Pc,
            ZReg::I,
            ZReg::R,
            ZReg::Im,
            ZReg::Iff1,
            ZReg::Iff2,
        ] {
            push(
                DebugRegisterId::Z80(reg),
                z80_value(&z_before, reg),
                z80_value(&z_after, reg),
            );
        }
        if !changes.is_empty() {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(changes)
    }

    /// The LSPC's VRAM as big-endian words. A peek: the address register stays put.
    #[must_use]
    pub fn ngcd_debug_vram(&self) -> &[u8] {
        self.machine.sys.memory.video.vram_bytes()
    }

    /// Latches and the beam at this cut, without strobing a port.
    #[must_use]
    pub fn ngcd_lspc_controls(&self) -> super::LspcControls {
        self.machine.sys.memory.video.controls(self.cut().edge)
    }

    /// One sprite tile through the CD fetch adapter: `[row][column]` of 4-bit pens.
    /// `None` when the tile is outside the 4 MiB sprite RAM.
    #[must_use]
    pub fn ngcd_debug_sprite_tile(&self, tile: u32) -> Option<[[u8; 16]; 16]> {
        let graphics = self.ngcd_graphics()?;
        let tiles = top_lspc::SPRITE_BYTES / 128;
        if usize::try_from(tile).ok()? >= tiles {
            return None;
        }
        Some(core::array::from_fn(|row| {
            core::array::from_fn(|col| {
                u8::try_from(graphics.sprite_pen(tile, row, col) & 15).unwrap_or(0)
            })
        }))
    }

    /// One fix tile through the CD fetch adapter. The CD store has no banks;
    /// `bank` is ignored. `None` above the 4,096 tiles of the 128 KiB RAM.
    #[must_use]
    pub fn ngcd_debug_fix_tile(&self, tile: u16, bank: u8) -> Option<[[u8; 8]; 8]> {
        let _ = bank;
        if tile >= 4096 {
            return None;
        }
        let graphics = self.ngcd_graphics()?;
        Some(core::array::from_fn(|row| {
            core::array::from_fn(|col| {
                u8::try_from(graphics.fix_pen(tile, 0, row, col) & 15).unwrap_or(0)
            })
        }))
    }

    fn ngcd_graphics(&self) -> Option<top_lspc::Graphics<'_>> {
        let memory = &self.machine.sys.memory;
        Some(top_lspc::Graphics {
            sprites: memory.ram[board::SPRITE].bytes().try_into().ok()?,
            fix: memory.ram[board::FIX].bytes().try_into().ok()?,
            zoom: memory.firmware.zoom.first_chunk()?,
        })
    }

    /// Borrow one physical storage block at this cut.
    #[must_use]
    pub fn ngcd_debug_memory(&self, storage: NgcdDebugMemory) -> &[u8] {
        let memory = &self.machine.sys.memory;
        match storage {
            NgcdDebugMemory::Program => memory.ram[board::PROGRAM].bytes(),
            NgcdDebugMemory::SystemRom => &memory.firmware.system,
            NgcdDebugMemory::Palette => memory.video.palette_bytes(),
            NgcdDebugMemory::Sprite => memory.ram[board::SPRITE].bytes(),
            NgcdDebugMemory::Pcm => memory.ram[board::PCM].bytes(),
            NgcdDebugMemory::Fix => memory.ram[board::FIX].bytes(),
            NgcdDebugMemory::SoundRam => memory.ram[board::SOUND_RAM].bytes(),
            NgcdDebugMemory::Card => memory.ram[board::CARD].bytes(),
            NgcdDebugMemory::Backup => memory.debug_backup(),
        }
    }

    /// How many sprites are vertically eligible on each displayed line, counted
    /// on the sprite list at this cut and with no limit (T-NEO-DBG7). Read only.
    #[must_use]
    pub fn ngcd_debug_sprite_lines(&self) -> [u16; top_lspc::HEIGHT] {
        self.machine.sys.memory.video.eligible_sprites_per_line()
    }

    /// Ticks of one 68000 clock on the NGCD grid, for the guest-fault detectors.
    #[must_use]
    pub const fn ngcd_main_cycle_ticks() -> u64 {
        2 * top_time::NgcdTimebase::MASTER
    }

    /// One byte of the 68000 map with no side effect, or `None` for a port.
    #[must_use]
    pub fn ngcd_debug_main_byte(&self, address: u32) -> Option<u8> {
        let sys = &self.machine.sys;
        sys.memory
            .debug_main_byte(&sys.controls, usize::try_from(address).ok()?)
    }

    /// One byte of the Z80 memory map. All 64 KiB are RAM on this board.
    #[must_use]
    pub fn ngcd_debug_sound_byte(&self, address: u16) -> u8 {
        self.machine.sys.memory.ram[board::SOUND_RAM].bytes()[usize::from(address)]
    }

    #[must_use]
    pub fn ngcd_main_registers(&self) -> top_m68000::Registers {
        self.machine.sys.main.registers()
    }

    #[must_use]
    pub fn ngcd_sound_registers(&self) -> top_z80::Registers {
        self.machine.sys.sound.state().regs
    }

    /// The current or pending 68000 instruction at a debugger cut.
    #[must_use]
    pub fn ngcd_main_debug_pc(&self) -> u32 {
        self.machine.sys.main.debug_pc() & 0xff_ffff
    }

    /// Instruction at the cut, including an end announced beyond it.
    #[must_use]
    pub fn ngcd_debug_location(&self, cpu: NgcdCpu) -> Option<u32> {
        let master = match cpu {
            NgcdCpu::Main => MAIN,
            NgcdCpu::Sound => SOUND,
        };
        let owed = self.receipts.epoch == self.debug_epoch
            && self.receipts.boundaries[usize::from(master) * 2].is_some();
        let sys = &self.machine.sys;
        match cpu {
            NgcdCpu::Main => sys.main.debug_location(owed).map(|pc| pc & 0xff_ffff),
            NgcdCpu::Sound => sys.sound.debug_location(owed).map(u32::from),
        }
    }

    /// Read-only snapshot of the YM2610 (FM, SSG, ADPCM-A, timers, LFO).
    #[must_use]
    pub fn ngcd_ym2610_snapshot(&self) -> top_opnb::OpnbSnapshot {
        self.machine.sys.audio.chip.inspect()
    }

    /// Read-only snapshot of the 68000–Z80 sound mailbox:
    /// `(command, reply, nmi_enabled, z80_released, sound_bus_held)`.
    #[must_use]
    pub const fn ngcd_sound_mailbox(&self) -> (u8, u8, bool, bool, bool) {
        let c = &self.machine.sys.controls;
        (
            c.sound.command(),
            c.sound.result(),
            c.sound.nmi_enabled(),
            c.sound.released,
            c.sound_requested(),
        )
    }

    /// Set the host-only YM2610 presentation mute/solo mask (T-NEO-DBG5).
    /// Canonical chip state, mixer state, savestate and PCM stay bit-identical.
    pub fn ngcd_set_ym2610_preview_mix(&mut self, mask: top_opnb::StemMask, solo_active: bool) {
        self.machine.sys.audio.set_preview_mix(mask, solo_active);
    }

    /// Whether a host-only YM2610 preview mix is active.
    #[must_use]
    pub const fn ngcd_has_preview_mix(&self) -> bool {
        self.machine.sys.audio.preview.is_some()
    }

    /// Take the host-only preview frames produced by the most recent run, if
    /// preview mixing is active. Returns `(first_index, frames)`.
    pub fn ngcd_take_preview_audio(&mut self) -> Option<(u64, Vec<[i16; 2]>)> {
        let preview = self.machine.sys.audio.preview.as_mut()?;
        if preview.frames.is_empty() {
            return None;
        }
        let frames = core::mem::take(&mut preview.frames);
        Some((preview.first, frames))
    }

    /// Whether the 68000 is parked for Z80-only sound-command testing.
    #[must_use]
    pub const fn ngcd_debug_hold_68000(&self) -> bool {
        self.machine.sys.hold_68000
    }

    /// Park or release the 68000 at a canonical cut so the Z80 sound driver can
    /// run without the 68000 (T-NEO-DBG5). Must be gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    pub fn ngcd_debug_set_hold_68000(&mut self, held: bool) -> Result<(), DebugWriteMemoryError> {
        if self.machine.canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        if self.machine.sys.hold_68000 != held {
            self.machine.sys.hold_68000 = held;
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(())
    }

    /// Clear 68000 sound-test hold on an external savestate load or integrity claim.
    pub fn ngcd_clear_hold_68000(&mut self) {
        self.machine.sys.hold_68000 = false;
    }

    /// Post a sound command byte directly to the Z80 command latch at the
    /// canonical cut, asserting Z80 NMI when enabled (T-NEO-DBG5). Must be
    /// gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    pub fn ngcd_debug_send_sound_command(
        &mut self,
        command: u8,
    ) -> Result<(), DebugWriteMemoryError> {
        if self.machine.canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        let cut = self.cut().edge;
        // Place the NMI edge strictly before the next Z80 sample at `cut` so
        // the Z80 observes it immediately upon resuming, matching a write that
        // committed before the cut.
        let at = cut.saturating_sub(1);
        self.machine.sys.controls.sound.post(command, at);
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Reset the Z80 and YM2610 at the canonical cut while preserving Z80 RAM
    /// and PCM RAM (T-NEO-DBG5). Releases the Z80 so the loaded sound driver
    /// restarts from `$0000`. Must be gated by `top-session`.
    ///
    /// # Errors
    /// Returns [`DebugWriteMemoryError::Provisional`] if the machine is not at
    /// a canonical cut.
    pub fn ngcd_debug_reset_sound(&mut self) -> Result<(), DebugWriteMemoryError> {
        use top_time::Timebase as _;
        if self.machine.canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        let cut = self.cut().edge;
        let sys = &mut self.machine.sys;
        sys.audio.silence_chip(cut);
        sys.audio.chip.reset_sound();
        sys.controls.sound.reset_released();
        sys.controls.records[1] = top_bus::Transaction::default();
        sys.sound = top_z80::Z80::new(
            super::SOUND_CPU,
            top_z80::Registers::power_on(),
            super::Grid.align_up(&super::SOUND_CLOCK, Time::ngcd(cut)),
        );
        self.receipts.boundaries[2..4].fill(None);
        self.receipts.irq_at[1] = None;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// [`Self::run_ngcd_stoppable`] that publishes the retained PCM once.
    ///
    /// A replay or a rejected tie pass rewinds the capture with the mixer, so
    /// the batch holds exactly the frames up to the returned cut.
    pub fn run_ngcd_stoppable_with_audio<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NgcdMachine>,
        endpoint: &mut Slot<NgcdMachine>,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let first = self.machine.sys.audio.mixer.index();
        self.machine.sys.audio.begin_capture(first);
        let outcome = self.run_ngcd_stoppable(inspect, target, recovery, endpoint);
        let retained = self.machine.sys.audio.mixer.index().saturating_sub(first);
        if let Some(capture) = self.machine.sys.audio.finish_capture(retained)
            && matches!(
                outcome,
                RunOutcome::Reached(_)
                    | RunOutcome::Stopped { .. }
                    | RunOutcome::DeviceStopped { .. }
                    | RunOutcome::MediaFault { .. }
            )
            && !capture.frames.is_empty()
        {
            audio.push(top_bus::av::PcmBatch {
                first,
                rate: top_audio::RATE,
                frames: &capture.frames,
            });
        }
        outcome
    }

    /// Run to the first stop or exclusive target, retaining only its prefix.
    ///
    /// The caller lends a recovery slot for the start and one for the
    /// provisional endpoint check (ADR-0013 §§2–3).
    #[allow(clippy::too_many_lines)] // Save, rewind and publish share one transaction.
    pub fn run_ngcd_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NgcdMachine>,
        endpoint: &mut Slot<NgcdMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if Ngcd::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| endpoint.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }
        if let Some(history) = inspect.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                inspect.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                inspect.resume.clear();
            }
        }
        self.validate_receipts();
        let entry = RunMark::take(inspect);
        let mut announced =
            match_announced(inspect, &self.receipts.boundaries, target.edge, &entry);
        let horizon = announced
            .iter()
            .map(|hit| hit.cut.edge)
            .fold(target.edge, u64::min);
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, Time::ngcd(horizon), &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.irq_at = self.receipts.irq_at;
        run.with_matches();
        let fault = Ngcd::run_interval(
            &mut self.machine.sys,
            &mut run,
            from.edge,
            Time::ngcd(horizon),
        )
        .err();
        if let Some(fault) = fault
            && fault.0.edge <= run.stop_at
        {
            return match self.retain_fault_prefix(
                &mut run,
                recovery,
                &entry,
                (from, from.edge),
                fault,
            ) {
                Ok((cut, fault)) => fault.outcome(cut),
                Err(error) => RunOutcome::StateError(error),
            };
        }
        let cut = Time::ngcd(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut announced, cut.edge, &mut ties);
        take_ties(&mut run.requests, cut.edge, &mut ties);
        let (boundaries, irq) = if run.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(run.exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retained = Execution::new_reference(run.exec, cut, &TABLE);
            retained.pass = Pass::Retain;
            retained.from = from.edge;
            retained.irq_at = self.receipts.irq_at;
            retained.with_matches();
            if let Err(fault) =
                Ngcd::run_interval(&mut self.machine.sys, &mut retained, from.edge, cut)
            {
                return match self.retain_fault_prefix(
                    &mut retained,
                    recovery,
                    &entry,
                    (from, from.edge),
                    fault,
                ) {
                    Ok((cut, fault)) => fault.outcome(cut),
                    Err(error) => RunOutcome::StateError(error),
                };
            }
            take_ties(&mut retained.requests, cut.edge, &mut ties);
            (retained.boundaries, retained.irq_at)
        } else {
            (run.boundaries, run.irq_at)
        };
        let inspect = run.exec;
        self.machine.set_cut(cut);
        if cut.edge != u64::MAX && self.machine.sys.next(cut.edge) == cut.edge {
            if let Err(error) = self.save(endpoint) {
                entry.restore(inspect);
                let error = top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            let mark = RunMark::take(inspect);
            self.machine.begin_provisional();
            let mut instant = Execution::new_reference(inspect, Time::ngcd(cut.edge + 1), &TABLE);
            instant.pass = Pass::Ties;
            instant.from = cut.edge;
            instant.irq_at = irq;
            instant.with_matches();
            let fault = Ngcd::run_interval(
                &mut self.machine.sys,
                &mut instant,
                cut.edge,
                Time::ngcd(cut.edge + 1),
            )
            .err();
            take_ties(&mut instant.requests, cut.edge, &mut ties);
            mark.restore(instant.exec);
            if let Err(error) = top_state::load(&mut self.machine, endpoint) {
                entry.restore(inspect);
                let error = top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            if let Some((_, fault)) = fault {
                self.receipts.retain(&boundaries, irq, cut);
                return fault.outcome(cut);
            }
        }
        self.receipts.retain(&boundaries, irq, cut);
        inspect.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            inspect.resume.clear();
        }
        let mut stops = flatten(ties, |_| None);
        stops.sort_by_key(|s| {
            (
                s.at.edge,
                match s.source {
                    top_bus::SourceId::Master(id) => id,
                    _ => u8::MAX,
                },
                site_order(s.site),
                s.occurrence,
                s.rule_id,
            )
        });
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if let Some((_, error)) = run.device_stop {
            RunOutcome::DeviceStopped {
                cut,
                errors: alloc::vec![(HYPOTHESIS_SOURCE, error)],
                stops,
            }
        } else if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
}
