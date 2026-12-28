// SPDX-License-Identifier: MPL-2.0
//! Passive Sega Saturn processor and memory inspection at a published cut (DBG-01).
//!
//! # Overview
//!
//! All methods on [`Machine`] in this module take `&self` and never advance
//! clocks, touch SH7604 cache LRU state, update the open-bus latch, clear
//! `PPAF` or `TVSTAT` flags, advance `PDA`, latch VDP2 counters, or acknowledge
//! CD block responses.
//!
//! # Address decode
//!
//! - **SH7604 logical space (32-bit):**
//!   - `0000_0000..=1FFF_FFFF` (prefix `0`): checks the processor's private
//!     cache without updating LRU (`Sh7604::debug_cached_byte`), falling back
//!     to the passive 27-bit board view.
//!   - `2000_0000..=3FFF_FFFF` (prefix `1`): cache-through 27-bit board view.
//!   - `4000_0000..=5FFF_FFFF` (prefix `2`): associative-purge readback
//!     (`Sh7604::last_external_data`).
//!   - `6000_0000..=7FFF_FFFF` (prefix `3`): cache address array
//!     (`CacheControl::address_array`).
//!   - `8000_0000..=BFFF_FFFF` (prefixes `4`/`5`): unmapped prefixes fall
//!     through to the 27-bit board view (`array_mirrors` is false on Saturn).
//!   - `C000_0000..=DFFF_FFFF` (prefix `6`): 4 KiB on-chip cache data array.
//!   - `E000_0000..=FFFF_FFFF` (prefix `7`): on-chip `CCR` (`FFFF_FE92`) and
//!     `SCI` (`FFFF_FE00..=FFFF_FE05`) registers; other on-chip peripheral
//!     addresses (`FFFF_FE00..=FFFF_FFFF`) read zero passively, while lower
//!     prefix-7 addresses fall through to the 27-bit board view.
//! - **68EC000 logical space (24-bit):**
//!   - `00_0000..=07_FFFF`: 512 KiB shared SCSP sound RAM.
//!   - `08_0000..=0F_FFFF`: unpopulated (`00h`).
//!   - `10_0000..=1F_FFFF`: SCSP registers mirrored every `1000h`, holes `00h`.
//!   - `20_0000..=FF_FFFF`: unmapped silence window (reads `00h` passively
//!     without hanging the processor).
//!
//! # Behaviour and quirks
//!
//! 1. `Sh7604::debug_cached_byte` inspects valid cache lines without touching
//!    LRU. If a cut falls mid-fill after tag allocation, the line reflects the
//!    bytes stored in the cache data array so far.
//! 2. On-chip peripheral registers outside `CCR` and `SCI` return zero
//!    passively rather than invoking mutable peripheral accessors.
//!
//! # Known unknowns
//!
//! Open-bus reads, write-only register readback, mirror extents, and 68EC000
//! unmapped bus areas follow `U-4801` and `U-4844`.
//!
//! # References
//!
//! 1. `crates/top-saturn/src/map.rs`: 27-bit physical board decode.
//! 2. `crates/top-machine-saturn/src/devices.rs`: live bus routing and open-bus rules.
//! 3. `crates/top-machine-saturn/src/sound.rs`: 24-bit 68EC000 sound bus map.
//! 4. `crates/top-sh7604/src/cache.rs` and `crates/top-sh7604/src/master.rs`: SH7604 prefix spaces.

use top_bus::Master;
use top_cdblock::CdBlock;
use top_m68000::M68000;
use top_saturn::backup;
use top_saturn::bus::{self, Access, Width};
use top_saturn::map::{ADDRESS_MASK, Region, decode};
use top_saturn::profile::Profile;
use top_scsp::Scsp;
use top_scu::Scu;
use top_sh7604::Sh7604;
use top_smpc::Smpc;
use top_time::SaturnClock;
use top_vdp1::Vdp1;
use top_vdp2::Vdp2;

use crate::devices::cd_register;
use crate::machine::Machine;
use crate::processor::{LocalTime, waiting};

const SOUND_RAM_LIMIT: u32 = 0x08_0000;
const SOUND_REGISTERS_START: u32 = 0x10_0000;
const SOUND_SILENCE_START: u32 = 0x20_0000;
const SOUND_ADDRESS_MASK: u32 = 0x00FF_FFFF;

fn word_at(bytes: &[u8], offset: u32) -> u16 {
    let at = offset as usize & !1;
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

impl Machine {
    /// Active console profile (region area and timing standard).
    #[must_use]
    pub const fn profile(&self) -> Profile {
        self.params.profile
    }

    /// Active horizontal dot-clock mode (`320` or `352` dots).
    #[must_use]
    pub const fn clock_setting(&self) -> SaturnClock {
        let fast = self.devices.time.system_clock(SaturnClock::Dots352);
        if self.devices.hw.board.clock.origin().ticks_per_clock() == fast {
            SaturnClock::Dots352
        } else {
            SaturnClock::Dots320
        }
    }

    /// Board ticks per system clock period in the active dot-clock mode.
    #[must_use]
    pub const fn ticks_per_system_clock(&self) -> u64 {
        self.devices.hw.board.clock.origin().ticks_per_clock()
    }

    /// System clock count that the board devices have reached.
    #[must_use]
    pub const fn system_clock(&self) -> u64 {
        self.devices.hw.board.now.clocks()
    }

    /// System clock at which the shared CPU bus becomes free.
    #[must_use]
    pub const fn bus_free_clock(&self) -> u64 {
        self.devices.hw.board.bus_free.clocks()
    }

    /// System clock at which the SCU A/B-bus bridge becomes free.
    #[must_use]
    pub const fn scu_free_clock(&self) -> u64 {
        self.devices.hw.board.scu_free.clocks()
    }

    /// True while the CD block is out of SMPC reset.
    #[must_use]
    pub const fn cd_on(&self) -> bool {
        self.devices.hw.board.cd_on
    }

    /// Last 32-bit value driven on the CPU bus (open-bus latch).
    #[must_use]
    pub const fn last_bus_data(&self) -> u32 {
        self.devices.hw.board.data
    }

    /// Passive access to the master (`slave = false`) or slave (`slave = true`) SH7604.
    #[must_use]
    pub const fn sh2(&self, slave: bool) -> &Sh7604 {
        &self.processors[if slave { 1 } else { 0 }]
    }

    /// True while `/RES` is held asserted on the selected SH7604.
    #[must_use]
    pub const fn sh2_reset_held(&self, slave: bool) -> bool {
        self.devices.hw.board.resets[if slave { 1 } else { 0 }].is_held()
    }

    /// True while the selected SH7604 is halted until reset.
    #[must_use]
    pub const fn sh2_halted(&self, slave: bool) -> bool {
        self.devices.hw.board.halted[if slave { 1 } else { 0 }]
    }

    /// Active-low `IRL3..IRL0` pins presented to the selected SH7604 (`15` = idle).
    #[must_use]
    pub const fn sh2_irl(&self, slave: bool) -> u8 {
        self.devices.hw.board.irl[if slave { 1 } else { 0 }].level
    }

    /// Live `/NMI` pin level (`true` = high/idle; always `true` on the slave).
    #[must_use]
    pub const fn sh2_nmi_high(&self, slave: bool) -> bool {
        slave || self.devices.hw.board.nmi.is_high()
    }

    /// Selected SH7604 local clock converted to the Saturn board tick grid.
    #[must_use]
    pub fn sh2_clock_tick(&self, slave: bool) -> u64 {
        let local = LocalTime::from_units(self.sh2(slave).state().now);
        self.devices.hw.board.clock.origin().time_of(local).edge
    }

    /// External address of a CPU bus access waiting for arbitration, if any.
    #[must_use]
    pub fn sh2_waiting_address(&self, slave: bool) -> Option<u32> {
        waiting(self.sh2(slave).state())[0].map(|w| w.address)
    }

    /// External address of an on-chip DMAC bus access waiting for arbitration, if any.
    #[must_use]
    pub fn sh2_dma_waiting_address(&self, slave: bool) -> Option<u32> {
        waiting(self.sh2(slave).state())[1].map(|w| w.address)
    }

    /// Passive access to the 68EC000 sound processor.
    #[must_use]
    pub const fn sound_cpu(&self) -> &M68000 {
        &self.devices.hw.sound_cpu
    }

    /// Executing 24-bit instruction address of the 68EC000, or `None` while
    /// held in reset or still fetching its reset vectors.
    #[must_use]
    pub const fn sound_cpu_pc(&self) -> Option<u32> {
        if self.sound_reset_held() {
            return None;
        }
        match self.devices.hw.sound_cpu.debug_location(false) {
            Some(pc) => Some(pc & SOUND_ADDRESS_MASK),
            None => None,
        }
    }

    /// True while the SMPC holds the 68EC000 sound processor in reset.
    #[must_use]
    pub const fn sound_reset_held(&self) -> bool {
        self.devices.hw.board.sound.is_held()
    }

    /// True when the 68EC000 accessed the unmapped `20_0000..=FF_FFFF` silence window.
    #[must_use]
    pub const fn sound_hung(&self) -> bool {
        self.devices.hw.board.sound.is_hung()
    }

    /// Received SCSP interrupt level (`0..=7`) on the 68EC000 IPL receiver.
    #[must_use]
    pub const fn sound_ipl(&self) -> u8 {
        self.devices.hw.board.sound.received().level
    }

    /// Current 68EC000 clock position in Saturn board ticks.
    #[must_use]
    pub fn sound_clock_tick(&self) -> u64 {
        self.devices.hw.sound_cpu.now()
    }

    /// Passive access to the SCU.
    #[must_use]
    pub const fn scu(&self) -> &Scu {
        &self.devices.scu
    }

    /// Passive access to the SMPC.
    #[must_use]
    pub const fn smpc(&self) -> &Smpc {
        &self.devices.hw.smpc
    }

    /// Passive access to VDP1.
    #[must_use]
    pub const fn vdp1(&self) -> &Vdp1 {
        &self.devices.hw.vdp1
    }

    /// Passive access to VDP2.
    #[must_use]
    pub const fn vdp2(&self) -> &Vdp2 {
        &self.devices.hw.vdp2
    }

    /// Passive access to the SCSP.
    #[must_use]
    pub const fn scsp(&self) -> &Scsp {
        &self.devices.hw.scsp
    }

    /// Passive access to the CD block.
    #[must_use]
    pub const fn cd(&self) -> &CdBlock {
        &self.devices.hw.cd
    }

    /// Physical 512 KiB boot ROM bytes.
    #[must_use]
    pub fn boot_rom(&self) -> &[u8] {
        &self.devices.hw.boot_rom
    }

    /// Physical 1 MiB work RAM low bytes.
    #[must_use]
    pub fn work_ram_low(&self) -> &[u8] {
        self.devices.hw.ram_low.bytes()
    }

    /// Physical 1 MiB work RAM high (SDRAM) bytes.
    #[must_use]
    pub fn work_ram_high(&self) -> &[u8] {
        self.devices.hw.ram_high.bytes()
    }

    /// Physical 512 KiB SCSP sound RAM bytes.
    #[must_use]
    pub fn sound_ram(&self) -> &[u8] {
        self.devices.hw.scsp.sound_ram()
    }

    /// Physical 512 KiB VDP1 VRAM bytes.
    #[must_use]
    pub fn vdp1_vram(&self) -> &[u8] {
        self.devices.hw.vdp1.vram()
    }

    /// Physical 256 KiB VDP1 active draw frame buffer bytes.
    #[must_use]
    pub fn vdp1_draw_buffer(&self) -> &[u8] {
        self.devices.hw.vdp1.draw_buffer()
    }

    /// Physical 256 KiB VDP1 active display frame buffer bytes.
    #[must_use]
    pub fn vdp1_display_buffer(&self) -> &[u8] {
        self.devices.hw.vdp1.display_buffer()
    }

    /// Physical 512 KiB VDP2 VRAM bytes.
    #[must_use]
    pub fn vdp2_vram(&self) -> &[u8] {
        self.devices.hw.vdp2.vram()
    }

    /// Physical 4 KiB VDP2 colour RAM bytes.
    #[must_use]
    pub fn vdp2_colour_ram(&self) -> &[u8] {
        self.devices.hw.vdp2.colour_ram()
    }

    /// Physical 4 KiB on-chip cache data array of the selected SH7604.
    #[must_use]
    pub fn sh2_cache_ram(&self, slave: bool) -> &[u8] {
        self.sh2(slave).cache_data()
    }

    /// Passive read of one byte on the 27-bit physical Saturn board bus.
    #[must_use]
    pub fn peek_board_byte(&self, address: u32) -> u8 {
        let physical = address & ADDRESS_MASK;
        let region = decode(physical);
        let hw = &self.devices.hw;
        let lines = match region {
            Region::ScuRegisters(at) => self.devices.scu.peek(at & !3).unwrap_or(hw.board.data),
            Region::WorkRamHigh(at) => {
                let at = at as usize & !3;
                let bytes = hw.ram_high.bytes();
                u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
            }
            _ => match bus::halves(region, Access::read(physical, Width::Byte)) {
                (first, Some(second)) => {
                    let upper = self.peek_half(first);
                    let lower = if matches!(region, Region::CdBlock(at) if at & 0x8_0000 != 0) {
                        upper
                    } else {
                        self.peek_half(second)
                    };
                    u32::from(upper) << 16 | u32::from(lower)
                }
                (_, None) if matches!(region, Region::Gap) => {
                    bus::undriven(region, physical, hw.board.data)
                }
                (only, None) => u32::from(self.peek_half(only)) * 0x1_0001,
            },
        };
        lines.to_be_bytes()[physical as usize & 3]
    }

    fn peek_half(&self, address: u32) -> u16 {
        let hw = &self.devices.hw;
        let region = decode(address);
        let undriven = bus::undriven(region, address, hw.board.data).to_be_bytes();
        let open = if address & 2 == 0 {
            u16::from_be_bytes([undriven[0], undriven[1]])
        } else {
            u16::from_be_bytes([undriven[2], undriven[3]])
        };
        match region {
            Region::BootRom(at) => word_at(&hw.boot_rom, at),
            Region::Smpc(at) => {
                let [high, low] = open.to_be_bytes();
                u16::from_be_bytes([high, hw.smpc.read(at | 1).unwrap_or(low)])
            }
            Region::BackupRam(at) => {
                let cell = |at| backup::cell(at).map_or(0xFF, |cell| hw.backup.bytes()[cell]);
                u16::from_be_bytes([cell(at & !1), cell(at | 1)])
            }
            Region::WorkRamLow(at) => word_at(hw.ram_low.bytes(), at),
            Region::AbusCs0(_) | Region::AbusCs1(_) | Region::AbusDummy(_) => 0xFFFF,
            Region::CdBlock(at) => cd_register(at)
                .and_then(|register| {
                    if register == top_cdblock::reg::DATATRNS && at & 2 != 0 {
                        hw.cd.peek_second_word()
                    } else {
                        hw.cd.peek(register)
                    }
                })
                .unwrap_or(open),
            Region::SoundRam(at) => word_at(hw.scsp.sound_ram(), at),
            Region::ScspRegisters(at) => hw.scsp.read(at).unwrap_or(open),
            Region::Vdp1Vram(at) => word_at(hw.vdp1.vram(), at),
            Region::Vdp1FrameBuffer(at) => word_at(hw.vdp1.draw_buffer(), at),
            Region::Vdp1Registers(at) => hw.vdp1.read(at).unwrap_or(open),
            Region::Vdp2Vram(at) => word_at(hw.vdp2.vram(), at),
            Region::Vdp2ColourRam(at) => hw.vdp2.read_colour_ram(at),
            Region::Vdp2Registers(at) => hw.vdp2.peek(at).unwrap_or(open),
            Region::WorkRamHigh(_)
            | Region::ScuRegisters(_)
            | Region::Gap
            | Region::WorkRamLowGap
            | Region::Minit
            | Region::Sinit
            | Region::Unmapped => open,
        }
    }

    /// Passive read of one byte in the 32-bit logical address space of the
    /// master (`slave = false`) or slave (`slave = true`) SH7604.
    #[must_use]
    pub fn peek_sh2_byte(&self, slave: bool, address: u32) -> u8 {
        let cpu = self.sh2(slave);
        match address >> 29 {
            0 => cpu
                .debug_cached_byte(address)
                .unwrap_or_else(|| self.peek_board_byte(address)),
            1 | 4 | 5 => self.peek_board_byte(address),
            2 => cpu.last_external_data().to_be_bytes()[address as usize & 3],
            3 => cpu.state().cache.address_array(address).to_be_bytes()[address as usize & 3],
            6 => cpu.cache_data()[address as usize & 0xFFF],
            _ => match address {
                0xFFFF_FE92 => cpu.state().cache.ccr,
                0xFFFF_FE00..=0xFFFF_FE05 => cpu
                    .state()
                    .peripherals
                    .serial_register(usize::from(address.to_be_bytes()[3] & 7)),
                0xFFFF_FE06..=0xFFFF_FE91 | 0xFFFF_FE93..=0xFFFF_FFFF => 0,
                _ => self.peek_board_byte(address),
            },
        }
    }

    /// Passive fill from the 32-bit logical address space of the selected SH7604.
    pub fn peek_sh2_bus(&self, slave: bool, address: u32, out: &mut [u8]) {
        for (at, byte) in (address..=u32::MAX).zip(out) {
            *byte = self.peek_sh2_byte(slave, at);
        }
    }

    /// Passive read of one byte on the 24-bit 68EC000 sound processor bus.
    #[must_use]
    pub fn peek_sound_byte(&self, address: u32) -> u8 {
        let addr = address & SOUND_ADDRESS_MASK;
        if addr < SOUND_RAM_LIMIT {
            self.devices.hw.scsp.sound_ram()[addr as usize]
        } else if !(SOUND_REGISTERS_START..SOUND_SILENCE_START).contains(&addr) {
            0
        } else {
            self.devices
                .hw
                .scsp
                .read(addr & 0xFFE)
                .unwrap_or(0)
                .to_be_bytes()[addr as usize & 1]
        }
    }

    /// Passive fill from the 24-bit 68EC000 sound processor bus.
    pub fn peek_sound_bus(&self, address: u32, out: &mut [u8]) {
        for (at, byte) in (address..=SOUND_ADDRESS_MASK).zip(out) {
            *byte = self.peek_sound_byte(at);
        }
    }
}
