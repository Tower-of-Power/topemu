// SPDX-License-Identifier: MPL-2.0
//! # Shared SH-4 / Holly / `PowerVR2` / AICA / Maple board runner
//!
//! ## Overview
//!
//! [`HollyBoard`] owns the complete silicon common to single-CLX2 Sega
//! Dreamcast, Sammy Atomiswave and Sega NAOMI boards:
//!
//! - Hitachi SH-4 processor (`top_sh7750::Sh7750`)
//! - Holly system bus & `PowerVR2` CORE (`CoreRegs`, `Interrupts`, `Control`,
//!   `Spg`, `RenderControl`, `TileAccelerator`, `YuvConverter`, `TaDma`,
//!   `BusDma`, `G1Timing`, `MapleHost`, `MapleContinuation`)
//! - Yamaha AICA + embedded ARM7DI (`Sound`), battery-backed RTC
//!   (`top_aica::Clock`) and deterministic 44.1 -> 48 kHz resampler
//!   (`top_audio::CdResampler`)
//! - Backing main RAM (`16` or `32 MiB`), CLX2 VRAM (`8` or `16 MiB`) and
//!   AICA wave RAM (`2` or `8 MiB`) sized per [`BoardProfile`]
//!
//! Board-specific peripherals (boot ROM/flash, backup SRAM/flash, G1 cartridge
//! or drive, Maple bridge or controllers, G2 expansion/cabinet I/O and
//! external audio) are plugged in statically via [`BoardEndpoints`] with zero
//! dynamic dispatch (`docs/research/atomiswave/plan.md` §2.3 R1–R3,
//! `docs/research/naomi/plan.md` §§2, 5 M1).
//!
//! ## Behaviour and quirks
//!
//! 1. **Physical access & burst routing.** 8/16/32-bit accesses and 32-byte
//!    store-queue bursts decode through [`crate::map::decode`] using
//!    `profile.main_ram_len`, `profile.vram` (`VramGeometry`) and
//!    `profile.wave_ram` (`WaveRamGeometry`). TA parameter bursts feed
//!    `TileAccelerator::feed_with`, YUV bursts feed `YuvConverter::feed_with`,
//!    and direct texture bursts select `SB_LMMODE0`/`SB_LMMODE1` from the
//!    pre-folded address before writing via `vram::write_with`.
//! 2. **G1 ROM shutoff and cycle timing.** While `Channel::Drive` (G1 DMA) is
//!    busy, CPU reads of boot/backup windows return 0, writes are dropped and
//!    `error::G1_ROM_FLASH_ACCESS_DURING_DMA` is raised (official \[1] §2.6.3).
//!    Writes to `005F_7480..=005F_74B4` latch in [`G1Timing`]; all other G1
//!    DMA registers dispatch to `BusDma::write_with_reachability` using
//!    `profile.reachability`.
//! 3. **Interrupt propagation.** Every normal, external (`G1_EXTERNAL`, `AICA`,
//!    `MODEM`, `EXPANSION`) and error interrupt updates `SB_IST*`, fires
//!    vertical-blank Maple triggers and interrupt-triggered DMA channels via
//!    `BusDma::interrupted_with_reachability`, and drives the SH-4 INTC IRL
//!    pins (`15` when idle, `Level::irl_code` otherwise).
//! 4. **Atomic validated save/restore.** [`HollyBoard::restore_state`] and
//!    [`HollyBoard::restore_snapshot`] validate `BoardKind`, SH-4, Holly,
//!    Maple continuation, AICA/ARM7DI, resampler and memory lengths before
//!    mutating live board state or RAM blocks.
//! 5. **Free clocks.** [`HollyBoard::part_cpu_free`] leaves the raster, the
//!    render timer, the real-time clock and the on-chip modules behind until a
//!    part reaches something other than main RAM or texture memory. What the
//!    program sees and the state at a cut do not depend on it.
//!
//! ## Known unknowns
//!
//! - `U-5226`, `U-5244`: exact DMA transfer timings and contention.
//! - `U-5283`, `U-5286`: unmapped reads and narrow register accesses.
//! - `U-5841`: 16 MiB NAOMI narrow-view page/bank bit assignment.
//! - `U-5842`, `U-5843`, `U-5910`: arcade G1 transfer timing and tail edges.
//!
//! ## References
//!
//! - \[1] Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!   2 September 1999, §§2, 3, 4, 5, 8.
//! - \[2] `docs/research/atomiswave/plan.md` §§2.1–2.3, 4.
//! - \[3] `docs/research/naomi/plan.md` §§2, 4, 5 M1.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use core::mem::size_of;

use top_aica::Clock;
use top_arm::armv3::Arm60State;
use top_audio::CdResampler;
use top_bus::work::Workers;
use top_holly::bus_dma::{
    BusDma, Channel, G1Fault, G1Memory, G1Poll, G1StepOutcome, G1Timing, Move, UNIT_BYTES,
};
use top_holly::control::Control;
use top_holly::core_regs::{self as reg, CoreRegs, SoftReset};
use top_holly::maple::{MapleClock, MapleContinuation, MapleHost, MapleMemory, MapleStepOutcome};
use top_holly::render::{Duration, RenderControl};
use top_holly::sb::{Interrupts, Level, SB_SFRES, SFRES_KEY, error, external, normal};
use top_holly::spg::Spg;
use top_holly::ta::FIFO_POLYGON;
use top_holly::ta_bin::TileAccelerator;
use top_holly::ta_dma::{SortStep, TaDma};
use top_holly::vo::Picture;
use top_holly::vram::{self, Path};
use top_holly::yuv::YuvConverter;
use top_pvr2::readout::Output;
use top_pvr2::scene::Snapshot;
use top_pvr2::series::Canvas;
use top_sh7750::Sh7750;
use top_sh7750::chip::{BURST, External, Horizon, Owed};
use top_sh7750::cpg::{Block, Overflow, Reset};
use top_sh7750::cpu::Event;
use top_sh7750::dmac::Unit;
use top_state::{Get, MemBlock, MemClass, MemId, Pod, Put, StateError, Xxh64};

use crate::endpoints::BoardEndpoints;
use crate::graphics::{self, CANVASES};
use crate::map::{Target, decode};
use crate::profile::{BoardKind, BoardProfile};
use crate::sound::{Sound, SoundState};

mod blocks;
mod free;

use blocks::Written;
pub use blocks::{BOUNDARY_GUARD_CYCLES, BlockPass, HollyBlockRunner};
pub use free::{FreeClocks, FreePart};

/// SH-4 DMAC channel wired to Holly TA channel 2 DMA.
pub const TA_DMA_CHANNEL: usize = 2;

/// Idle IRL pin level (no external interrupt requested).
const NO_IRL_REQUEST: u32 = 15;
/// G2 and graphics DMA register block offsets inside `BusDma`.
const G2_DMA_OFFSET: u32 = 0x400;
const GRAPHICS_DMA_OFFSET: u32 = 0x800;
/// Bit 31 trigger for `TA_LIST_INIT` / `TA_LIST_CONT`.
const LIST_START: u32 = 1 << 31;
/// Bytes in one 32-bit register word.
const WORD: usize = size_of::<u32>();

/// Canonical memory block IDs owned by [`HollyBoard`], in strictly increasing
/// `(path, key)` order for `top-state` visitors.
const MAIN_RAM_ID: MemId = MemId {
    path: [0, 0, 0, 0],
    key: 1,
};
const VRAM_ID: MemId = MemId {
    path: [1, 0, 0, 0],
    key: 1,
};
const WAVE_RAM_ID: MemId = MemId {
    path: [2, 0, 0, 0],
    key: 1,
};

/// Requests raised by guest register writes that the host or machine loop acts
/// upon.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HollyRequests {
    /// Guest wrote `STARTRENDER`.
    pub render: bool,
    /// Guest wrote `SFRES_KEY` to `SB_SFRES`.
    pub reset: bool,
}

/// Complete serializable scalar state of [`HollyBoard`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct HollyBoardState {
    #[id(1)]
    pub kind: BoardKind,
    #[id(2)]
    pub now: u64,
    #[id(3)]
    pub sh4: Sh7750,
    #[id(4)]
    pub core: CoreRegs,
    #[id(5)]
    pub irq: Interrupts,
    #[id(6)]
    pub control: Control,
    #[id(7)]
    pub spg: Spg,
    #[id(8)]
    pub render: RenderControl,
    #[id(9)]
    pub ta: TileAccelerator,
    #[id(10)]
    pub yuv: YuvConverter,
    #[id(11)]
    pub ta_dma: TaDma,
    #[id(12)]
    pub bus_dma: BusDma,
    #[id(13)]
    pub g1_timing: G1Timing,
    #[id(14)]
    pub maple: MapleHost,
    #[id(15)]
    pub maple_cont: MapleContinuation,
    #[id(16)]
    pub sound: SoundState,
    #[id(17)]
    pub arm: Arm60State,
    #[id(18)]
    pub rtc: Clock,
    #[id(19)]
    pub resampler: CdResampler,
    #[id(20)]
    pub pending_render: bool,
    #[id(21)]
    pub pending_reset: bool,
}

impl HollyBoardState {
    /// Power-on baseline state for `profile`.
    #[must_use]
    pub fn reset_for(profile: BoardProfile) -> Self {
        let (sound, arm) = Sound::RESET.state();
        Self {
            kind: profile.kind,
            now: 0,
            sh4: Sh7750::power_on(profile.sh4_straps.mode_pins, profile.sh4_straps.version),
            core: CoreRegs::power_on(),
            irq: Interrupts::default(),
            control: Control::default(),
            spg: Spg::default(),
            render: RenderControl::default(),
            ta: TileAccelerator::new(),
            yuv: YuvConverter::default(),
            ta_dma: TaDma::default(),
            bus_dma: BusDma::default(),
            g1_timing: G1Timing::with_system_mode(profile.g1_system_mode),
            maple: MapleHost::default(),
            maple_cont: MapleContinuation::default(),
            sound,
            arm,
            rtc: Clock::default(),
            resampler: CdResampler::SILENT,
            pending_render: false,
            pending_reset: false,
        }
    }

    /// Encodes this scalar state into deterministic `top-state` `Pod` wire bytes.
    #[must_use]
    pub fn to_wire(&self) -> Vec<u8> {
        let mut sink = VecPut(Vec::with_capacity(Self::WIRE_LEN));
        self.put(&mut sink);
        sink.0
    }

    /// Decodes a scalar state from `top-state` `Pod` wire bytes.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Truncated`] or [`StateError::InvalidScalar`] when
    /// the byte stream does not match the exact `HollyBoardState` wire layout.
    pub fn from_wire(profile: BoardProfile, bytes: &[u8]) -> Result<Box<Self>, StateError> {
        let mut state = Box::new(Self::reset_for(profile));
        let mut reader = SliceGet { bytes, pos: 0 };
        state.get(&mut reader)?;
        if reader.pos != bytes.len() {
            return Err(StateError::Layout);
        }
        Ok(state)
    }
}

/// Complete board snapshot: validated `Pod` scalars plus backing RAM, VRAM and
/// wave RAM images.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HollySnapshot {
    /// Serialized scalar state of every chip on the board.
    pub state: Box<HollyBoardState>,
    /// Main SDRAM image (`16 MiB` or `32 MiB`).
    pub main_ram: Box<[u8]>,
    /// CLX2 VRAM image in 64-bit wide backing order (`8 MiB` or `16 MiB`).
    pub vram: Box<[u8]>,
    /// AICA wave RAM image (`2 MiB` or `8 MiB`).
    pub wave_ram: Box<[u8]>,
}

/// Owned backing memory blocks sized per [`BoardProfile`].
struct BoardMemory {
    main_ram: MemBlock,
    vram: MemBlock,
    wave_ram: MemBlock,
    /// For the blocks of the SH-4. Not in a state.
    written: Written,
}

impl fmt::Debug for BoardMemory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoardMemory")
            .field("main_ram_len", &self.main_ram.len())
            .field("vram_len", &self.vram.len())
            .field("wave_ram_len", &self.wave_ram.len())
            .field("written", &self.written)
            .finish()
    }
}

impl BoardMemory {
    fn new(profile: BoardProfile) -> Self {
        Self {
            main_ram: MemBlock::new(MAIN_RAM_ID, MemClass::Volatile, profile.main_ram_usize()),
            vram: MemBlock::new(VRAM_ID, MemClass::Volatile, profile.vram.bytes_usize()),
            wave_ram: MemBlock::new(
                WAVE_RAM_ID,
                MemClass::Volatile,
                profile.wave_ram.bytes() as usize,
            ),
            written: Written::EVERYTHING,
        }
    }

    /// A write to main RAM that no block of the SH-4 makes itself.
    fn store_main(&mut self, at: u32, data: &[u8]) {
        self.written.record(at, data.len());
        let _ = self.main_ram.write(at as usize, data);
    }
}

/// All chips and memories behind the SH-4 external bus.
///
/// Split from [`Sh7750`] inside [`HollyBoard`] so SH-4 steps can mutably
/// borrow the bus without cloning or interior mutability.
#[derive(Debug)]
struct HollyBus {
    profile: BoardProfile,
    now: u64,
    core: CoreRegs,
    irq: Interrupts,
    control: Control,
    spg: Spg,
    render: RenderControl,
    ta: TileAccelerator,
    yuv: YuvConverter,
    ta_dma: TaDma,
    bus_dma: BusDma,
    g1_timing: G1Timing,
    maple: MapleHost,
    maple_cont: MapleContinuation,
    sound: Sound,
    rtc: Clock,
    resampler: CdResampler,
    mem: BoardMemory,
    requests: HollyRequests,
    /// Scratch of a render, in no state.
    canvases: Vec<Canvas>,
}

impl HollyBus {
    fn power_on(profile: BoardProfile) -> Self {
        Self {
            profile,
            now: 0,
            core: CoreRegs::power_on(),
            irq: Interrupts::default(),
            control: Control::default(),
            spg: Spg::default(),
            render: RenderControl::default(),
            ta: TileAccelerator::new(),
            yuv: YuvConverter::default(),
            ta_dma: TaDma::default(),
            bus_dma: BusDma::default(),
            g1_timing: G1Timing::with_system_mode(profile.g1_system_mode),
            maple: MapleHost::default(),
            maple_cont: MapleContinuation::default(),
            sound: Sound::RESET,
            rtc: Clock::default(),
            resampler: CdResampler::SILENT,
            mem: BoardMemory::new(profile),
            requests: HollyRequests::default(),
            canvases: vec![Canvas::default(); CANVASES],
        }
    }

    fn reset_chips(&mut self) {
        self.core = CoreRegs::power_on();
        self.irq = Interrupts::default();
        self.control = Control::default();
        self.spg = Spg::default();
        self.render = RenderControl::default();
        self.ta = TileAccelerator::new();
        self.yuv = YuvConverter::default();
        self.ta_dma = TaDma::default();
        self.bus_dma = BusDma::default();
        self.g1_timing = G1Timing::with_system_mode(self.profile.g1_system_mode);
        self.maple = MapleHost::default();
        self.maple_cont = MapleContinuation::default();
        self.sound = Sound::RESET;
        self.resampler = CdResampler::SILENT;
        self.requests = HollyRequests::default();
    }

    fn with_irq<E: BoardEndpoints, R>(
        &mut self,
        endpoints: &E,
        action: impl FnOnce(&mut Self, &mut Interrupts) -> R,
    ) -> R {
        let mut raised = Interrupts::default();
        let result = action(self, &mut raised);
        self.raise(raised, endpoints);
        result
    }

    fn raise<E: BoardEndpoints>(&mut self, mut raised: Interrupts, endpoints: &E) {
        loop {
            let mut lines = 0u32;
            for (bit, level) in [
                (external::G1_EXTERNAL, endpoints.g1_external_irq()),
                (external::AICA, self.sound.chip().common.main_interrupt()),
                (external::MODEM, endpoints.g2_modem_irq()),
                (external::EXPANSION, endpoints.g2_expansion_irq()),
            ] {
                if level && !self.irq.external(bit) {
                    lines |= 1 << bit;
                }
                self.irq.set_external(bit, level);
            }
            let sources = self.irq.raise_from(&raised);
            if sources == 0 && lines == 0 {
                return;
            }
            raised = Interrupts::default();
            if sources & (1 << normal::VBLANK_IN) != 0 {
                self.maple.vblank_in(&mut raised);
            }
            if sources & (1 << normal::VBLANK_OUT) != 0 {
                self.maple.vblank_out(&mut raised);
            }
            self.bus_dma.interrupted_with_reachability(
                [sources, lines],
                &self.profile.reachability,
                &mut raised,
            );
        }
    }

    fn rom_shut(&mut self) -> bool {
        let shut = self.bus_dma.busy(Channel::Drive);
        if shut {
            self.irq.raise_error(error::G1_ROM_FLASH_ACCESS_DURING_DMA);
        }
        shut
    }

    /// A fetch or a data read, of up to one word, that a cache covers. The boot
    /// window gives its content during the drive's DMA and while a flash is
    /// busy too: firmware waits for the end of both in loops that are in the
    /// cache by then, and those never reach the closed bus or the flash.
    fn read_cached<E: BoardEndpoints, const N: usize>(
        &mut self,
        address: u32,
        endpoints: &mut E,
    ) -> [u8; N] {
        match decode(address, &self.profile) {
            Target::Boot(at) => boot_content(at, endpoints),
            _ => self.read(address, endpoints),
        }
    }

    fn read8<E: BoardEndpoints>(&mut self, address: u32, endpoints: &mut E) -> u8 {
        u8::from_le_bytes(self.read(address, endpoints))
    }

    fn read16<E: BoardEndpoints>(&mut self, address: u32, endpoints: &mut E) -> u16 {
        u16::from_le_bytes(self.read(address, endpoints))
    }

    fn read32<E: BoardEndpoints>(&mut self, address: u32, endpoints: &mut E) -> u32 {
        u32::from_le_bytes(self.read(address, endpoints))
    }

    fn read_burst<E: BoardEndpoints>(&mut self, address: u32, endpoints: &mut E) -> [u8; BURST] {
        if let Target::MainRam(at) = decode(address, &self.profile) {
            return load_slice(self.mem.main_ram.bytes(), at, 0);
        }
        let mut data = [0u8; BURST];
        for (at, word) in (address..).step_by(WORD).zip(data.chunks_exact_mut(WORD)) {
            word.copy_from_slice(&self.read::<WORD, E>(at, endpoints));
        }
        data
    }

    fn write8<E: BoardEndpoints>(&mut self, address: u32, value: u8, endpoints: &mut E) {
        self.write(address, value.to_le_bytes(), endpoints);
    }

    fn write16<E: BoardEndpoints>(&mut self, address: u32, value: u16, endpoints: &mut E) {
        self.write(address, value.to_le_bytes(), endpoints);
    }

    fn write32<E: BoardEndpoints>(&mut self, address: u32, value: u32, endpoints: &mut E) {
        self.write(address, value.to_le_bytes(), endpoints);
    }

    fn write_burst<E: BoardEndpoints>(
        &mut self,
        address: u32,
        data: &[u8; BURST],
        endpoints: &mut E,
    ) {
        let vram_geom = self.profile.vram;
        match decode(address, &self.profile) {
            Target::MainRam(at) => self.mem.store_main(at, data),
            Target::Texture64(at) => {
                vram::write_with(&mut self.mem.vram, Path::Wide, at, data, vram_geom);
            }
            Target::Texture32(at) => {
                vram::write_with(&mut self.mem.vram, Path::Narrow, at, data, vram_geom);
            }
            Target::TaParameters(_) => {
                let words = burst_words(data);
                self.with_irq(endpoints, |bus, irq| {
                    bus.ta
                        .feed_with(&words, &mut bus.core, &mut bus.mem.vram, irq, vram_geom);
                });
            }
            Target::TaYuv(_) => {
                self.with_irq(endpoints, |bus, irq| {
                    bus.yuv
                        .feed_with(data, &mut bus.core, &mut bus.mem.vram, irq, vram_geom);
                });
            }
            Target::TaTexture(at) => {
                let path = self.ta_dma.texture_path(address);
                vram::write_with(&mut self.mem.vram, path, at, data, vram_geom);
            }
            _ => {
                for (at, word) in (address..).step_by(WORD).zip(burst_words(data)) {
                    self.write32(at, word, endpoints);
                }
            }
        }
    }

    fn read<const N: usize, E: BoardEndpoints>(
        &mut self,
        address: u32,
        endpoints: &mut E,
    ) -> [u8; N] {
        let target = decode(address, &self.profile);
        let width = u8::try_from(N).unwrap_or(4);
        let now = self.now;
        match target {
            Target::MainRam(at) => load_slice(self.mem.main_ram.bytes(), at, 0),
            Target::Texture64(at) => {
                vram::read_with(self.mem.vram.bytes(), Path::Wide, at, self.profile.vram)
            }
            Target::Texture32(at) => {
                vram::read_with(self.mem.vram.bytes(), Path::Narrow, at, self.profile.vram)
            }
            Target::SoundRam(at) => each_byte(at, |off| {
                self.sound
                    .read_memory_byte(off, self.profile.wave_ram, self.mem.wave_ram.bytes())
            }),
            Target::Boot(_) | Target::Backup(_) if self.rom_shut() => [0; N],
            Target::Boot(at) => {
                let value = endpoints.read_boot(at, width, now);
                self.raise(Interrupts::default(), endpoints);
                low_bytes(value)
            }
            Target::Backup(at) => {
                let value = endpoints.read_backup(at, width, now);
                self.raise(Interrupts::default(), endpoints);
                low_bytes(value)
            }
            Target::G1Device(at) => {
                let value = endpoints.read_g1_reg(at, width, now);
                self.raise(Interrupts::default(), endpoints);
                low_bytes(value)
            }
            Target::G2Modem(_) | Target::G2Expansion(_) => {
                let physical = target.g2_physical().unwrap_or(address);
                if let Some(value) = endpoints.read_g2(physical, width, now) {
                    self.raise(Interrupts::default(), endpoints);
                    low_bytes(value)
                } else {
                    self.irq.raise_error(error::G2_CPU_ACCESS_TIME_OUT);
                    [0xFF; N]
                }
            }
            _ => {
                let word = self.read_register(target, endpoints).to_le_bytes();
                each_byte(address, |at| word[at as usize % WORD])
            }
        }
    }

    fn write<const N: usize, E: BoardEndpoints>(
        &mut self,
        address: u32,
        data: [u8; N],
        endpoints: &mut E,
    ) {
        let target = decode(address, &self.profile);
        let width = u8::try_from(N).unwrap_or(4);
        let now = self.now;
        match target {
            Target::MainRam(at) => self.mem.store_main(at, &data),
            Target::Texture64(at) => {
                vram::write_with(&mut self.mem.vram, Path::Wide, at, &data, self.profile.vram);
            }
            Target::Texture32(at) => {
                vram::write_with(
                    &mut self.mem.vram,
                    Path::Narrow,
                    at,
                    &data,
                    self.profile.vram,
                );
            }
            Target::SoundRam(at) => {
                for (off, byte) in (at..).zip(data) {
                    self.sound.write_memory_byte(
                        off,
                        byte,
                        self.profile.wave_ram,
                        &mut self.mem.wave_ram,
                    );
                }
            }
            Target::Boot(at) => {
                if self.rom_shut() {
                    return;
                }
                endpoints.write_boot(at, width, from_low_bytes(&data), now);
                self.mem.written.record_all();
                self.raise(Interrupts::default(), endpoints);
            }
            Target::Backup(at) => {
                if self.rom_shut() {
                    return;
                }
                endpoints.write_backup(at, width, from_low_bytes(&data), now);
                self.raise(Interrupts::default(), endpoints);
            }
            Target::G1Device(at) => {
                endpoints.write_g1_reg(at, width, from_low_bytes(&data), now);
                self.raise(Interrupts::default(), endpoints);
            }
            Target::G2Modem(_) | Target::G2Expansion(_) => {
                let physical = target.g2_physical().unwrap_or(address);
                if endpoints.write_g2(physical, width, from_low_bytes(&data), now) {
                    self.raise(Interrupts::default(), endpoints);
                } else {
                    self.irq.raise_error(error::G2_CPU_ACCESS_TIME_OUT);
                }
            }
            _ => {
                let mut bytes = [0u8; WORD];
                for (at, byte) in (address as usize..).zip(data) {
                    bytes[at % WORD] = byte;
                }
                self.write_register(target, u32::from_le_bytes(bytes), endpoints);
            }
        }
    }

    fn read_register<E: BoardEndpoints>(&mut self, target: Target, endpoints: &E) -> u32 {
        match target {
            Target::AicaRegisters(at) => {
                let value = self.sound.read_register(at & !3);
                self.raise(Interrupts::default(), endpoints);
                u32::from(value)
            }
            Target::Unmapped(at) => {
                if matches!(at, 0x0040_0000..=0x005F_5FFF) {
                    self.irq.raise_error(error::SH4_INHIBITED_AREA_ACCESS);
                }
                0
            }
            _ => self.peek_register(target, endpoints),
        }
    }

    fn peek_register<E: BoardEndpoints>(&self, target: Target, endpoints: &E) -> u32 {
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
            Target::G1Device(at) => endpoints.peek_g1_reg(at, 4),
            Target::G1Control(at) => {
                let at = at & !3;
                self.bus_dma
                    .read(at)
                    .or_else(|| self.g1_timing.read(at))
                    .unwrap_or(0)
            }
            Target::G2Control(at) => self.bus_dma.read(G2_DMA_OFFSET | (at & !3)).unwrap_or(0),
            Target::GraphicsDma(at) => self
                .bus_dma
                .read(GRAPHICS_DMA_OFFSET | (at & !3))
                .unwrap_or(0),
            Target::GraphicsCore(at) => match at & !3 {
                reg::SPG_STATUS => self.spg.status(&self.core),
                aligned => self.core.read(aligned),
            },
            Target::AicaRegisters(at) => u32::from(self.sound.peek_register(at & !3)),
            Target::AicaClock(at) => u32::from(self.rtc.read(at & !3).unwrap_or(0)),
            Target::G2Modem(_) | Target::G2Expansion(_) => target
                .g2_physical()
                .and_then(|physical| endpoints.peek_g2(physical, 4))
                .unwrap_or(u32::MAX),
            _ => 0,
        }
    }

    fn peek<const N: usize, E: BoardEndpoints>(&self, address: u32, endpoints: &E) -> [u8; N] {
        let target = decode(address, &self.profile);
        let width = u8::try_from(N).unwrap_or(4);
        match target {
            Target::MainRam(at) => load_slice(self.mem.main_ram.bytes(), at, 0),
            Target::Texture64(at) => {
                vram::read_with(self.mem.vram.bytes(), Path::Wide, at, self.profile.vram)
            }
            Target::Texture32(at) => {
                vram::read_with(self.mem.vram.bytes(), Path::Narrow, at, self.profile.vram)
            }
            Target::SoundRam(at) => each_byte(at, |off| {
                self.sound
                    .read_memory_byte(off, self.profile.wave_ram, self.mem.wave_ram.bytes())
            }),
            Target::Boot(at) => low_bytes(endpoints.peek_boot(at, width)),
            Target::Backup(at) => low_bytes(endpoints.peek_backup(at, width)),
            Target::G1Device(at) => low_bytes(endpoints.peek_g1_reg(at, width)),
            Target::G2Modem(_) | Target::G2Expansion(_) => {
                let value = target
                    .g2_physical()
                    .and_then(|physical| endpoints.peek_g2(physical, width))
                    .unwrap_or(u32::MAX);
                low_bytes(value)
            }
            _ => {
                let word = self.peek_register(target, endpoints).to_le_bytes();
                each_byte(address, |at| word[at as usize % WORD])
            }
        }
    }

    fn write_register<E: BoardEndpoints>(&mut self, target: Target, value: u32, endpoints: &E) {
        match target {
            Target::SystemBus(at) => self.write_system(at & !3, value),
            Target::Maple(at) => {
                self.with_irq(endpoints, |bus, irq| {
                    bus.maple.write(at & !3, value, irq);
                });
            }
            Target::G1Control(at) => {
                let offset = at & !3;
                if !self.g1_timing.write(offset, value) {
                    self.write_dma(offset, value, endpoints);
                }
            }
            Target::G2Control(at) => self.write_dma(G2_DMA_OFFSET | (at & !3), value, endpoints),
            Target::GraphicsDma(at) => {
                self.write_dma(GRAPHICS_DMA_OFFSET | (at & !3), value, endpoints);
            }
            Target::GraphicsCore(at) => self.write_core(at & !3, value),
            Target::AicaRegisters(at) => {
                let [low, high, ..] = value.to_le_bytes();
                let word = u16::from_le_bytes([low, high]);
                self.sound.write_register(
                    at & !3,
                    word,
                    self.profile.wave_ram,
                    &mut self.mem.wave_ram,
                );
                self.raise(Interrupts::default(), endpoints);
            }
            Target::AicaClock(at) => {
                let [low, high, ..] = value.to_le_bytes();
                self.rtc.write(at & !3, u16::from_le_bytes([low, high]));
            }
            Target::Unmapped(at) => {
                if matches!(at, 0x0040_0000..=0x005F_5FFF) {
                    self.irq.raise_error(error::SH4_INHIBITED_AREA_ACCESS);
                }
            }
            _ => {}
        }
    }

    fn write_dma<E: BoardEndpoints>(&mut self, offset: u32, value: u32, endpoints: &E) {
        let reachability = self.profile.reachability;
        self.with_irq(endpoints, |bus, irq| {
            bus.bus_dma
                .write_with_reachability(offset, value, &reachability, irq);
        });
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

    fn channel_2_unit<E: BoardEndpoints>(&mut self, data: &[u8; BURST], endpoints: &mut E) {
        let Some(address) = self.ta_dma.channel_2() else {
            return;
        };
        self.write_burst(address, data, endpoints);
        self.with_irq(endpoints, |bus, irq| bus.ta_dma.channel_2_unit(irq));
    }

    fn step_g1_dma<E: BoardEndpoints>(&mut self, endpoints: &mut E) -> G1StepOutcome {
        let mut raised = Interrupts::default();
        let outcome = {
            let mut mem = G1BusMemory {
                profile: self.profile,
                mem: &mut self.mem,
                sound: &mut self.sound,
            };
            self.bus_dma.g1_step_with(
                endpoints.g1_mut(),
                &mut mem,
                &self.profile.reachability,
                &mut raised,
            )
        };
        self.raise(raised, endpoints);
        outcome
    }

    fn step_bus_dma<E: BoardEndpoints>(&mut self, channel: Channel, endpoints: &mut E) -> bool {
        if channel == Channel::Drive {
            return matches!(
                self.step_g1_dma(endpoints),
                G1StepOutcome::Committed { .. } | G1StepOutcome::End { state: Some(_), .. }
            );
        }
        let Some(Move {
            device,
            memory: address,
            to_memory,
        }) = self.bus_dma.next(channel)
        else {
            return false;
        };
        let external_index = match channel {
            Channel::External1 => Some(1),
            Channel::External2 => Some(2),
            Channel::Debug => Some(3),
            Channel::Drive | Channel::Sound | Channel::Graphics => None,
        };
        if let Some(number) = external_index {
            let target = decode(device, &self.profile).g2_physical();
            let now = self.now;
            let handled = match (target, to_memory) {
                (Some(physical), true) => {
                    let mut buf = [0u8; UNIT_BYTES];
                    if endpoints.g2_dma_read(channel, physical, &mut buf, now) {
                        self.write_burst(address, &buf, endpoints);
                        true
                    } else {
                        false
                    }
                }
                (Some(physical), false) if endpoints.g2_accepts_dma_write(channel, physical) => {
                    let buf = self.read_burst(address, endpoints);
                    endpoints.g2_dma_write(channel, physical, &buf, now)
                }
                _ => false,
            };
            if !handled {
                self.irq.raise_error(error::G2_DMA_TIME_OUT_FIRST + number);
                if to_memory {
                    self.write_burst(address, &[0xFF; BURST], endpoints);
                }
            }
        } else {
            let (from, to) = if to_memory {
                (device, address)
            } else {
                (address, device)
            };
            let data = self.read_burst(from, endpoints);
            self.write_burst(to, &data, endpoints);
        }
        self.with_irq(endpoints, |bus, irq| bus.bus_dma.moved(channel, irq));
        true
    }

    fn step_sort_dma<E: BoardEndpoints>(&mut self, endpoints: &mut E) -> bool {
        match self.ta_dma.sort() {
            None => return false,
            Some(SortStep::Link { address, wide }) => {
                let link = if wide {
                    self.read32(address, endpoints)
                } else {
                    u32::from(self.read16(address, endpoints))
                };
                self.with_irq(endpoints, |bus, irq| bus.ta_dma.sort_link(link, irq));
            }
            Some(SortStep::Unit { address }) => {
                let data = self.read_burst(address, endpoints);
                self.write_burst(FIFO_POLYGON, &data, endpoints);
                self.with_irq(endpoints, |bus, irq| {
                    bus.ta_dma.sort_unit(&burst_words(&data), irq);
                });
            }
        }
        true
    }

    fn step_maple<E: BoardEndpoints>(&mut self, endpoints: &mut E) -> MapleStepOutcome {
        let clock = MapleClock {
            now: self.now,
            timeout_ticks: self.profile.clocks.ticks_from_ns(self.maple.timeout_ns()),
        };
        let mut raised = Interrupts::default();
        let outcome = {
            let mut mem = MapleMainMemory {
                profile: self.profile,
                mem: &mut self.mem,
            };
            self.maple_cont.step(
                &mut self.maple,
                endpoints.maple_mut(),
                &mut mem,
                &mut raised,
                clock,
            )
        };
        self.raise(raised, endpoints);
        outcome
    }
}

/// Shared SH-4 / Holly / `PowerVR2` / AICA / Maple board runner.
#[derive(Debug)]
pub struct HollyBoard {
    sh4: Sh7750,
    bus: HollyBus,
}

impl HollyBoard {
    /// Powers on a new board with RAM, VRAM and wave RAM sized per `profile`.
    #[must_use]
    pub fn power_on(profile: BoardProfile) -> Self {
        let sh4 = Sh7750::power_on(profile.sh4_straps.mode_pins, profile.sh4_straps.version);
        let bus = HollyBus::power_on(profile);
        Self { sh4, bus }
    }

    /// Resets the SH-4, Holly, AICA/ARM and attached endpoints while retaining
    /// backing RAM contents, current tick and the battery-backed AICA RTC.
    pub fn reset<E: BoardEndpoints>(&mut self, endpoints: &mut E) {
        self.sh4.reset(Reset::PowerOn);
        self.bus.reset_chips();
        self.bus.mem.written.record_all();
        endpoints.reset();
        self.sync_lines(endpoints);
    }

    /// Immutable hardware profile of this board.
    #[must_use]
    pub const fn profile(&self) -> BoardProfile {
        self.bus.profile
    }

    /// Current emulated tick in this board's clock domain.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.bus.now
    }

    /// Updates the current emulated tick and advances board-local endpoints.
    pub fn set_now<E: BoardEndpoints>(&mut self, now: u64, endpoints: &mut E) {
        self.bus.now = now;
        endpoints.step_to(now);
        self.sync_lines(endpoints);
    }

    /// Returns and clears pending render / reset requests from guest writes.
    pub const fn take_requests(&mut self) -> HollyRequests {
        core::mem::replace(
            &mut self.bus.requests,
            HollyRequests {
                render: false,
                reset: false,
            },
        )
    }

    /// Read-only access to the SH-4 processor.
    #[must_use]
    pub const fn sh4(&self) -> &Sh7750 {
        &self.sh4
    }

    /// Mutable access to the SH-4 processor.
    pub const fn sh4_mut(&mut self) -> &mut Sh7750 {
        &mut self.sh4
    }

    /// Read-only access to Holly `PowerVR2` CORE registers.
    #[must_use]
    pub const fn core(&self) -> &CoreRegs {
        &self.bus.core
    }

    /// Mutable access to Holly `PowerVR2` CORE registers.
    pub const fn core_mut(&mut self) -> &mut CoreRegs {
        &mut self.bus.core
    }

    /// Read-only access to Holly interrupt status and masks.
    #[must_use]
    pub const fn irq(&self) -> &Interrupts {
        &self.bus.irq
    }

    /// Read-only access to Holly sync pulse generator state.
    #[must_use]
    pub const fn spg(&self) -> &Spg {
        &self.bus.spg
    }

    /// Read-only access to Holly render progress controller.
    #[must_use]
    pub const fn render_control(&self) -> &RenderControl {
        &self.bus.render
    }

    /// Read-only access to the tile accelerator state.
    #[must_use]
    pub const fn ta(&self) -> &TileAccelerator {
        &self.bus.ta
    }

    /// Read-only access to the YUV converter state.
    #[must_use]
    pub const fn yuv(&self) -> &YuvConverter {
        &self.bus.yuv
    }

    /// Read-only access to Holly TA channel 2 and sort DMA state.
    #[must_use]
    pub const fn ta_dma(&self) -> &TaDma {
        &self.bus.ta_dma
    }

    /// Read-only access to Holly bus DMA channels.
    #[must_use]
    pub const fn bus_dma(&self) -> &BusDma {
        &self.bus.bus_dma
    }

    /// Read-only access to G1 cycle timing and strap registers.
    #[must_use]
    pub const fn g1_timing(&self) -> &G1Timing {
        &self.bus.g1_timing
    }

    /// Read-only access to Holly Maple host registers.
    #[must_use]
    pub const fn maple(&self) -> &MapleHost {
        &self.bus.maple
    }

    /// Read-only access to Maple raw continuation state.
    #[must_use]
    pub const fn maple_continuation(&self) -> &MapleContinuation {
        &self.bus.maple_cont
    }

    /// Read-only access to the AICA + ARM7DI sound subsystem.
    #[must_use]
    pub const fn sound(&self) -> &Sound {
        &self.bus.sound
    }

    /// Read-only access to the AICA real-time clock.
    #[must_use]
    pub const fn rtc(&self) -> &Clock {
        &self.bus.rtc
    }

    /// Mutable access to the AICA real-time clock.
    #[must_use]
    pub const fn rtc_mut(&mut self) -> &mut Clock {
        &mut self.bus.rtc
    }

    /// Advances the AICA real-time clock by `cycles` ticks of its 32.768 kHz crystal.
    pub fn advance_rtc(&mut self, cycles: u64) {
        self.bus.rtc.run(cycles);
    }

    /// Read-only access to the deterministic 44.1 -> 48 kHz resampler.
    #[must_use]
    pub const fn resampler(&self) -> &CdResampler {
        &self.bus.resampler
    }

    /// Read-only access to SH-4 main SDRAM (`16 MiB` or `32 MiB`).
    #[must_use]
    pub const fn main_ram(&self) -> &MemBlock {
        &self.bus.mem.main_ram
    }

    /// Mutable access to SH-4 main SDRAM.
    pub const fn main_ram_mut(&mut self) -> &mut MemBlock {
        self.bus.mem.written.record_all();
        &mut self.bus.mem.main_ram
    }

    /// Read-only access to CLX2 VRAM in 64-bit wide backing order (`8 MiB` or `16 MiB`).
    #[must_use]
    pub const fn vram(&self) -> &MemBlock {
        &self.bus.mem.vram
    }

    /// Mutable access to CLX2 VRAM.
    pub const fn vram_mut(&mut self) -> &mut MemBlock {
        &mut self.bus.mem.vram
    }

    /// Read-only access to AICA wave RAM (`2 MiB` or `8 MiB`).
    #[must_use]
    pub const fn wave_ram(&self) -> &MemBlock {
        &self.bus.mem.wave_ram
    }

    /// Mutable access to AICA wave RAM.
    pub const fn wave_ram_mut(&mut self) -> &mut MemBlock {
        &mut self.bus.mem.wave_ram
    }

    /// Visits all three memory blocks in canonical `(path, key)` order
    /// (`main_ram`, `vram`, `wave_ram`).
    pub fn blocks(&self, mut f: impl FnMut(&MemBlock)) {
        f(&self.bus.mem.main_ram);
        f(&self.bus.mem.vram);
        f(&self.bus.mem.wave_ram);
    }

    /// Mutably visits all three memory blocks in canonical `(path, key)` order.
    pub fn blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        self.bus.mem.written.record_all();
        f(&mut self.bus.mem.main_ram);
        f(&mut self.bus.mem.vram);
        f(&mut self.bus.mem.wave_ram);
    }

    /// Synchronises external interrupt lines into `SB_ISTEXT`, drives the SH-4
    /// INTC IRL pins, and refreshes SH-4 GPIO port pin levels from `endpoints`.
    pub fn sync_lines<E: BoardEndpoints>(&mut self, endpoints: &E) {
        self.bus.raise(Interrupts::default(), endpoints);
        let irl = self
            .bus
            .irq
            .highest_pending()
            .map_or(NO_IRL_REQUEST, Level::irl_code);
        let modules = &mut self.sh4.on_chip;
        modules.intc.set_irl(irl);
        let outputs = modules.port.outputs();
        let levels = modules.port.levels();
        modules
            .port
            .set_pins(endpoints.port_levels(outputs, levels));
        modules.port.drive(&mut modules.intc);
    }

    /// Offers any pending interrupt to the SH-4 and executes one instruction
    /// (or delayed branch plus delay slot).
    pub fn step_cpu<E: BoardEndpoints>(&mut self, endpoints: &mut E) -> Event {
        self.sync_lines(endpoints);
        let _ = self.sh4.interrupt();
        let event = {
            let mut ext = Sh4External {
                bus: &mut self.bus,
                endpoints,
            };
            self.sh4.step(&mut ext)
        };
        self.sync_lines(endpoints);
        event
    }

    /// Executes one fine-grained SH-4 part (up to and including its next bus
    /// access), returning `Some(event)` when the instruction completes.
    pub fn part_cpu<E: BoardEndpoints>(&mut self, endpoints: &mut E) -> Option<Event> {
        let event = {
            let mut ext = Sh4External {
                bus: &mut self.bus,
                endpoints,
            };
            self.sh4.part(&mut ext)
        };
        self.sync_lines(endpoints);
        event
    }

    /// Executes one fine-grained SH-4 part while supplying on-chip module
    /// clocks lazily via `owed` whenever the processor accesses an on-chip
    /// peripheral register (`External::owed`).
    pub fn part_cpu_with_owed<E: BoardEndpoints>(
        &mut self,
        endpoints: &mut E,
        owed: impl FnMut() -> Owed,
    ) -> Option<Event> {
        let event = {
            let mut ext = Sh4ExternalOwed {
                bus: &mut self.bus,
                endpoints,
                owed,
            };
            self.sh4.part(&mut ext)
        };
        self.sync_lines(endpoints);
        event
    }

    /// Advances SH-4 on-chip module clocks (core watchdog, BSC refresh, TMU/SCI/SCIF).
    pub fn advance_sh4_clocks<E: BoardEndpoints>(
        &mut self,
        owed: Owed,
        endpoints: &mut E,
    ) -> Option<Overflow> {
        let overflow = self.sh4.core_clocks(owed.core);
        self.sh4.bus_clocks(owed.bus);
        {
            let mut ext = Sh4External {
                bus: &mut self.bus,
                endpoints,
            };
            self.sh4.peripheral_clocks(owed.peripheral, &mut ext);
        }
        self.sync_lines(endpoints);
        overflow
    }

    /// Queries the SH-4 on-chip module clock horizon.
    #[must_use]
    pub fn sh4_horizon(&self) -> Horizon {
        self.sh4.horizon()
    }

    /// Services one SH-4 DMAC unit. The caller makes the requests of Holly for
    /// channel 2, one for each unit: a request that is left over would start
    /// the next transfer before Holly takes its data.
    pub fn step_sh4_dmac<E: BoardEndpoints>(&mut self, endpoints: &mut E) -> Option<Unit> {
        if !self.sh4.on_chip.cpg.clocked(Block::Dmac) || !self.sh4.on_chip.dmac.pending() {
            return None;
        }
        let unit = {
            let mut ext = Sh4External {
                bus: &mut self.bus,
                endpoints,
            };
            self.sh4.dma_unit(&mut ext)
        };
        self.sync_lines(endpoints);
        unit
    }

    /// Direct physical bus read (8-bit) with full device side effects.
    pub fn read8<E: BoardEndpoints>(&mut self, address: u32, endpoints: &mut E) -> u8 {
        let value = self.bus.read8(address, endpoints);
        self.sync_lines(endpoints);
        value
    }

    /// Direct physical bus read (16-bit) with full device side effects.
    pub fn read16<E: BoardEndpoints>(&mut self, address: u32, endpoints: &mut E) -> u16 {
        let value = self.bus.read16(address, endpoints);
        self.sync_lines(endpoints);
        value
    }

    /// Direct physical bus read (32-bit) with full device side effects.
    pub fn read32<E: BoardEndpoints>(&mut self, address: u32, endpoints: &mut E) -> u32 {
        let value = self.bus.read32(address, endpoints);
        self.sync_lines(endpoints);
        value
    }

    /// Direct physical bus write (8-bit) with full device side effects.
    pub fn write8<E: BoardEndpoints>(&mut self, address: u32, value: u8, endpoints: &mut E) {
        self.bus.write8(address, value, endpoints);
        self.sync_lines(endpoints);
    }

    /// Direct physical bus write (16-bit) with full device side effects.
    pub fn write16<E: BoardEndpoints>(&mut self, address: u32, value: u16, endpoints: &mut E) {
        self.bus.write16(address, value, endpoints);
        self.sync_lines(endpoints);
    }

    /// Direct physical bus write (32-bit) with full device side effects.
    pub fn write32<E: BoardEndpoints>(&mut self, address: u32, value: u32, endpoints: &mut E) {
        self.bus.write32(address, value, endpoints);
        self.sync_lines(endpoints);
    }

    /// Direct physical 32-byte burst write (same path as SH-4 store queues).
    pub fn write_burst<E: BoardEndpoints>(
        &mut self,
        address: u32,
        data: &[u8; BURST],
        endpoints: &mut E,
    ) {
        self.bus.write_burst(address, data, endpoints);
        self.sync_lines(endpoints);
    }

    /// Side-effect-free physical 8-bit peek.
    #[must_use]
    pub fn peek8<E: BoardEndpoints>(&self, address: u32, endpoints: &E) -> u8 {
        u8::from_le_bytes(self.bus.peek(address, endpoints))
    }

    /// Side-effect-free physical 16-bit peek.
    #[must_use]
    pub fn peek16<E: BoardEndpoints>(&self, address: u32, endpoints: &E) -> u16 {
        u16::from_le_bytes(self.bus.peek(address, endpoints))
    }

    /// Side-effect-free physical 32-bit peek.
    #[must_use]
    pub fn peek32<E: BoardEndpoints>(&self, address: u32, endpoints: &E) -> u32 {
        u32::from_le_bytes(self.bus.peek(address, endpoints))
    }

    /// Side-effect-free G1 DMA readiness check under `profile.reachability`.
    #[must_use]
    pub fn g1_readiness<E: BoardEndpoints>(&self, endpoints: &E) -> G1Poll {
        self.bus
            .bus_dma
            .g1_readiness_with(endpoints.g1(), &self.bus.profile.reachability)
    }

    /// Executes one atomic G1 DMA unit transfer via `BusDma::g1_step_with`
    /// under `profile.reachability`.
    pub fn step_g1_dma<E: BoardEndpoints>(&mut self, endpoints: &mut E) -> G1StepOutcome {
        let outcome = self.bus.step_g1_dma(endpoints);
        self.sync_lines(endpoints);
        outcome
    }

    /// Steps one 32-byte unit of any Holly bus DMA `channel`.
    pub fn step_bus_dma<E: BoardEndpoints>(&mut self, channel: Channel, endpoints: &mut E) -> bool {
        let moved = self.bus.step_bus_dma(channel, endpoints);
        self.sync_lines(endpoints);
        moved
    }

    /// Steps one link or unit of Holly TA sort DMA.
    pub fn step_sort_dma<E: BoardEndpoints>(&mut self, endpoints: &mut E) -> bool {
        let moved = self.bus.step_sort_dma(endpoints);
        self.sync_lines(endpoints);
        moved
    }

    /// Advances the Maple table walk or polls an in-flight raw Maple frame
    /// exchange via [`MapleContinuation`].
    pub fn step_maple<E: BoardEndpoints>(&mut self, endpoints: &mut E) -> MapleStepOutcome {
        let outcome = self.bus.step_maple(endpoints);
        self.sync_lines(endpoints);
        outcome
    }

    /// Notifies the Maple host that the post-`VBlank` start delay has elapsed.
    pub fn maple_delay_over<E: BoardEndpoints>(&mut self, endpoints: &E) {
        self.bus.with_irq(endpoints, |bus, irq| {
            bus.maple.delay_over(irq);
        });
        self.sync_lines(endpoints);
    }

    /// Advances the SPG raster counter by `pixel_clocks` and propagates any
    /// blanking / Maple triggers.
    pub fn advance_raster<E: BoardEndpoints>(&mut self, pixel_clocks: u32, endpoints: &E) {
        self.bus.with_irq(endpoints, |bus, irq| {
            bus.spg.advance(&bus.core, irq, pixel_clocks);
        });
        self.sync_lines(endpoints);
    }

    /// Delivers a light-gun sensor pulse on Maple `port` (`0..=3`).
    pub fn light_gun_pulse(&mut self, port: u8) {
        if self.bus.maple.light_gun() == Some(port) {
            self.bus.spg.latch_trigger(&mut self.bus.core);
        }
    }

    /// Starts the pending render, snapshots VRAM using `profile.vram`
    /// (`VramGeometry`), renders via `top-pvr2`, and writes rendered tiles
    /// back into VRAM. `workers` draws, and no byte depends on it. Returns
    /// `false` if the CORE rejected `STARTRENDER` (busy or held in `SOFTRESET`).
    pub fn execute_render<E: BoardEndpoints>(
        &mut self,
        duration: Duration,
        endpoints: &E,
        workers: &dyn Workers,
    ) -> bool {
        let started = self.bus.with_irq(endpoints, |bus, irq| {
            bus.render.start(&bus.core, duration, irq)
        });
        if !started {
            return false;
        }
        let geometry = self.bus.profile.vram;
        let frozen = self.bus.mem.vram.bytes()[..geometry.bytes_usize()].to_vec();
        graphics::render_into_block(
            &self.bus.core,
            &frozen,
            &mut self.bus.mem.vram,
            geometry,
            &mut self.bus.canvases,
            workers,
        );
        self.sync_lines(endpoints);
        true
    }

    /// Advances the render completion timer by `clocks` and raises ISP / TSP /
    /// VIDEO completion interrupts when due.
    pub fn advance_render<E: BoardEndpoints>(&mut self, clocks: u32, endpoints: &E) {
        self.bus.with_irq(endpoints, |bus, irq| {
            bus.render.advance(clocks, irq);
        });
        self.sync_lines(endpoints);
    }

    /// Builds a read-only `PowerVR2` render [`Snapshot`] bounded to
    /// `profile.vram`.
    #[must_use]
    pub fn render_snapshot(&self) -> Snapshot<'_> {
        graphics::snapshot(
            &self.bus.core,
            self.bus.mem.vram.bytes(),
            self.bus.profile.vram,
        )
    }

    /// Renders the current VRAM snapshot into an external `dest` buffer via
    /// `top_pvr2::frame::render_with` using `profile.vram`.
    ///
    /// # Panics
    ///
    /// Panics when `dest.len() < self.profile().vram.bytes_usize()`.
    pub fn render_into(&self, dest: &mut [u8]) {
        graphics::render(
            &self.bus.core,
            self.bus.mem.vram.bytes(),
            dest,
            self.bus.profile.vram,
        );
    }

    /// Computes the display [`Picture`] window for `field2` wrapped to
    /// `profile.vram`.
    #[must_use]
    pub fn picture(&self, field2: bool) -> Picture {
        graphics::picture(&self.bus.core, field2, self.bus.profile.vram)
    }

    /// Reads one displayed scanline via `top_pvr2::readout::read_line_with`
    /// using `profile.vram`.
    pub fn read_scanline(&self, field2: bool, line: u32, pixels: &mut [Output]) -> bool {
        let pic = self.picture(field2);
        graphics::read_line(
            &self.bus.core,
            self.bus.mem.vram.bytes(),
            &pic,
            line,
            self.bus.profile.vram,
            pixels,
        )
    }

    /// Runs one native 44.1 kHz AICA + ARM7DI sample, injecting external audio
    /// from `endpoints`, pushing the result into the 48 kHz resampler, and
    /// propagating AICA interrupts to Holly / SH-4.
    pub fn step_sound_sample<E: BoardEndpoints>(&mut self, endpoints: &mut E) -> [i16; 2] {
        let external = endpoints.external_audio_sample(self.bus.now);
        let sample = self.bus.sound.sample(
            external,
            self.bus.profile.wave_ram,
            &mut self.bus.mem.wave_ram,
        );
        self.bus.resampler.push(sample);
        self.sync_lines(endpoints);
        sample
    }

    /// Pulls one deterministic 48 kHz host audio stereo pair from the
    /// band-limited resampler, clamped to `i16`.
    #[must_use]
    pub fn pull_host_audio_sample(&mut self) -> [i16; 2] {
        self.bus.resampler.pull().map(|sample| {
            i16::try_from(sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap_or(0)
        })
    }

    /// Earliest pending board or endpoint event deadline in ticks, if any.
    ///
    /// The deadline of a render counts from the present, so it is late while
    /// the render timer is behind. A scheduler with [`FreeClocks`] computes the
    /// raster, render and on-chip events from its own counts instead.
    #[must_use]
    pub fn next_event_at<E: BoardEndpoints>(&self, endpoints: &E) -> Option<u64> {
        let mut earliest = endpoints.next_event_at();
        if let Some(maple_at) = self.bus.maple_cont.next_poll_at() {
            earliest = Some(earliest.map_or(maple_at, |cur| cur.min(maple_at)));
        }
        if let G1Poll::Pending {
            retry_at: Some(retry),
            ..
        } = self.g1_readiness(endpoints)
        {
            earliest = Some(earliest.map_or(retry, |cur| cur.min(retry)));
        }
        if let Some(render_clocks) = self.bus.render.next_event() {
            let at = self.bus.now.saturating_add(
                u64::from(render_clocks).saturating_mul(self.bus.profile.clocks.bus_ticks),
            );
            earliest = Some(earliest.map_or(at, |cur| cur.min(at)));
        }
        earliest
    }

    /// Captures all scalar chip state into a boxed `Pod` [`HollyBoardState`].
    #[must_use]
    pub fn save_state(&self) -> Box<HollyBoardState> {
        let mut out = Box::new(HollyBoardState::reset_for(self.bus.profile));
        self.save_state_into(&mut out);
        out
    }

    /// Writes all scalar chip state into `out` without heap allocation.
    pub fn save_state_into(&self, out: &mut HollyBoardState) {
        let (sound, arm) = self.bus.sound.state();
        out.kind = self.bus.profile.kind;
        out.now = self.bus.now;
        out.sh4 = self.sh4;
        out.core = self.bus.core;
        out.irq = self.bus.irq;
        out.control = self.bus.control;
        out.spg = self.bus.spg;
        out.render = self.bus.render;
        out.ta = self.bus.ta;
        out.yuv = self.bus.yuv;
        out.ta_dma = self.bus.ta_dma;
        out.bus_dma = self.bus.bus_dma;
        out.g1_timing = self.bus.g1_timing;
        out.maple = self.bus.maple;
        out.maple_cont = self.bus.maple_cont;
        out.sound = sound;
        out.arm = arm;
        out.rtc = self.bus.rtc;
        out.resampler = self.bus.resampler;
        out.pending_render = self.bus.requests.render;
        out.pending_reset = self.bus.requests.reset;
    }

    /// Validates `state` against this board's profile and every chip invariant
    /// without mutating `self`.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Identity`] on a `BoardKind` mismatch or
    /// [`StateError::InvalidScalar`] when any chip invariant fails.
    pub fn validate_state(&self, state: &HollyBoardState) -> Result<(), StateError> {
        if state.kind != self.bus.profile.kind {
            return Err(StateError::Identity);
        }
        if !state.sh4.is_valid()
            || !state.ta.is_valid()
            || !state.bus_dma.is_valid()
            || !state.maple_cont.is_valid()
            || !state.resampler.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Sound::validate(&state.sound, &state.arm)?;
        Ok(())
    }

    /// Atomically validates and restores scalar chip state.
    ///
    /// # Errors
    ///
    /// Returns an error without mutating `self` when validation fails.
    pub fn restore_state(&mut self, state: &HollyBoardState) -> Result<(), StateError> {
        self.validate_state(state)?;
        let mut sound = Sound::RESET;
        sound.restore(&state.sound, &state.arm)?;
        self.sh4 = state.sh4;
        self.bus.now = state.now;
        self.bus.core = state.core;
        self.bus.irq = state.irq;
        self.bus.control = state.control;
        self.bus.spg = state.spg;
        self.bus.render = state.render;
        self.bus.ta = state.ta;
        self.bus.yuv = state.yuv;
        self.bus.ta_dma = state.ta_dma;
        self.bus.bus_dma = state.bus_dma;
        self.bus.g1_timing = state.g1_timing;
        self.bus.maple = state.maple;
        self.bus.maple_cont = state.maple_cont;
        self.bus.sound = sound;
        self.bus.rtc = state.rtc;
        self.bus.resampler = state.resampler;
        self.bus.requests = HollyRequests {
            render: state.pending_render,
            reset: state.pending_reset,
        };
        self.bus.mem.written.record_all();
        Ok(())
    }

    /// Captures a complete deterministic snapshot of scalars and all three RAM
    /// blocks.
    #[must_use]
    pub fn save_snapshot(&self) -> HollySnapshot {
        HollySnapshot {
            state: self.save_state(),
            main_ram: self.bus.mem.main_ram.bytes().to_vec().into_boxed_slice(),
            vram: self.bus.mem.vram.bytes().to_vec().into_boxed_slice(),
            wave_ram: self.bus.mem.wave_ram.bytes().to_vec().into_boxed_slice(),
        }
    }

    /// Atomically validates and restores scalars and all three RAM blocks.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Layout`] if any memory block length disagrees with
    /// [`Self::profile`], or a scalar/identity validation error, leaving live
    /// state untouched on failure.
    pub fn restore_snapshot(&mut self, snapshot: &HollySnapshot) -> Result<(), StateError> {
        if snapshot.main_ram.len() != self.bus.profile.main_ram_usize()
            || snapshot.vram.len() != self.bus.profile.vram.bytes_usize()
            || snapshot.wave_ram.len() != self.bus.profile.wave_ram.bytes() as usize
        {
            return Err(StateError::Layout);
        }
        self.validate_state(&snapshot.state)?;
        self.restore_state(&snapshot.state)?;
        let _ = self.bus.mem.main_ram.write(0, &snapshot.main_ram);
        let _ = self.bus.mem.vram.write(0, &snapshot.vram);
        let _ = self.bus.mem.wave_ram.write(0, &snapshot.wave_ram);
        Ok(())
    }

    /// Deterministic 64-bit `Xxh64` digest covering all `Pod` scalar wire bytes
    /// and main RAM, VRAM and wave RAM contents.
    #[must_use]
    pub fn state_hash(&self) -> u64 {
        let mut h = Xxh64::new(0);
        let state = self.save_state();
        state.put(&mut h);
        h.put(self.bus.mem.main_ram.bytes());
        h.put(self.bus.mem.vram.bytes());
        h.put(self.bus.mem.wave_ram.bytes());
        h.finish()
    }
}

struct Sh4External<'a, E: BoardEndpoints> {
    bus: &'a mut HollyBus,
    endpoints: &'a mut E,
}

impl<E: BoardEndpoints> External for Sh4External<'_, E> {
    fn read8(&mut self, address: u32) -> u8 {
        self.bus.read8(address, self.endpoints)
    }

    fn read16(&mut self, address: u32) -> u16 {
        self.bus.read16(address, self.endpoints)
    }

    fn fetch_cached16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.bus.read_cached(address, self.endpoints))
    }

    fn read_cached8(&mut self, address: u32) -> u8 {
        u8::from_le_bytes(self.bus.read_cached(address, self.endpoints))
    }

    fn read_cached16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.bus.read_cached(address, self.endpoints))
    }

    fn read_cached32(&mut self, address: u32) -> u32 {
        u32::from_le_bytes(self.bus.read_cached(address, self.endpoints))
    }

    fn read32(&mut self, address: u32) -> u32 {
        self.bus.read32(address, self.endpoints)
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.bus.read_burst(address, self.endpoints)
    }

    fn write8(&mut self, address: u32, value: u8) {
        self.bus.write8(address, value, self.endpoints);
    }

    fn write16(&mut self, address: u32, value: u16) {
        self.bus.write16(address, value, self.endpoints);
    }

    fn write32(&mut self, address: u32, value: u32) {
        self.bus.write32(address, value, self.endpoints);
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.bus.write_burst(address, data, self.endpoints);
    }

    fn device_write(&mut self, channel: usize, data: &[u8]) {
        if channel != TA_DMA_CHANNEL {
            return;
        }
        if let Ok(unit) = data.try_into() {
            self.bus.channel_2_unit(unit, self.endpoints);
        }
    }
}

struct Sh4ExternalOwed<'a, E: BoardEndpoints, F: FnMut() -> Owed> {
    bus: &'a mut HollyBus,
    endpoints: &'a mut E,
    owed: F,
}

impl<E: BoardEndpoints, F: FnMut() -> Owed> External for Sh4ExternalOwed<'_, E, F> {
    fn read8(&mut self, address: u32) -> u8 {
        self.bus.read8(address, self.endpoints)
    }

    fn read16(&mut self, address: u32) -> u16 {
        self.bus.read16(address, self.endpoints)
    }

    fn fetch_cached16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.bus.read_cached(address, self.endpoints))
    }

    fn read_cached8(&mut self, address: u32) -> u8 {
        u8::from_le_bytes(self.bus.read_cached(address, self.endpoints))
    }

    fn read_cached16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.bus.read_cached(address, self.endpoints))
    }

    fn read_cached32(&mut self, address: u32) -> u32 {
        u32::from_le_bytes(self.bus.read_cached(address, self.endpoints))
    }

    fn read32(&mut self, address: u32) -> u32 {
        self.bus.read32(address, self.endpoints)
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.bus.read_burst(address, self.endpoints)
    }

    fn write8(&mut self, address: u32, value: u8) {
        self.bus.write8(address, value, self.endpoints);
    }

    fn write16(&mut self, address: u32, value: u16) {
        self.bus.write16(address, value, self.endpoints);
    }

    fn write32(&mut self, address: u32, value: u32) {
        self.bus.write32(address, value, self.endpoints);
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.bus.write_burst(address, data, self.endpoints);
    }

    fn device_write(&mut self, channel: usize, data: &[u8]) {
        if channel != TA_DMA_CHANNEL {
            return;
        }
        if let Ok(unit) = data.try_into() {
            self.bus.channel_2_unit(unit, self.endpoints);
        }
    }

    fn owed(&mut self) -> Owed {
        (self.owed)()
    }
}

struct G1BusMemory<'a> {
    profile: BoardProfile,
    mem: &'a mut BoardMemory,
    sound: &'a mut Sound,
}

impl G1Memory for G1BusMemory<'_> {
    fn read_g1_unit(&mut self, address: u32, out: &mut [u8; UNIT_BYTES]) -> Result<(), G1Fault> {
        match decode(address, &self.profile) {
            Target::MainRam(at) => {
                *out = load_slice(self.mem.main_ram.bytes(), at, 0);
                Ok(())
            }
            Target::Texture64(at) => {
                *out = vram::read_with(self.mem.vram.bytes(), Path::Wide, at, self.profile.vram);
                Ok(())
            }
            Target::Texture32(at) => {
                *out = vram::read_with(self.mem.vram.bytes(), Path::Narrow, at, self.profile.vram);
                Ok(())
            }
            Target::SoundRam(at) => {
                for (i, slot) in out.iter_mut().enumerate() {
                    let off = at.wrapping_add(u32::try_from(i).unwrap_or(0));
                    *slot = self.sound.read_memory_byte(
                        off,
                        self.profile.wave_ram,
                        self.mem.wave_ram.bytes(),
                    );
                }
                Ok(())
            }
            _ => Err(G1Fault::IllegalAddress),
        }
    }

    fn write_g1_unit(&mut self, address: u32, data: &[u8; UNIT_BYTES]) -> Result<(), G1Fault> {
        match decode(address, &self.profile) {
            Target::MainRam(at) => {
                self.mem.store_main(at, data);
                Ok(())
            }
            Target::Texture64(at) => {
                vram::write_with(&mut self.mem.vram, Path::Wide, at, data, self.profile.vram);
                Ok(())
            }
            Target::Texture32(at) => {
                vram::write_with(
                    &mut self.mem.vram,
                    Path::Narrow,
                    at,
                    data,
                    self.profile.vram,
                );
                Ok(())
            }
            Target::SoundRam(at) => {
                for (i, &byte) in data.iter().enumerate() {
                    let off = at.wrapping_add(u32::try_from(i).unwrap_or(0));
                    self.sound.write_memory_byte(
                        off,
                        byte,
                        self.profile.wave_ram,
                        &mut self.mem.wave_ram,
                    );
                }
                Ok(())
            }
            Target::AicaRegisters(at) => {
                for (i, chunk) in data.chunks_exact(WORD).enumerate() {
                    let off = at.wrapping_add(u32::try_from(i * WORD).unwrap_or(0)) & !3;
                    let word = u16::from_le_bytes([chunk[0], chunk[1]]);
                    self.sound.write_register(
                        off,
                        word,
                        self.profile.wave_ram,
                        &mut self.mem.wave_ram,
                    );
                }
                Ok(())
            }
            _ => Err(G1Fault::IllegalAddress),
        }
    }
}

struct MapleMainMemory<'a> {
    profile: BoardProfile,
    mem: &'a mut BoardMemory,
}

impl MapleMemory for MapleMainMemory<'_> {
    fn read_word(&mut self, address: u32) -> u32 {
        if let Target::MainRam(at) = decode(address, &self.profile) {
            u32::from_le_bytes(load_slice(self.mem.main_ram.bytes(), at, 0))
        } else {
            0
        }
    }

    fn write_word(&mut self, address: u32, value: u32) {
        if let Target::MainRam(at) = decode(address, &self.profile) {
            self.mem.store_main(at, &value.to_le_bytes());
        }
    }
}

struct VecPut(Vec<u8>);

impl Put for VecPut {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

struct SliceGet<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Get for SliceGet<'_> {
    fn get<const N: usize>(&mut self) -> Result<[u8; N], StateError> {
        let end = self.pos.checked_add(N).ok_or(StateError::Truncated)?;
        let slice = self.bytes.get(self.pos..end).ok_or(StateError::Truncated)?;
        let mut out = [0u8; N];
        out.copy_from_slice(slice);
        self.pos = end;
        Ok(out)
    }
}

fn each_byte<const N: usize>(base: u32, mut read: impl FnMut(u32) -> u8) -> [u8; N] {
    let mut data = [0u8; N];
    for (at, byte) in (base..).zip(&mut data) {
        *byte = read(at);
    }
    data
}

fn load_slice<const N: usize>(memory: &[u8], at: u32, missing: u8) -> [u8; N] {
    let mut data = [missing; N];
    let start = at as usize;
    if let Some(found) = start.checked_add(N).and_then(|end| memory.get(start..end)) {
        data.copy_from_slice(found);
    }
    data
}

/// Up to one word of the boot window, whatever the state of the bus and of a
/// flash there.
fn boot_content<E: BoardEndpoints, const N: usize>(at: u32, endpoints: &E) -> [u8; N] {
    low_bytes(endpoints.peek_boot(at, u8::try_from(N).unwrap_or(4)))
}

fn low_bytes<const N: usize>(value: u32) -> [u8; N] {
    let src = value.to_le_bytes();
    let mut out = [0u8; N];
    for (dst, &byte) in out.iter_mut().zip(&src) {
        *dst = byte;
    }
    out
}

fn from_low_bytes(data: &[u8]) -> u32 {
    let mut bytes = [0u8; 4];
    for (dst, &byte) in bytes.iter_mut().zip(data) {
        *dst = byte;
    }
    u32::from_le_bytes(bytes)
}

fn burst_words(data: &[u8; BURST]) -> [u32; BURST / WORD] {
    let mut words = [0u32; BURST / WORD];
    for (word, bytes) in words.iter_mut().zip(data.chunks_exact(WORD)) {
        *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
    words
}

/// Convenience helper for allocating a zeroed VRAM render destination sized
/// for `profile.vram`.
#[must_use]
pub fn alloc_vram_buffer(profile: BoardProfile) -> Vec<u8> {
    vec![0u8; profile.vram.bytes_usize()]
}
