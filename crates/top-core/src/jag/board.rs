// SPDX-License-Identifier: MPL-2.0
//! Fitted board selects and peripheral effects. ASIC addresses passed to
//! devices are canonical even under the reset overlay or ROMHI=0.

use alloc::sync::Arc;

use crate::CdMedia;

use top_bus::{CycleKind, CycleStatus, Received};
use top_jerry::{ChipSelect, chip_select};
use top_jrisc::{Cpu, Variant};
use top_state::{MemBlock, MemClass, MemId, Pod};
use top_time::{JagStandard, JagTimebase};

use super::{
    blitter::Blitter,
    bus::{Arbiter, Beat, Target},
    cart::{Cart, Cartridge},
    cdunit::CdUnit,
    device::{Device, Signals},
    firmware::{Firmware, Image},
    gpu,
    jerry::Jerry,
    machine::{CPU, DSP, GPU},
    op::ObjectProcessor,
    ports::Ports,
    tom::Tom,
};

pub(super) fn risc_local(variant: Variant, addr: u32) -> bool {
    let control = variant.control_base();
    let control_len = if variant == Variant::Dsp { 0x24 } else { 0x20 };
    let ram = variant.sram_base();
    (control..control + control_len).contains(&addr)
        || (ram..ram + variant.sram_size()).contains(&addr)
}

pub(super) const DRAM_MASK: u32 = 0x1f_ffff;
pub(super) const DRAM_LEN: usize = DRAM_MASK as usize + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[allow(clippy::struct_excessive_bools)] // Independent wire and latch states.
pub(super) struct BoardState {
    #[id(1)]
    pub overlay_done: bool,
    #[id(3)]
    pub next_system: u64,
    #[id(4)]
    pub reset: Option<u64>,
    #[id(5)]
    pub ipl: Received,
    #[id(6)]
    pub dint: bool,
    /// The development upload has been applied since the last reset.
    #[id(7)]
    pub sideloaded: bool,
}

impl BoardState {
    /// State at a console reset. Power-on uses tick zero; a later reset sets
    /// `next_system` to the first system tick after it.
    const RESET: Self = Self {
        // The boot ROM covers the address space until MEMCON1 is written
        // (`mod.rs` note 4).
        overlay_done: false,
        next_system: 0,
        reset: None,
        // Tom and Jerry reset with every interrupt source quiet.
        ipl: Received {
            level: 0,
            since: 0,
            edge_id: 0,
        },
        dint: false,
        sideloaded: false,
    };
}

pub(super) struct Board {
    pub state: BoardState,
    pub dram: MemBlock,
    pub gpu_ram: MemBlock,
    pub console: Image,
    pub wave: Image,
    pub cart: Cart,
    pub cd: Option<CdUnit>,
    pub gpu: alloc::boxed::Box<Cpu>,
    pub tom: Tom,
    pub op: ObjectProcessor,
    pub blitter: Blitter,
    #[cfg(feature = "jag-play-stats")]
    pub play_counters: Option<super::play::stats::PlayCounters>,
    pub jerry: Jerry,
    pub ports: Ports,
    region: JagStandard,
    int1: Option<(u16, u16)>,
    int2: bool,
    iack: bool,
    pub gpu_host_busy: bool,
}

impl Board {
    pub fn new(
        firmware: Firmware,
        cart: Option<Cartridge>,
        discs: Arc<[CdMedia]>,
        grid: JagTimebase,
        cd_speed: super::CdSpeed,
    ) -> Self {
        Self {
            state: BoardState::RESET,
            dram: MemBlock::new(
                MemId {
                    path: [0; 4],
                    key: 16,
                },
                MemClass::Volatile,
                DRAM_LEN,
            ),
            gpu_ram: MemBlock::new(
                MemId {
                    path: gpu::CHUNK.1,
                    key: 1,
                },
                MemClass::Volatile,
                0x1000,
            ),
            console: firmware.console,
            wave: firmware.wave,
            cart: Cart::new(cart, grid, firmware.memory_track.is_some()),
            cd: firmware.expansion.map(|rom| {
                CdUnit::new(
                    rom,
                    discs,
                    grid,
                    cd_speed,
                    firmware.memory_track,
                    firmware.cd_eeprom_seed.as_ref(),
                )
            }),
            gpu: alloc::boxed::Box::new(Cpu::new(Variant::Gpu)),
            tom: Tom::new(firmware.profile.region, grid),
            op: ObjectProcessor::RESET,
            blitter: Blitter::default(),
            #[cfg(feature = "jag-play-stats")]
            play_counters: None,
            jerry: Jerry::new(),
            ports: Ports::default(),
            region: firmware.profile.region,
            int1: None,
            int2: false,
            iack: false,
            gpu_host_busy: false,
        }
    }

    pub fn reset(&mut self, at: u64, next_system: u64) {
        self.state = BoardState {
            next_system,
            ..BoardState::RESET
        };
        *self.gpu = Cpu::new(Variant::Gpu);
        let written = self.gpu_ram.write(0, &[0; 0x1000]);
        debug_assert!(written);
        self.tom.reset_at(at);
        self.ports.reset();
        self.cart.reset();
        self.op.reset();
        self.blitter.reset();
        self.jerry.reset(at);
        if let Some(cd) = &mut self.cd {
            cd.reset_at(at);
        }
    }

    fn rom0_base(&self, addr: u32, memcon1: u16) -> u32 {
        if !self.state.overlay_done {
            addr & 0xe0_0000
        } else if memcon1 & 1 != 0 {
            0xe0_0000
        } else {
            0
        }
    }

    fn rom1_base(memcon1: u16) -> u32 {
        if memcon1 & 1 != 0 {
            0x80_0000
        } else {
            0x20_0000
        }
    }

    pub fn decode(&self, addr: u32, owner: u8, kind: CycleKind, fc: u8, memcon1: u16) -> Target {
        if kind == CycleKind::Pin {
            return Target::Pin;
        }
        if kind == CycleKind::Iack || fc == 7 {
            return if kind == CycleKind::Iack && fc == 7 && (addr >> 1) & 7 == 2 {
                Target::Iack
            } else {
                Target::Fault
            };
        }
        let offset = addr.wrapping_sub(self.rom0_base(addr, memcon1));
        if offset < 0x20_0000 {
            return match offset {
                0x10_0000..=0x11_ffff => Target::Asic,
                0..=0x3_ffff => Target::Console,
                _ => Target::Hole,
            };
        }
        let rom1 = addr.wrapping_sub(Self::rom1_base(memcon1));
        if rom1 < 0x60_0000 {
            return match rom1 {
                0..=0x3_ffff if self.cd.as_ref().is_some_and(|cd| cd.chip.rom_selected()) => {
                    Target::Expansion
                }
                0x5f_ff00..=0x5f_ffff if self.cd.is_some() => Target::Butch,
                _ => Target::Cart,
            };
        }
        let high = memcon1 & 1 != 0;
        let bank0 = if high {
            addr < 0x40_0000
        } else {
            addr >= 0xc0_0000
        };
        let offset = addr & 0x3f_ffff;
        if owner == CPU || kind.is_write() {
            if bank0 && (offset as usize) < DRAM_LEN {
                Target::Dram0
            } else {
                Target::Hole
            }
        } else if bank0 {
            Target::Dram0
        } else {
            Target::Dram1
        }
    }

    /// Recognize the prefetched BRA.S -2 in the fitted immutable console
    /// socket. Check the entire two-word program window on the current map.
    pub fn console_self_branch(&self, pc: u32, memcon1: u16) -> bool {
        let offset = (pc & 0x1f_ffff) as usize;
        self.console.bytes.get(offset..offset + 2) == Some(&[0x60, 0xfe])
            && [pc, pc + 2]
                .iter()
                .all(|&addr| self.decode(addr, CPU, CycleKind::Read, 6, memcon1) == Target::Console)
    }

    pub fn debug_byte(&self, addr: u32, owner: u8, memcon1: u16) -> Option<u8> {
        if addr > 0xff_ffff {
            return None;
        }
        let local = match owner {
            GPU => Some(&self.gpu),
            DSP => Some(&self.jerry.dsp),
            _ => None,
        };
        if let Some(cpu) = local.filter(|cpu| risc_local(cpu.variant(), addr)) {
            let word = cpu.read_local(addr & !3)?;
            return Some(word.to_be_bytes()[(addr & 3) as usize]);
        }
        let target = self.decode(addr, owner, CycleKind::Read, 0, memcon1);
        let beat = Beat {
            target,
            addr,
            len: 1,
            ..Beat::default()
        };
        match target {
            Target::Dram0 | Target::Dram1 => self
                .dram
                .bytes()
                .get(addr as usize & (DRAM_LEN - 1))
                .copied(),
            Target::Console => self.console.bytes.get((addr & 0x1f_ffff) as usize).copied(),
            Target::Cart => Some(self.cart.read(beat, Self::rom1_base(memcon1)).to_le_bytes()[0]),
            Target::Expansion => self
                .cd
                .as_ref()
                .map(|cd| cd.read_rom(beat, Self::rom1_base(memcon1)).to_le_bytes()[0]),
            Target::Asic => {
                let canonical = 0xe0_0000 | addr & 0x1f_ffff;
                if (0xf1_d000..=0xf1_dfff).contains(&canonical) {
                    return self
                        .wave
                        .bytes
                        .get((canonical - 0xf1_d000) as usize)
                        .copied();
                }
                let cpu = match canonical {
                    0xf0_3000..=0xf0_3fff => &self.gpu,
                    0xf1_b000..=0xf1_cfff => &self.jerry.dsp,
                    _ => return None,
                };
                let row = cpu.read_local(canonical & !3)?;
                let big_io = cpu.read_local(cpu.variant().control_base() + 0xc)? & 1 != 0;
                let ordered = if big_io { row } else { row.rotate_left(16) };
                Some(ordered.to_be_bytes()[(canonical & 3) as usize])
            }
            _ => None,
        }
    }

    pub fn asic_width(addr: u32, kind: CycleKind) -> u8 {
        let canon = 0xe0_0000 | addr & 0x1f_ffff;
        if kind.is_write()
            && matches!(canon, 0xf0_8800..=0xf0_9d9f | 0xf0_a100..=0xf0_a11f | 0xf0_b000..=0xf0_bfff)
        {
            4
        } else {
            2
        }
    }

    pub fn effect(
        &mut self,
        beat: Beat,
        owner: u8,
        kind: CycleKind,
        at: u64,
        arbiter: &mut Arbiter,
    ) -> (u64, CycleStatus) {
        self.effect_from(beat, owner, kind, at, arbiter, None)
    }

    pub fn effect_from(
        &mut self,
        mut beat: Beat,
        owner: u8,
        kind: CycleKind,
        at: u64,
        arbiter: &mut Arbiter,
        source: Option<&mut Cpu>,
    ) -> (u64, CycleStatus) {
        let write = kind.is_write();
        let data = match beat.target {
            Target::Fault => return (0, CycleStatus::BusError),
            Target::Iack => {
                self.iack = true;
                0x40
            }
            Target::Dram0 | Target::Dram1 => {
                let index = beat.addr as usize & (DRAM_LEN - 1);
                let len = usize::from(beat.len);
                if write {
                    if beat.byte_enable.leading_ones() as usize >= len {
                        let written = self.dram.write(index, &beat.data[..len]);
                        debug_assert!(written);
                    } else {
                        for i in 0..len {
                            if beat.byte_enable & (0x80 >> i) != 0 {
                                let written = self.dram.write(index + i, &beat.data[i..=i]);
                                debug_assert!(written);
                            }
                        }
                    }
                    0
                } else {
                    pack(&self.dram.bytes()[index..index + len])
                }
            }
            Target::Console if !write => {
                read_image(Some(&self.console), beat, beat.addr & 0xe0_0000)
            }
            Target::Cart => {
                let memcon1 = arbiter.state.memcon1;
                let base = Self::rom1_base(memcon1);
                // Only the 16-bit pass-through cycles select Memory Track
                // flash. The CD ROM select is handled above this target.
                let flash = if memcon1 & 0x7 == 0x3 {
                    self.cd.as_mut().and_then(|cd| {
                        cd.nvm
                            .flash_access(beat, beat.addr.wrapping_sub(base), write, at)
                    })
                } else {
                    None
                };
                flash.unwrap_or_else(|| if write { 0 } else { self.cart.read(beat, base) })
            }
            Target::Expansion if !write => self.cd.as_ref().map_or_else(
                || undriven(beat.len),
                |cd| cd.read_rom(beat, Self::rom1_base(arbiter.state.memcon1)),
            ),
            Target::Butch => self
                .cd
                .as_mut()
                .and_then(|cd| cd.mmio(beat, write, at))
                .unwrap_or_else(|| undriven(beat.len)),
            Target::Asic => {
                beat.addr = 0xe0_0000 | beat.addr & 0x1f_ffff;
                self.asic(beat, owner, write, at, arbiter, source)
                    .unwrap_or_else(|| undriven(beat.len))
            }
            Target::Hole => return (undriven(beat.len), CycleStatus::OpenBus),
            _ => 0,
        };
        if owner != GPU && beat.target == Target::Asic && gpu::selected(beat.addr) {
            self.gpu_host_busy = true;
        }
        (data, CycleStatus::Ok)
    }

    fn asic(
        &mut self,
        beat: Beat,
        owner: u8,
        write: bool,
        at: u64,
        arbiter: &mut Arbiter,
        source: Option<&mut Cpu>,
    ) -> Option<u64> {
        match beat.addr {
            0xf0_0000..=0xf0_0003 => {
                let first = beat.addr < 0xf0_0002;
                let old = if first {
                    arbiter.state.memcon1
                } else {
                    arbiter.state.memcon2
                };
                if !write {
                    return Some(beat.select_word(old));
                }
                let (data, mask) = beat.word();
                let next = old & !mask | data;
                if first {
                    arbiter.state.memcon1 = next;
                    self.state.overlay_done = true;
                } else {
                    arbiter.refresh_config(next, at);
                }
                None
            }
            0xf0_00e0..=0xf0_00e1 => {
                if write {
                    self.int1 = Some(beat.word());
                }
                Some(beat.select_word(self.tom.status()))
            }
            0xf0_00e2..=0xf0_00e3 => {
                self.int2 |= write;
                None
            }
            a if gpu::selected(a) => {
                let cpu = source
                    .filter(|core| core.variant() == Variant::Gpu)
                    .unwrap_or(&mut self.gpu);
                let result = gpu::host(cpu, beat, write);
                if write && let Some(word) = cpu.read_local(a & !0x8000) {
                    Self::mirror_gpu(&mut self.gpu_ram, a & !0x8000, word);
                }
                result
            }
            0xf0_0010..=0xf0_0017 | 0xf0_0020..=0xf0_0023 | 0xf0_0026..=0xf0_0027 => {
                self.op.mmio(beat, write, at)
            }
            0xf0_2200..=0xf0_229f => self.blitter.access(beat, write),
            0xf0_0004..=0xf0_0059 | 0xf0_0400..=0xf0_1d9f | 0xf0_8800..=0xf0_9d9f => {
                self.tom.mmio(beat, write, at)
            }
            0xf1_d000..=0xf1_dfff if !write => Some(read_image(Some(&self.wave), beat, 0xf1_d000)),
            0xf1_0000..=0xf1_ffff => {
                let [_, _, hi, lo] = beat.addr.to_be_bytes();
                match chip_select(u16::from_be_bytes([hi, lo])) {
                    Some(ChipSelect::Joystick | ChipSelect::Buttons) => {
                        self.ports
                            .access(beat, write, self.region, self.cart.data_out())
                    }
                    Some(ChipSelect::Gpio(0..=2)) => self.cart.mmio(beat, write, at),
                    Some(ChipSelect::Gpio(_)) => None,
                    None => self
                        .jerry
                        .mmio(beat, owner, write, at, arbiter.period, source),
                }
            }
            _ => None,
        }
    }

    pub fn sync_gpu_word(&mut self, addr: u32) {
        if let Some(word) = self.gpu.read_local(addr) {
            Self::mirror_gpu(&mut self.gpu_ram, addr, word);
        }
    }

    pub fn mirror_gpu(ram: &mut MemBlock, addr: u32, word: u32) {
        if (0xf0_3000..=0xf0_3fff).contains(&addr) {
            let written = ram.write((addr as usize & 0x0fff) & !3, &word.to_be_bytes());
            debug_assert!(written);
        }
    }

    pub fn settle(&mut self, at: u64, signals: &mut Signals, bus: &mut Arbiter) {
        let dint = self.jerry.settle(signals.jerry);
        if dint && !self.state.dint {
            signals.tom |= 1 << 4;
            signals.gpu |= 1 << 1;
        }
        self.state.dint = dint;
        if signals.gpu == 0 && signals.tom == 0 && self.int1.is_none() && !self.int2 && !self.iack {
            return;
        }
        for line in 0..5 {
            if signals.gpu & (1 << line) != 0 {
                self.gpu.assert_irq(line);
            }
        }
        let raise = self.tom.settle(signals.tom, self.int1.take());
        let ack = core::mem::take(&mut self.iack);
        let level = if ack {
            0
        } else if raise {
            2
        } else {
            self.state.ipl.level
        };
        if self.state.ipl.level != level {
            self.state.ipl = Received {
                level,
                since: at,
                edge_id: self.state.ipl.edge_id.wrapping_add(1),
            };
        }
        bus.state.boost = !core::mem::take(&mut self.int2) && (raise || bus.state.boost);
    }

    pub fn can_skip_clocks(&self, at: u64) -> bool {
        !self.gpu_host_busy
            && self.gpu.can_skip_idle_clocks()
            && self.jerry.can_skip_clocks(self.state.dint)
            && self.int1.is_none()
            && !self.int2
            && !self.iack
            && self.cd.as_ref().is_none_or(|cd| !cd.chip.irq_pending())
            && self.blitter.can_skip_clocks()
            && self.op.can_skip_clocks(&self.tom.raster, at)
    }
}

pub(super) fn undriven(len: u8) -> u64 {
    u64::MAX >> (8 * (8 - u32::from(len)))
}

fn pack(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |value, &byte| (value << 8) | u64::from(byte))
}

pub(super) fn read_image(image: Option<&Image>, beat: Beat, base: u32) -> u64 {
    let Some(image) = image else {
        return undriven(beat.len);
    };
    let offset = beat.addr.wrapping_sub(base) as usize;
    (0..usize::from(beat.len)).fold(0, |value, i| {
        (value << 8) | u64::from(image.bytes.get(offset + i).copied().unwrap_or(0xff))
    })
}
