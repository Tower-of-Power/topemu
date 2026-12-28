// SPDX-License-Identifier: MPL-2.0
//! Debugger access to a Neo Geo CD at an exclusive cut.
//!
//! The stoppable run follows ADR-0013 §§2–3. The read views borrow storage and
//! decode the 68000 map without strobing a device: a peek at a port answers
//! nothing rather than a value that would differ from the bus read. The audio
//! of a stoppable run is published once, for the retained prefix only.
use super::{MAIN, Ngcd, NgcdDebugExt, NgcdMachine, SOUND, TABLE, board, owner};
use crate::{
    Composition, DebugRegisterChange, DebugRegisterId, DebugRegisterPoke, DebugRegisterPokeError,
    DebugWriteMemoryError, Execution, Inspect, Rewind, RuleMatch, RunFault, RunOutcome, System,
    run::{Pass, RunMark, flatten, site_order, take_ties},
};
use alloc::vec::Vec;
use top_bus::Observer;
use top_lspc::Fetch;
use top_state::{Slot, StateError};
use top_time::Time;

/// Report a fault at the retained cut.
fn fault_outcome<R>(fault: RunFault, cut: Time) -> RunOutcome<R> {
    match fault {
        RunFault::UnknownHardware(evidence) => RunOutcome::UnknownHardware { cut, evidence },
        RunFault::Media(fault) => RunOutcome::MediaFault { cut, fault },
    }
}

/// Report a media fault whose prefix was replayed and published.
fn fault_prefix_outcome<R>(replayed: Result<(Time, RunFault), StateError>) -> RunOutcome<R> {
    match replayed {
        Ok((cut, fault)) => fault_outcome(fault, cut),
        Err(error) => RunOutcome::StateError(error),
    }
}

/// Board latches independent of the opt-in bus observer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgcdController {
    pub upload_area: u8,
    pub sprite_bank: u8,
    pub pcm_bank: u8,
    /// Bits 0 to 3 request sprite, PCM, Z80 and fix access respectively.
    pub requests: u8,
    pub rom_vectors: bool,
    pub cd_mask: u16,
    pub irq_status: u8,
    pub irq_pending: u8,
    pub decoder: NgcdDecoder,
    /// The busy latch can remain set on a zero count without a bus hold.
    pub dma_status: u16,
    pub release_edge: Option<u64>,
}

/// Indexed decoder registers and transfer endpoint before any read strobe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NgcdDecoder {
    pub ar: u8,
    pub ifctrl: u8,
    pub ifstat: u8,
    pub ctrl0: u8,
    pub ctrl1: u8,
    pub head: [u8; 4],
    pub pt: u16,
    pub wa: u16,
    pub dac: u16,
    pub dbc: u16,
    pub armed: bool,
    pub end: bool,
    pub deci: bool,
}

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

/// One contiguous byte range for [`NgcdDebugExt::ngcd_debug_write_memory`].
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

impl Ngcd {
    /// The raster grid the event viewer places a tick on (T-NEO-DBG4): ticks per dot, dots
    /// per line, lines per field and the physical line the field cut falls on. These are
    /// the LSPC's own constants, so a viewer's line and dot agree with the beam.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // 384, 264 and 248 fit.
    pub const fn beam_grid() -> (u64, u32, u32, u32) {
        (
            top_lspc::BoardGrid::NGCD.dot(),
            top_lspc::DOTS as u32,
            top_lspc::LINES as u32,
            top_lspc::FIELD_CUT_LINE as u32,
        )
    }

    /// The watchdog period in NGCD ticks, for the bus telemetry panel.
    #[must_use]
    pub const fn watchdog_ticks() -> u64 {
        board::WATCHDOG_TICKS
    }

    /// Ticks of one 68000 clock on the NGCD grid, for the guest-fault detectors.
    #[must_use]
    pub const fn main_cycle_ticks() -> u64 {
        2 * top_time::NgcdTimebase::MASTER
    }
}

impl NgcdDebugExt for System<Ngcd> {
    fn ngcd_debug_controller(&self) -> NgcdController {
        self.machine().controls.debug_controller()
    }

    fn ngcd_debug_epoch(&self) -> u64 {
        self.debug_epoch()
    }

    fn ngcd_debug_program_offset(&self, address: u32) -> Option<usize> {
        let sys = self.machine();
        board::Memory::debug_main_ram(&sys.controls, usize::try_from(address).ok()?)
            .map(|(_, offset)| offset)
    }

    fn ngcd_debug_write_memory(
        &mut self,
        writes: &[NgcdMemoryWrite],
    ) -> Result<Vec<NgcdMemoryChange>, DebugWriteMemoryError> {
        use alloc::collections::BTreeSet;

        if self.state().canonical().is_err() {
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
                let (block, offset) = resolve_write(self, write.space, address)?;
                if !seen.insert((block, offset)) {
                    return Err(DebugWriteMemoryError::InvalidTarget);
                }
                resolved.push((block, offset, byte, index, i));
            }
        }
        let memory = &self.machine().memory;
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
        let sys = self.machine();
        if sys.sound.debug_consumed_bytes().any(|at| {
            resolve_write(self, NgcdWriteSpace::Sound, u64::from(at)).is_ok_and(|target| {
                moved
                    .iter()
                    .any(|&(block, offset, _)| (block, offset) == target)
            })
        }) {
            return Err(DebugWriteMemoryError::Unavailable);
        }
        let refill = sys
            .main
            .debug_prefetch_edit(
                |address| {
                    let (block, offset) =
                        board::Memory::debug_main_ram(&sys.controls, address as usize)?;
                    moved
                        .iter()
                        .find(|&&(b, o, _)| b == block && o == offset)
                        .map(|&(.., after)| after)
                },
                |address| sys.memory.debug_main_byte(&sys.controls, address as usize),
            )
            .map_err(|_| DebugWriteMemoryError::Unavailable)?;
        self.access(&owner::KEY).edit_with(
            |_| DebugWriteMemoryError::Provisional,
            |machine| {
                for (block, offset, after) in moved {
                    let ok = machine.memory.ram[block].write(offset, &[after]);
                    assert!(ok, "a validated debugger write stays inside its block");
                }
                if let Some(edit) = &refill {
                    machine.main.debug_apply_prefetch_edit(edit);
                }
                let edited = !changes.is_empty();
                Ok((changes, edited))
            },
        )
    }

    #[allow(clippy::too_many_lines)] // One atomic validate/apply pipeline, as on the Mega Drive.
    fn ngcd_debug_poke_registers(
        &mut self,
        pokes: &[DebugRegisterPoke],
    ) -> Result<Vec<DebugRegisterChange>, DebugRegisterPokeError> {
        use top_m68000::DebugRegister as MReg;
        use top_z80::DebugRegister as ZReg;

        if self.state().canonical().is_err() {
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
            self.machine()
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
            self.machine()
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

        self.access(&owner::KEY).edit_with(
            |_| DebugRegisterPokeError::Provisional,
            |machine| {
                let m_before = machine.main.registers();
                let pc_before = u64::from(machine.main.debug_pc() & 0xff_ffff);
                let z_before = machine.sound.state().regs;
                let applied: Vec<(MReg, u32)> = m68k
                    .iter()
                    .map(|&(reg, value)| (reg, u32::try_from(value & 0xffff_ffff).expect("masked")))
                    .collect();
                machine.main.debug_apply_registers(&applied, refill);
                machine.sound.debug_apply_registers(&z80);
                let m_after = machine.main.registers();
                let pc_after = u64::from(machine.main.debug_pc() & 0xff_ffff);
                let z_after = machine.sound.state().regs;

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
                let edited = !changes.is_empty();
                Ok((changes, edited))
            },
        )
    }

    fn ngcd_debug_vram(&self) -> &[u8] {
        self.machine().memory.video.vram_bytes()
    }

    fn ngcd_lspc_controls(&self) -> super::LspcControls {
        self.machine().memory.video.controls(self.cut().edge)
    }

    fn ngcd_lspc_hit_test(&self, x: usize, y: usize) -> Option<super::LspcHitTest> {
        let sys = self.machine();
        let fetch = graphics(self)?;
        sys.memory.video.hit_test(&fetch, x, y)
    }

    fn ngcd_debug_sprite_tile(&self, tile: u32) -> Option<[[u8; 16]; 16]> {
        let graphics = graphics(self)?;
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

    fn ngcd_debug_fix_tile(&self, tile: u16, bank: u8) -> Option<[[u8; 8]; 8]> {
        let _ = bank;
        if tile >= 4096 {
            return None;
        }
        let graphics = graphics(self)?;
        Some(core::array::from_fn(|row| {
            core::array::from_fn(|col| {
                u8::try_from(graphics.fix_pen(tile, 0, row, col) & 15).unwrap_or(0)
            })
        }))
    }

    fn ngcd_debug_memory(&self, storage: NgcdDebugMemory) -> &[u8] {
        let memory = &self.machine().memory;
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

    fn ngcd_debug_sprite_lines(&self) -> [u16; top_lspc::HEIGHT] {
        self.machine().memory.video.eligible_sprites_per_line()
    }

    fn ngcd_debug_main_byte(&self, address: u32) -> Option<u8> {
        let sys = self.machine();
        sys.memory
            .debug_main_byte(&sys.controls, usize::try_from(address).ok()?)
    }

    fn ngcd_debug_sound_byte(&self, address: u16) -> u8 {
        self.machine().memory.ram[board::SOUND_RAM].bytes()[usize::from(address)]
    }

    fn ngcd_main_registers(&self) -> top_m68000::Registers {
        self.machine().main.registers()
    }

    fn ngcd_sound_registers(&self) -> top_z80::Registers {
        self.machine().sound.state().regs
    }

    fn ngcd_main_debug_pc(&self) -> u32 {
        self.machine().main.debug_pc() & 0xff_ffff
    }

    fn ngcd_debug_location(&self, cpu: NgcdCpu) -> Option<u32> {
        let master = match cpu {
            NgcdCpu::Main => MAIN,
            NgcdCpu::Sound => SOUND,
        };
        let owed = self.receipts().instruction_end_announced(master);
        let sys = self.machine();
        match cpu {
            NgcdCpu::Main => sys.main.debug_location(owed).map(|pc| pc & 0xff_ffff),
            NgcdCpu::Sound => sys.sound.debug_location(owed).map(u32::from),
        }
    }

    fn ngcd_ym2610_snapshot(&self) -> top_opnb::OpnbSnapshot {
        self.machine().audio.chip.inspect()
    }

    fn ngcd_sound_mailbox(&self) -> (u8, u8, bool, bool, bool) {
        let c = &self.machine().controls;
        (
            c.sound.command(),
            c.sound.result(),
            c.sound.nmi_enabled(),
            c.sound.released,
            c.sound_requested(),
        )
    }

    fn ngcd_set_ym2610_preview_mix(&mut self, mask: top_opnb::StemMask, solo_active: bool) {
        self.access(&owner::KEY)
            .with_auxiliary(|machine| machine.audio.set_preview_mix(mask, solo_active));
    }

    fn ngcd_has_preview_mix(&self) -> bool {
        self.machine().audio.preview.is_some()
    }

    fn ngcd_take_preview_audio(&mut self) -> Option<(u64, Vec<[i16; 2]>)> {
        self.access(&owner::KEY).with_auxiliary(|machine| {
            let preview = machine.audio.preview.as_mut()?;
            if preview.frames.is_empty() {
                return None;
            }
            let frames = core::mem::take(&mut preview.frames);
            Some((preview.first, frames))
        })
    }

    fn ngcd_debug_hold_68000(&self) -> bool {
        self.machine().hold_68000
    }

    fn ngcd_debug_set_hold_68000(&mut self, held: bool) -> Result<(), DebugWriteMemoryError> {
        self.access(&owner::KEY).edit_with(
            |_| DebugWriteMemoryError::Provisional,
            |machine| {
                let changed = machine.hold_68000 != held;
                machine.hold_68000 = held;
                Ok(((), changed))
            },
        )
    }

    fn ngcd_clear_hold_68000(&mut self) {
        // The hold is a host switch outside the savestate, so clearing it moves no epoch.
        self.access(&owner::KEY)
            .with_auxiliary(|machine| machine.hold_68000 = false);
    }

    fn ngcd_debug_send_sound_command(&mut self, command: u8) -> Result<(), DebugWriteMemoryError> {
        // Place the NMI edge strictly before the next Z80 sample at the cut so
        // the Z80 observes it immediately upon resuming, matching a write that
        // committed before the cut.
        let at = self.cut().edge.saturating_sub(1);
        self.access(&owner::KEY).edit_with(
            |_| DebugWriteMemoryError::Provisional,
            |machine| {
                machine.controls.sound.post(command, at);
                Ok(((), true))
            },
        )
    }

    fn ngcd_debug_reset_sound(&mut self) -> Result<(), DebugWriteMemoryError> {
        use top_time::Timebase as _;
        let cut = self.cut().edge;
        // The new epoch also retires the Z80 boundaries earlier runs announced.
        self.access(&owner::KEY).edit_with(
            |_| DebugWriteMemoryError::Provisional,
            |sys| {
                sys.audio.silence_chip(cut);
                sys.audio.chip.reset_sound();
                sys.controls.sound.reset_released();
                sys.controls.records[1] = top_bus::Transaction::default();
                sys.sound = top_z80::Z80::new(
                    super::SOUND_CPU,
                    top_z80::Registers::power_on(),
                    super::Grid.align_up(&super::SOUND_CLOCK, Time::ngcd(cut)),
                );
                Ok(((), true))
            },
        )
    }

    fn run_ngcd_stoppable_with_audio<O, R>(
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
        let first = self.machine().audio.mixer.index();
        self.access(&owner::KEY)
            .with_auxiliary(|machine| machine.audio.begin_capture(first));
        let outcome = self.run_ngcd_stoppable(inspect, target, recovery, endpoint);
        let retained = self.machine().audio.mixer.index().saturating_sub(first);
        if let Some(capture) = self
            .access(&owner::KEY)
            .with_auxiliary(|machine| machine.audio.finish_capture(retained))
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

    #[allow(clippy::too_many_lines)] // Save, rewind and publish share one transaction.
    fn run_ngcd_stoppable<O, R>(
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
        if Ngcd::reference_bounds(self.machine(), from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .state()
            .canonical()
            .and_then(|()| endpoint.check(self.state()))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }
        inspect.prepare_history(self.history_stamp(), |a, b| a == b);
        let entry = RunMark::take(inspect);
        // `run_until` keeps its announcements in the system, so start from those.
        let mut accepted = self.receipts();
        let mut announced = accepted.match_through(inspect, target);
        let horizon = announced
            .iter()
            .map(|hit| hit.cut.edge)
            .fold(target.edge, u64::min);
        let mut access = self.access(&owner::KEY);
        let mut pass = access.begin_pass();
        let mut run = Execution::new_reference(inspect, Time::ngcd(horizon), &TABLE)
            .with_observer_matches(from.edge, Pass::Armed, &accepted);
        let fault =
            Ngcd::run_interval(pass.machine_mut(), &mut run, from.edge, Time::ngcd(horizon)).err();
        if let Some(fault) = fault
            && fault.0.edge <= run.stop_at()
        {
            return fault_prefix_outcome(
                access.retain_fault_prefix(inspect, &TABLE, recovery, &entry, from, fault),
            );
        }
        let mut report = run.finish();
        let cut = Time::ngcd(report.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut announced, cut.edge, &mut ties);
        take_ties(&mut report.hits, cut.edge, &mut ties);
        if report.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(inspect);
            if let Err(error) = access.restore_recovery(recovery) {
                return RunOutcome::StateError(error);
            }
            let mut pass = access.begin_pass();
            let mut retained = Execution::new_reference(inspect, cut, &TABLE)
                .with_observer_matches(from.edge, Pass::Retain, &accepted);
            if let Err(fault) =
                Ngcd::run_interval(pass.machine_mut(), &mut retained, from.edge, cut)
            {
                return fault_prefix_outcome(
                    access.retain_fault_prefix(inspect, &TABLE, recovery, &entry, from, fault),
                );
            }
            let mut retained = retained.finish();
            take_ties(&mut retained.hits, cut.edge, &mut ties);
            report.receipts = retained.receipts;
            pass.commit(cut);
        } else {
            pass.commit(cut);
        }
        if cut.edge != u64::MAX && self.machine().next(cut.edge) == cut.edge {
            if let Err(error) = self.save(endpoint) {
                entry.restore(inspect);
                let error = self
                    .access(&owner::KEY)
                    .restore_recovery(recovery)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            // The tie pass starts from what the retained prefix announced.
            let carried = accepted.accept(&report.receipts, cut);
            debug_assert!(carried);
            let mark = RunMark::take(inspect);
            let mut access = self.access(&owner::KEY);
            let mut pass = access.begin_pass();
            let mut instant = Execution::new_reference(inspect, Time::ngcd(cut.edge + 1), &TABLE)
                .with_observer_matches(cut.edge, Pass::Ties, &accepted);
            let fault = Ngcd::run_interval(
                pass.machine_mut(),
                &mut instant,
                cut.edge,
                Time::ngcd(cut.edge + 1),
            )
            .err();
            take_ties(&mut instant.finish().hits, cut.edge, &mut ties);
            mark.restore(inspect);
            if let Err(error) = access.restore_recovery(endpoint) {
                entry.restore(inspect);
                let error = access.restore_recovery(recovery).err().unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            if let Some((_, fault)) = fault {
                let published = self.access(&owner::KEY).accept_receipts(&report.receipts);
                debug_assert!(published);
                return fault_outcome(fault, cut);
            }
        }
        let published = self.access(&owner::KEY).accept_receipts(&report.receipts);
        debug_assert!(published);
        inspect.accept_history(self.history_stamp(), cut != from);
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
        if let Some(stop) = report.device_stop {
            RunOutcome::DeviceStopped {
                cut,
                errors: alloc::vec![(stop.source, stop.error)],
                stops,
            }
        } else if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
}

fn resolve_write(
    system: &System<Ngcd>,
    space: NgcdWriteSpace,
    address: u64,
) -> Result<(usize, usize), DebugWriteMemoryError> {
    let sys = system.machine();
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

fn graphics(system: &System<Ngcd>) -> Option<top_lspc::Graphics<'_>> {
    let memory = &system.machine().memory;
    Some(top_lspc::Graphics {
        sprites: memory.ram[board::SPRITE].bytes().try_into().ok()?,
        fix: memory.ram[board::FIX].bytes().try_into().ok()?,
        zoom: memory.firmware.zoom.first_chunk()?,
    })
}
