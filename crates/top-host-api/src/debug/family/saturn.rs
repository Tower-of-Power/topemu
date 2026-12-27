// SPDX-License-Identifier: MPL-2.0
//! Passive Sega Saturn processor and memory-region inspection at a published cut (DBG-01).
//!
//! # Overview
//!
//! All snapshot views and peeks are pure reads at the session's current cut:
//! they never advance clocks, touch cache LRU state, clear `PPAF` overflow/end
//! flags, advance the SCU DSP data port address, latch VDP2 counters, clear
//! `TVSTAT` latch flags, or acknowledge CD block responses.
//!
//! # Behaviour and quirks
//!
//! 1. Logical SH7604 address spaces reflect each processor's private cache,
//!    associative-purge readback, cache address/data arrays, and passive
//!    on-chip `CCR`/`SCI` registers (`FFFF_FE92`, `FFFF_FE00..=FFFF_FE05`).
//!    Other on-chip peripheral registers read as zero passively until
//!    side-effect-free on-chip peek support is added.
//! 2. Physical memory spaces start at offset zero and remain readable directly
//!    without mirroring or odd-byte interleaving (internal backup RAM is
//!    exposed as 32 KiB compact cells; VDP1 draw and display frame buffers are
//!    exposed separately).
//! 3. While the slave SH7604 or 68EC000 is held in reset (or the 68EC000 is
//!    still fetching its reset vectors), [`SaturnM68kView::pc`] is `None` and
//!    [`Probe::location`] returns [`DebugError::Unavailable`].
//!
//! # Known unknowns
//!
//! Open-bus reads, write-only register readback, and mirror extents follow the
//! board model (`U-4801`, `U-4844`).
//!
//! # References
//!
//! 1. `docs/research/saturn/plan.md`: D17 and DBG-01.
//! 2. `crates/top-saturn/src/map.rs`: 27-bit physical address decode.
//! 3. Hitachi, *SH7604 Hardware Manual*, ADE-602-085C Rev. 4.0, §§2.2.2, 8.3.1.
//! 4. Motorola, *M68000 Family Programmer's Reference Manual*, §1.1.3.

use crate::{AddressSpace, BeamPosition, DebugError, Probe, SourceId, Time};

/// Master Hitachi SH7604 processor.
pub const SATURN_SH2_MASTER: SourceId = SourceId(0x5341_0000);
/// Slave Hitachi SH7604 processor.
pub const SATURN_SH2_SLAVE: SourceId = SourceId(0x5341_0001);
/// Motorola MC68EC000 sound processor.
pub const SATURN_M68K: SourceId = SourceId(0x5341_0002);

/// Logical 32-bit address space of the master SH7604.
pub const SATURN_SH2_MASTER_BUS: AddressSpace = AddressSpace(0x5341_0000);
/// Logical 32-bit address space of the slave SH7604.
pub const SATURN_SH2_SLAVE_BUS: AddressSpace = AddressSpace(0x5341_0001);
/// Logical 24-bit address space of the 68EC000 sound processor.
pub const SATURN_M68K_BUS: AddressSpace = AddressSpace(0x5341_0002);
/// Physical 512 KiB boot ROM, offset zero.
pub const SATURN_BOOT_ROM: AddressSpace = AddressSpace(0x5341_0003);
/// Physical 1 MiB work RAM low (`0020_0000..=002F_FFFF`), offset zero.
pub const SATURN_WORK_RAM_LOW: AddressSpace = AddressSpace(0x5341_0004);
/// Physical 1 MiB work RAM high SDRAM (`0600_0000..=060F_FFFF`), offset zero.
pub const SATURN_WORK_RAM_HIGH: AddressSpace = AddressSpace(0x5341_0005);
/// Physical 32 KiB internal battery-backed SRAM (compact cells without odd-lane interleaving).
pub const SATURN_BACKUP_RAM: AddressSpace = AddressSpace(0x5341_0006);
/// Physical 512 KiB SCSP sound RAM, offset zero.
pub const SATURN_SOUND_RAM: AddressSpace = AddressSpace(0x5341_0007);
/// Physical 512 KiB VDP1 VRAM, offset zero.
pub const SATURN_VDP1_VRAM: AddressSpace = AddressSpace(0x5341_0008);
/// Physical 256 KiB VDP1 active draw frame buffer (the half mapped at `05C8_0000`).
pub const SATURN_VDP1_DRAW_FB: AddressSpace = AddressSpace(0x5341_0009);
/// Physical 256 KiB VDP1 active display frame buffer (read by VDP2).
pub const SATURN_VDP1_DISPLAY_FB: AddressSpace = AddressSpace(0x5341_000A);
/// Physical 512 KiB VDP2 VRAM, offset zero.
pub const SATURN_VDP2_VRAM: AddressSpace = AddressSpace(0x5341_000B);
/// Physical 4 KiB VDP2 colour RAM, offset zero.
pub const SATURN_VDP2_CRAM: AddressSpace = AddressSpace(0x5341_000C);
/// Physical 4 KiB on-chip cache data array of the master SH7604 (`C000_0000`).
pub const SATURN_MASTER_CACHE_RAM: AddressSpace = AddressSpace(0x5341_000D);
/// Physical 4 KiB on-chip cache data array of the slave SH7604 (`C000_0000`).
pub const SATURN_SLAVE_CACHE_RAM: AddressSpace = AddressSpace(0x5341_000E);

/// Which of the two SH7604 processors a view describes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaturnSh2Role {
    Master,
    Slave,
}

/// Active horizontal dot-clock mode selected by the SMPC PLL.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SaturnClockMode {
    Dots320,
    Dots352,
}

/// Passive snapshot of one Hitachi SH7604 processor at the session's current cut.
#[allow(clippy::struct_excessive_bools, reason = "independent hardware pins")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaturnSh2View {
    pub role: SaturnSh2Role,
    pub r: [u32; 16],
    pub pc: u32,
    pub sr: u32,
    pub pr: u32,
    pub gbr: u32,
    pub vbr: u32,
    pub mach: u32,
    pub macl: u32,
    /// On-chip cache control register (`FFFF_FE92h`).
    pub ccr: u8,
    /// Instructions retired since power-on (preserved across savestate loads).
    pub retired: u64,
    /// Processor local clock converted to the Saturn board tick grid.
    pub local_tick: u64,
    /// True while the board holds `/RES` asserted (slave is held at power-on until `SSHON`).
    pub reset_held: bool,
    /// True when the processor entered a halt that only reset can release.
    pub halted: bool,
    /// Active-low interrupt level pins `IRL3..IRL0` (`15` = idle, `0` = level 15).
    pub irl: u8,
    /// Live level of the active-low `/NMI` pin (`true` = high/idle; always `true` on slave).
    pub nmi_high: bool,
    /// External address of an in-flight CPU bus retry waiting for arbitration, if any.
    pub waiting_address: Option<u32>,
    /// External address of an in-flight on-chip DMAC bus retry waiting for arbitration, if any.
    pub dma_waiting_address: Option<u32>,
}

impl SaturnSh2View {
    /// `SR.T` (bit 0).
    #[must_use]
    pub const fn flag_t(&self) -> bool {
        self.sr & 1 != 0
    }

    /// `SR.S` (bit 1).
    #[must_use]
    pub const fn flag_s(&self) -> bool {
        self.sr & (1 << 1) != 0
    }

    /// `SR.I3..I0` interrupt mask level (`0..=15`, bits 7..4).
    #[must_use]
    pub const fn interrupt_mask(&self) -> u8 {
        self.sr.to_be_bytes()[3] >> 4
    }

    /// `SR.Q` (bit 8).
    #[must_use]
    pub const fn flag_q(&self) -> bool {
        self.sr & (1 << 8) != 0
    }

    /// `SR.M` (bit 9).
    #[must_use]
    pub const fn flag_m(&self) -> bool {
        self.sr & (1 << 9) != 0
    }

    /// Requested interrupt level decoded from active-low `IRL3..IRL0` (`0..=15`).
    #[must_use]
    pub const fn interrupt_level(&self) -> u8 {
        15_u8.saturating_sub(self.irl & 0xF)
    }

    /// `CCR.CE` (bit 0): cache enabled.
    #[must_use]
    pub const fn cache_enabled(&self) -> bool {
        self.ccr & 1 != 0
    }

    /// `CCR.ID` (bit 1): instruction replacement disabled.
    #[must_use]
    pub const fn instruction_replace_disabled(&self) -> bool {
        self.ccr & (1 << 1) != 0
    }

    /// `CCR.OD` (bit 2): operand replacement disabled.
    #[must_use]
    pub const fn operand_replace_disabled(&self) -> bool {
        self.ccr & (1 << 2) != 0
    }

    /// `CCR.TW` (bit 3): two-way cache mode (ways 0–1 usable as 2 KiB RAM).
    #[must_use]
    pub const fn two_way_mode(&self) -> bool {
        self.ccr & (1 << 3) != 0
    }
}

/// Passive snapshot of the Motorola MC68EC000 sound processor at the session's current cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaturnM68kView {
    pub d: [u32; 8],
    pub a: [u32; 7],
    pub usp: u32,
    pub ssp: u32,
    pub sr: u16,
    /// Address unit / prefetch cursor (typically `PC + 4` at an instruction boundary).
    pub au: u32,
    /// Instruction register (decoded opcode word).
    pub ird: u16,
    /// Prefetched next instruction word.
    pub irc: u16,
    /// Executing 24-bit instruction address, or `None` while held in reset.
    pub pc: Option<u32>,
    /// Sound CPU clock position in Saturn board ticks.
    pub local_tick: u64,
    /// True while the SMPC holds the sound CPU in reset (`SNDOFF` / power-on).
    pub reset_held: bool,
    /// True if the sound CPU accessed the unmapped `20_0000..=FF_FFFF` silence window.
    pub hung: bool,
    /// Received SCSP interrupt level (`0..=7`).
    pub ipl: u8,
}

impl SaturnM68kView {
    /// `SR.S` (bit 13): supervisor mode active.
    #[must_use]
    pub const fn supervisor(&self) -> bool {
        self.sr & 0x2000 != 0
    }

    /// Live `A7` selected by `SR.S`.
    #[must_use]
    pub const fn active_sp(&self) -> u32 {
        if self.supervisor() {
            self.ssp
        } else {
            self.usp
        }
    }

    /// `SR.I2..I0` interrupt mask (`0..=7`, bits 10..8).
    #[must_use]
    pub const fn interrupt_mask(&self) -> u8 {
        self.sr.to_be_bytes()[0] & 7
    }
}

/// Metadata describing one physical memory region exposed by the Saturn debugger.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaturnMemoryRegion {
    pub space: AddressSpace,
    pub name: &'static str,
    /// Start of the 27-bit SH-2 physical bus window, or `None` for off-bus storage.
    pub bus_start: Option<u32>,
    /// Inclusive end of the 27-bit SH-2 physical bus window (including mirror extent).
    pub bus_end: Option<u32>,
    /// Backing storage size in bytes.
    pub size: u64,
    /// Whether the memory is writable by guest processors on hardware.
    pub writable: bool,
    /// Native bus data width in bits (8, 16, or 32).
    pub bus_width_bits: u8,
}

/// Passive snapshot of the Saturn shared bus, clock generator and subsystem status.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaturnBusView {
    pub clock_mode: SaturnClockMode,
    /// Board ticks per system clock period in the active dot-clock mode.
    pub ticks_per_system_clock: u64,
    /// System clock count that the board devices have reached.
    pub system_clock: u64,
    /// System clock at which the shared CPU bus becomes free.
    pub bus_free_clock: u64,
    /// System clock at which the SCU A/B-bus bridge becomes free.
    pub scu_free_clock: u64,
    /// True while any SCU DMA level is active.
    pub scu_dma_active: bool,
    /// True when the active SCU DMA level requires the CPU bus.
    pub scu_dma_on_cpu_bus: bool,
    /// True while the CD block is out of SMPC reset.
    pub cd_on: bool,
    /// Last 32-bit value driven on the CPU bus (open-bus latch).
    pub last_bus_data: u32,
}

/// Complete passive processor and bus snapshot at one published Saturn cut (DBG-01).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaturnView {
    /// Published session cut.
    pub at: Time,
    pub ticks_per_second: u64,
    pub master: SaturnSh2View,
    pub slave: SaturnSh2View,
    pub sound_cpu: SaturnM68kView,
    pub bus: SaturnBusView,
    pub beam: BeamPosition,
}

/// Family-owned debugger extension for the Sega Saturn.
pub trait SaturnProbeExt: Probe {
    /// Passive snapshot of all three Saturn processors, bus state and raster beam.
    fn saturn_view(&self) -> SaturnView;

    /// Passive snapshot of the master or slave SH7604 processor.
    fn saturn_sh2(&self, role: SaturnSh2Role) -> SaturnSh2View;

    /// Passive snapshot of the 68EC000 sound processor.
    fn saturn_m68k(&self) -> SaturnM68kView;

    /// Static catalogue of physical Saturn memory regions exposed through [`Probe::peek`].
    fn saturn_memory_regions(&self) -> &'static [SaturnMemoryRegion];
}

/// Family-owned debugger commands for the Sega Saturn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SaturnCommand {}

impl SaturnCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// # Errors
    /// No mutating commands are defined in DBG-01.
    pub fn apply(self, _: &mut dyn SaturnProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
