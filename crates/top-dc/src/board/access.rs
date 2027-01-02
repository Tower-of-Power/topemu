// SPDX-License-Identifier: MPL-2.0
//! # Accesses by physical address
//!
//! ## Overview
//!
//! The processor, and the DMA channels, reach everything through these
//! functions. Addresses are physical and aligned to the size of the access.
//! [`crate::map`] says what is where.
//!
//! ## Behaviour and quirks
//!
//! 1. An access touches a register once, whatever its size. A narrower read
//!    gives the bytes of its place in the register, a narrower write leaves
//!    zeros in the others. The documents allow only 4-byte accesses for most
//!    registers and do not say what others do (U-5286).
//! 2. A burst to registers is eight 4-byte accesses.
//! 3. The three inputs of the tile accelerator take only writes of 32 bytes
//!    and cannot be read. Official \[1] §2.2.2, §3.4. Other writes are lost,
//!    reads give 0 (choice, U-5286).
//! 4. While the drive channel of the DMA is busy, the boot and flash ROM read
//!    0, writes are lost, and an error interrupt comes. Official \[1] §2.6.3.
//!    A read that the processor's cache covers does not come here.
//! 5. An access to `0040_0000..=005F_5FFF` raises an error interrupt.
//!    Official \[1] §8.5.2. It reads 0, like every other address without a
//!    target (choice, U-5283).
//! 6. No modem and no expansion device is connected. An access there raises
//!    the time-out interrupt of the G2 bus (official \[1] §4.2) and reads all
//!    ones (choice, U-5283).
//!
//! References are those of the crate header.

use core::mem::size_of;

use top_aica::Side;
use top_gdrom::Register;
use top_holly::bus_dma::Channel;
use top_holly::core_regs as reg;
use top_holly::core_regs::SoftReset;
use top_holly::sb::{SB_SFRES, SFRES_KEY, error};
use top_holly::ta_bin::TileAccelerator;
use top_holly::vram::{self, Path};
use top_holly::yuv::YuvConverter;
use top_state::MemBlock;

use super::{Board, DriveUnit, Memories};
use crate::expansion::{G2Expansion, MODEM_BASE};
use crate::map::{Target, decode};

/// The G2 and the graphics registers, as offsets in the DMA block.
const G2: u32 = 0x400;
const GRAPHICS: u32 = 0x800;
/// Bit that starts a list in `TA_LIST_INIT` and `TA_LIST_CONT`.
const LIST_START: u32 = 1 << 31;
/// Bytes of a register.
const WORD: usize = size_of::<u32>();
/// Bytes of a burst.
pub(super) const BURST: usize = 32;

impl Board {
    /// Reads a byte.
    pub fn read8(&mut self, address: u32, memory: &mut Memories<'_>) -> u8 {
        u8::from_le_bytes(self.read(address, memory))
    }

    /// Reads two bytes.
    pub fn read16(&mut self, address: u32, memory: &mut Memories<'_>) -> u16 {
        u16::from_le_bytes(self.read(address, memory))
    }

    /// Reads four bytes.
    pub fn read32(&mut self, address: u32, memory: &mut Memories<'_>) -> u32 {
        u32::from_le_bytes(self.read(address, memory))
    }

    /// Reads a byte, routing G2 modem and expansion windows through `expansion`.
    pub fn read8_with_expansion<E: G2Expansion>(
        &mut self,
        address: u32,
        memory: &mut Memories<'_>,
        expansion: &mut E,
    ) -> u8 {
        let [byte, ..] = self
            .read_expanded(address, 1, memory, expansion)
            .to_le_bytes();
        byte
    }

    /// Reads two bytes, routing G2 modem and expansion windows through `expansion`.
    pub fn read16_with_expansion<E: G2Expansion>(
        &mut self,
        address: u32,
        memory: &mut Memories<'_>,
        expansion: &mut E,
    ) -> u16 {
        let [b0, b1, ..] = self
            .read_expanded(address, 2, memory, expansion)
            .to_le_bytes();
        u16::from_le_bytes([b0, b1])
    }

    /// Reads four bytes, routing G2 modem and expansion windows through `expansion`.
    pub fn read32_with_expansion<E: G2Expansion>(
        &mut self,
        address: u32,
        memory: &mut Memories<'_>,
        expansion: &mut E,
    ) -> u32 {
        self.read_expanded(address, 4, memory, expansion)
    }

    /// Writes a byte, routing G2 modem and expansion windows through `expansion`.
    pub fn write8_with_expansion<E: G2Expansion>(
        &mut self,
        address: u32,
        value: u8,
        memory: &mut Memories<'_>,
        expansion: &mut E,
    ) {
        self.write_expanded(address, 1, u32::from(value), memory, expansion);
    }

    /// Writes two bytes, routing G2 modem and expansion windows through `expansion`.
    pub fn write16_with_expansion<E: G2Expansion>(
        &mut self,
        address: u32,
        value: u16,
        memory: &mut Memories<'_>,
        expansion: &mut E,
    ) {
        self.write_expanded(address, 2, u32::from(value), memory, expansion);
    }

    /// Writes four bytes, routing G2 modem and expansion windows through `expansion`.
    pub fn write32_with_expansion<E: G2Expansion>(
        &mut self,
        address: u32,
        value: u32,
        memory: &mut Memories<'_>,
        expansion: &mut E,
    ) {
        self.write_expanded(address, 4, value, memory, expansion);
    }

    fn read_expanded<E: G2Expansion>(
        &mut self,
        address: u32,
        width: u8,
        memory: &mut Memories<'_>,
        expansion: &mut E,
    ) -> u32 {
        let target = decode(address);
        if let Some(physical) = expansion_physical(target) {
            if let Some(value) = expansion.read(physical, width) {
                self.sync_expansion_lines(expansion);
                return value;
            }
            self.irq.raise_error(error::G2_CPU_ACCESS_TIME_OUT);
            return u32::MAX;
        }
        match width {
            1 => u32::from(self.read8(address, memory)),
            2 => u32::from(self.read16(address, memory)),
            _ => self.read32(address, memory),
        }
    }

    fn write_expanded<E: G2Expansion>(
        &mut self,
        address: u32,
        width: u8,
        value: u32,
        memory: &mut Memories<'_>,
        expansion: &mut E,
    ) {
        let target = decode(address);
        if let Some(physical) = expansion_physical(target) {
            if expansion.write(physical, width, value) {
                self.sync_expansion_lines(expansion);
            } else {
                self.irq.raise_error(error::G2_CPU_ACCESS_TIME_OUT);
            }
            return;
        }
        match width {
            1 => self.write8(address, value.to_le_bytes()[0], memory),
            2 => {
                let [b0, b1, ..] = value.to_le_bytes();
                self.write16(address, u16::from_le_bytes([b0, b1]), memory);
            }
            _ => self.write32(address, value, memory),
        }
    }

    /// Reads 32 bytes.
    pub fn read_burst(&mut self, address: u32, memory: &mut Memories<'_>) -> [u8; BURST] {
        if let Target::MainRam(at) = decode(address) {
            return load(memory.main.bytes(), at, 0);
        }
        let mut data = [0; BURST];
        for (at, word) in (address..).step_by(WORD).zip(data.chunks_exact_mut(WORD)) {
            word.copy_from_slice(&self.read::<WORD>(at, memory));
        }
        data
    }

    /// Writes a byte.
    pub fn write8(&mut self, address: u32, value: u8, memory: &mut Memories<'_>) {
        self.write(address, value.to_le_bytes(), memory);
    }

    /// Writes two bytes.
    pub fn write16(&mut self, address: u32, value: u16, memory: &mut Memories<'_>) {
        self.write(address, value.to_le_bytes(), memory);
    }

    /// Writes four bytes.
    pub fn write32(&mut self, address: u32, value: u32, memory: &mut Memories<'_>) {
        self.write(address, value.to_le_bytes(), memory);
    }

    /// Writes 32 bytes, as the store queues do.
    ///
    /// # Panics
    ///
    /// When the texture memory is too short.
    pub fn write_burst(&mut self, address: u32, data: &[u8; BURST], memory: &mut Memories<'_>) {
        match decode(address) {
            Target::MainRam(at) => store(memory.main, at, data),
            Target::TaParameters(_) => {
                let words = words(data);
                self.with_irq(|board, irq| {
                    board.ta.feed(&words, &mut board.core, memory.texture, irq);
                });
            }
            Target::TaYuv(_) => self.with_irq(|board, irq| {
                board.yuv.feed(data, &mut board.core, memory.texture, irq);
            }),
            Target::TaTexture(at) => {
                let path = self.ta_dma.texture_path(address);
                vram::write(memory.texture, path, at, data);
            }
            _ => {
                for (at, word) in (address..).step_by(WORD).zip(words(data)) {
                    self.write32(at, word, memory);
                }
            }
        }
    }

    fn read<const N: usize>(&mut self, address: u32, memory: &mut Memories<'_>) -> [u8; N] {
        let target = decode(address);
        match target {
            Target::MainRam(at) => load(memory.main.bytes(), at, 0),
            Target::Texture64(at) => vram::read(memory.texture.bytes(), Path::Wide, at),
            Target::Texture32(at) => vram::read(memory.texture.bytes(), Path::Narrow, at),
            Target::SoundRam(at) => each(at, |at| self.sound.read_memory(at, memory.sound.bytes())),
            Target::BootRom(_) | Target::Flash(_) if self.rom_shut() => [0; N],
            Target::BootRom(at) => load(memory.boot, at, 0xFF),
            Target::Flash(at) => {
                self.settle_flash(memory.flash);
                each(at, |at| self.flash.read(self.now, at, memory.flash.bytes()))
            }
            _ => {
                let bytes = self.read_register(target).to_le_bytes();
                each(address, |at| bytes[at as usize % WORD])
            }
        }
    }

    fn write<const N: usize>(&mut self, address: u32, data: [u8; N], memory: &mut Memories<'_>) {
        let target = decode(address);
        match target {
            Target::MainRam(at) => store(memory.main, at, &data),
            Target::Texture64(at) => vram::write(memory.texture, Path::Wide, at, &data),
            Target::Texture32(at) => vram::write(memory.texture, Path::Narrow, at, &data),
            Target::SoundRam(at) => {
                for (at, byte) in (at..).zip(data) {
                    self.sound.write_memory(at, byte, memory.sound);
                }
            }
            Target::BootRom(_) => {
                self.rom_shut();
            }
            Target::Flash(at) => {
                if self.rom_shut() {
                    return;
                }
                self.settle_flash(memory.flash);
                for (at, byte) in (at..).zip(data) {
                    self.flash.write(self.now, at, byte, memory.flash.bytes());
                }
            }
            _ => {
                let mut bytes = [0; WORD];
                for (at, byte) in (address as usize..).zip(data) {
                    bytes[at % WORD] = byte;
                }
                self.write_register(target, u32::from_le_bytes(bytes), memory);
            }
        }
    }

    /// Finishes the work of the flash ROM that is over.
    fn settle_flash(&mut self, array: &mut MemBlock) {
        if self.flash.deadline().is_some_and(|end| end <= self.now) {
            let _ = array.update(0, array.len(), |bytes| {
                self.flash.settle(self.now, bytes);
            });
        }
    }

    /// Whether the drive's DMA keeps the ROMs away (quirk 4).
    fn rom_shut(&mut self) -> bool {
        let shut = self.bus_dma.busy(Channel::Drive);
        if shut {
            self.irq.raise_error(error::G1_ROM_FLASH_ACCESS_DURING_DMA);
        }
        shut
    }

    fn read_register(&mut self, target: Target) -> u32 {
        match target {
            Target::GdRom(at) => Register::from_offset(at).map_or(0, |register| {
                self.with_drive(|drive| drive.read(register)).into()
            }),
            Target::AicaRegisters(at) => {
                let value = self.sound.read(at & !3);
                self.update_lines();
                value.into()
            }
            Target::Modem(_) | Target::Expansion(_) => {
                self.irq.raise_error(error::G2_CPU_ACCESS_TIME_OUT);
                u32::MAX
            }
            Target::Unmapped(at) => {
                self.check_inhibited(at);
                0
            }
            _ => self.peek_register(target),
        }
    }

    /// The register word at the current cut. Poll a detached task file so
    /// even the data and status ports preserve the transfer and IRQ line.
    #[must_use]
    pub fn peek_register(&self, target: Target) -> u32 {
        match target {
            Target::SystemBus(at) => {
                let at = at & !3;
                self.irq
                    .read(at)
                    .or_else(|| self.ta_dma.read(at))
                    .or_else(|| self.bus_dma.read_select(at))
                    .or_else(|| self.control.read(at))
                    .unwrap_or(0)
            }
            Target::Maple(at) => self.maple.read(at & !3),
            Target::GdRom(at) => Register::from_offset(at)
                .map_or(0, |register| self.drive.clone().read(register).into()),
            Target::G1Control(at) => self.bus_dma.read(at & !3).unwrap_or(0),
            Target::G2Control(at) => self.bus_dma.read(G2 | at & !3).unwrap_or(0),
            Target::GraphicsDma(at) => self.bus_dma.read(GRAPHICS | at & !3).unwrap_or(0),
            Target::GraphicsCore(at) => match at & !3 {
                reg::SPG_STATUS => self.spg.status(&self.core),
                at => self.core.read(at),
            },
            Target::AicaRegisters(at) => self.sound.chip().peek(Side::Main, at & !3).into(),
            Target::AicaClock(at) => self.clock.read(at & !3).unwrap_or(0).into(),
            Target::Modem(_) | Target::Expansion(_) => u32::MAX,
            _ => 0,
        }
    }

    /// Side-effect-free register peek, querying `expansion` for G2 windows.
    #[must_use]
    pub fn peek_register_with_expansion<E: G2Expansion>(
        &self,
        target: Target,
        expansion: &E,
    ) -> u32 {
        if let Some(physical) = expansion_physical(target) {
            return expansion.peek(physical, 4).unwrap_or(u32::MAX);
        }
        self.peek_register(target)
    }

    fn write_register(&mut self, target: Target, value: u32, memory: &mut Memories<'_>) {
        match target {
            Target::SystemBus(at) => self.write_system(at & !3, value),
            Target::Maple(at) => {
                self.with_irq(|board, irq| board.maple.write(at & !3, value, irq));
            }
            Target::GdRom(at) => {
                let [low, high, ..] = value.to_le_bytes();
                if let Some(register) = Register::from_offset(at) {
                    let value = u16::from_le_bytes([low, high]);
                    self.traffic.write(&mut self.drive, register, value);
                    self.update_lines();
                }
            }
            Target::G1Control(at) => {
                let ran = self.bus_dma.busy(Channel::Drive);
                self.write_dma(at & !3, value);
                if !ran {
                    self.drive_unit = DriveUnit::default();
                }
            }
            Target::G2Control(at) => self.write_dma(G2 | at & !3, value),
            Target::GraphicsDma(at) => self.write_dma(GRAPHICS | at & !3, value),
            Target::GraphicsCore(at) => self.write_core(at & !3, value),
            Target::AicaRegisters(at) => {
                let [low, high, ..] = value.to_le_bytes();
                let value = u16::from_le_bytes([low, high]);
                self.sound.write(at & !3, value, memory.sound);
                self.update_lines();
            }
            Target::AicaClock(at) => {
                let [low, high, ..] = value.to_le_bytes();
                self.clock.write(at & !3, u16::from_le_bytes([low, high]));
            }
            Target::Modem(_) | Target::Expansion(_) => {
                self.irq.raise_error(error::G2_CPU_ACCESS_TIME_OUT);
            }
            Target::Unmapped(at) => self.check_inhibited(at),
            _ => {}
        }
    }

    fn write_dma(&mut self, offset: u32, value: u32) {
        self.with_irq(|board, irq| board.bus_dma.write(offset, value, irq));
    }

    fn write_system(&mut self, offset: u32, value: u32) {
        if offset == SB_SFRES {
            self.requests.reset |= value == SFRES_KEY;
        } else if !self.irq.write(offset, value)
            && !self.ta_dma.write(offset, value)
            && !self.bus_dma.write_select(offset, value)
        {
            self.control.write(offset, value);
        }
    }

    fn write_core(&mut self, offset: u32, value: u32) {
        self.core.write(offset, value);
        match offset {
            reg::STARTRENDER => self.requests.render = true,
            reg::TA_LIST_INIT if value & LIST_START != 0 => self.ta.list_init(&mut self.core),
            reg::TA_LIST_CONT if value & LIST_START != 0 => self.ta.list_continue(),
            reg::TA_YUV_TEX_BASE => self.yuv.start(&mut self.core),
            reg::SOFTRESET => {
                self.render.reset(&self.core);
                if SoftReset(value).ta() {
                    self.ta = TileAccelerator::new();
                    self.yuv = YuvConverter::default();
                }
            }
            _ => {}
        }
    }

    /// The error of quirk 5.
    fn check_inhibited(&mut self, physical: u32) {
        if matches!(physical, 0x0040_0000..=0x005F_5FFF) {
            self.irq.raise_error(error::SH4_INHIBITED_AREA_ACCESS);
        }
    }
}

/// `N` bytes from `at`, one by one.
fn each<const N: usize>(at: u32, mut read: impl FnMut(u32) -> u8) -> [u8; N] {
    let mut data = [0; N];
    for (at, byte) in (at..).zip(&mut data) {
        *byte = read(at);
    }
    data
}

/// `N` bytes of a memory from `at`, or `missing` when they are not all there.
fn load<const N: usize>(memory: &[u8], at: u32, missing: u8) -> [u8; N] {
    let mut data = [missing; N];
    if let Some(found) = memory.get(at as usize..at as usize + N) {
        data.copy_from_slice(found);
    }
    data
}

/// Past the end the data is lost.
fn store(memory: &mut MemBlock, at: u32, data: &[u8]) {
    let _ = memory.write(at as usize, data);
}

/// Physical address presented to a [`G2Expansion`] device, if `target` is
/// decoded into the modem or expansion window.
pub(super) const fn expansion_physical(target: Target) -> Option<u32> {
    match target {
        Target::Modem(offset) => Some(MODEM_BASE + offset),
        Target::Expansion(physical) => Some(physical),
        _ => None,
    }
}

/// The eight words of a burst.
pub(super) fn words(data: &[u8; BURST]) -> [u32; BURST / WORD] {
    let mut words = [0; BURST / WORD];
    for (word, bytes) in words.iter_mut().zip(data.chunks_exact(WORD)) {
        *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    words
}
