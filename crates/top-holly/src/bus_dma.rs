// SPDX-License-Identifier: MPL-2.0
//! # DMA of the G1, G2 and graphics interfaces
//!
//! **Used in:** Sega Dreamcast (HKT-3000), Sega NAOMI / NAOMI 2, and Sammy
//! Atomiswave. (Dreamcast: official \[1]; arcade G1 and wider reachability:
//! single-source \[2]\[3])
//!
//! ## Overview
//!
//! Holly has six DMA channels that move data between memory and a device
//! without the processor: one for the G1 interface (Dreamcast GD-ROM drive,
//! Atomiswave ROM board, NAOMI cartridge or DIMM), four for the sound chip
//! and the expansion devices (G2), and one for the registers and the memory
//! of the graphics core. All have the same channel registers. [`BusDma`]
//! holds them and says which 32 bytes to move next; the owner moves them and
//! keeps the time.
//!
//! Companion types separate board-specific G1 concerns from Dreamcast's
//! [`BusDma`] saved-state layout:
//!
//! - [`G1Timing`] latches the G1 bus cycle-timing, system-mode, and
//!   `G1IORDY` control registers (`005F_7480..=005F_74B4`).
//! - [`G1Endpoint`] and [`G1Memory`] let a board separate side-effect-free
//!   readiness inspection ([`BusDma::g1_readiness`]), transfer deadline
//!   scheduling, and atomic post-commit advancement ([`BusDma::g1_step`]).
//! - [`Reachability`] parameterises allowed device and non-main memory ranges
//!   between Dreamcast (2 MiB wave RAM / 8 MiB VRAM) and NAOMI (8 MiB wave
//!   RAM / 16 MiB VRAM).
//!
//! ## Register map
//!
//! Offsets from [`BASE`]. The G1 channel is at `000`, the G2 channels at
//! `400`, `420`, `440` and `460` (sound chip, external 1, external 2,
//! development port), and the graphics channel at `800`.
//!
//! | Offset in a channel | Name in the sound channel | Function |
//! |---|---|---|
//! | `00` | `SB_ADSTAG` | device address; the G1 channel has none |
//! | `04` | `SB_ADSTAR` | memory address |
//! | `08` | `SB_ADLEN` | bytes, 0 is the maximum (quirk 10); G2 bit 31: disable at the end |
//! | `0C` | `SB_ADDIR` | 0: memory to device, 1: device to memory |
//! | `10` | `SB_ADTSEL` | start by an interrupt: G2 bit 1, graphics bit 0. G2 bit 0: the request line gates the transfer, G2 bit 2: suspend works |
//! | `14` | `SB_ADEN` | enable; 0 stops a transfer |
//! | `18` | `SB_ADST` | start, busy |
//! | `1C` | `SB_ADSUSP` | G2 only. Bit 0: suspend. Reads: bit 4 stopped, bit 5 device requests |
//!
//! | Offset | Name | Function |
//! |---|---|---|
//! | `080`, `084` | `SB_G1RRC`, `SB_G1RWC` | G1 system ROM read/write cycle control, write only (low 16 bits) |
//! | `088`, `08C` | `SB_G1FRC`, `SB_G1FWC` | G1 flash ROM read/write cycle control, write only (low 16 bits) |
//! | `090`, `094` | `SB_G1CRC`, `SB_G1CWC` | G1 device PIO read/write cycle control, write only (low 16 bits) |
//! | `0A0`, `0A4` | `SB_G1GDRC`, `SB_G1GDWC` | G1 DMA read/write cycle control, write only (low 16 bits) |
//! | `0B0` | `SB_G1SYSM` | G1 system mode strap register, read only |
//! | `0B4` | `SB_G1CRDYC` | `G1IORDY` ready-signal control, write only |
//! | `0B8`, `4BC`, `880` | `SB_GDAPRO`, `SB_G2APRO`, `SB_PDAPRO` | allowed main memory, first and last MiB; the high half is a key |
//! | `0F4`, `0F8` | `SB_GDSTARD`, `SB_GDLEND` | memory address now, bytes moved |
//! | `480` | `SB_G2ID` | version of the G2 block, read only |
//! | `490`, `494` | `SB_G2DSTO`, `SB_G2TRTO` | time-outs of the G2 bus |
//! | `498`, `49C` | `SB_G2MDMTO`, `SB_G2MDMW` | time-out and wait of the modem |
//! | `4C0`, `4C4`, `4C8` | `SB_ADSTAGD`, `SB_ADSTARD`, `SB_ADLEND` | device address, memory address and bytes left; every `10` for the next channel |
//! | `8F0`, `8F4`, `8F8` | `SB_PDSTAPD`, `SB_PDSTARD`, `SB_PDLEND` | the same for the graphics channel |
//!
//! `SB_PDTNRM`, `SB_PDTEXT`, `SB_G2DTNRM` and `SB_G2DTEXT` of the system block
//! choose the interrupts that start a transfer; see [`BusDma::read_select`].
//! (all official \[1] §8.4.1.3 to §8.4.1.5, confidence high; the names of the
//! last three graphics registers are from memory, confidence medium; arcade
//! G1 cycle-register usage single-source \[2]\[3])
//!
//! ## Behaviour and quirks
//!
//! 1. **When the settings count.** The G2 channels take them while the channel
//!    is disabled. The other two take them at the start. (official \[1]
//!    §2.6.3, §2.6.6 and §2.6.9, confidence high)
//! 2. **Addresses.** An address outside the documented areas, or main memory
//!    outside the allowed range, raises the "illegal address" error and
//!    nothing starts. G2 checks when the channel is enabled and at the start,
//!    the other two when the address is written and at the start. (official
//!    \[1] §2.6.3 and §4.2, confidence high)
//! 3. **Overrun.** A transfer that leaves the allowed main memory stops with
//!    the "overrun" error. (official \[1], confidence high)
//! 4. **After an error** the G1 and graphics channels are disabled.
//!    (official \[1] §2.6.3 for G1, confidence high; inferred for the
//!    graphics channel)
//! 5. **Protection** changes only with the right key, and allows nothing after
//!    a reset. It covers addresses `0C000000` to `0FFFFFFF`. (official \[1],
//!    confidence high)
//! 6. **Request line.** With G2 trigger bit 0 set, a transfer waits while the
//!    device does not request. The line starts as requesting. (official \[1]
//!    for the bit, confidence high; the idle level is inferred, U-5244)
//! 7. **Suspend** pauses a transfer, which goes on when the bit is cleared.
//!    (provisional, U-5244)
//! 8. **G1 endpoint readiness and post-commit advancement.** Probing an
//!    endpoint via [`BusDma::g1_readiness`] (`&self`) never mutates guest
//!    memory, endpoint cursors, or channel counters. A stalled endpoint
//!    returns [`G1Readiness::Pending`] with an optional retry deadline, a
//!    fault stops the channel before any memory write or source advance, and
//!    [`G1Endpoint::commit_unit`] runs exactly once after memory commit
//!    succeeds. (Dreamcast §4.1 zero-padded final unit: official \[1]; arcade
//!    stalled-endpoint/cancellation boundary: single-source \[2]\[3],
//!    U-5842, U-5843, U-5910)
//! 9. **G1 cycle registers.** `SB_G1RRC` through `SB_G1GDWC` and `SB_G1CRDYC`
//!    are write-only and latch in [`G1Timing`] without altering [`BusDma`]'s
//!    saved-state layout. Exact hardware wait-cycle curves remain unmeasured
//!    (U-5244, U-5843, U-5910).
//! 10. **Lengths that are not a multiple of 32.** `SB_GDLEN` counts single
//!     bytes: bits 24 to 0 are the length and read back as written. Memory
//!     still takes whole units, so a length of 1 to 32 moves one unit, 33
//!     moves two, and `01FFFFFF` as many as 0. The G2 and graphics lengths
//!     count in units, and their bits 4 to 0 are reserved. (official \[1]
//!     §8.4.1.3 to §8.4.1.5, confidence high; \[2]\[3] agree for the arcade
//!     boards, \[4] drops the tail of a disc transfer and logs the length as
//!     invalid)
//!
//!     What the last unit holds past the length depends on the device. For
//!     the GD-ROM drive it is zeros, and the drive keeps its bytes. (official
//!     \[1] §2.6.3 and §4.1.1.2, confidence high) [`BusDma::unit_length`]
//!     tells the owner where the length ends. An arcade board sends its next
//!     bytes. (\[2]\[3]; the manual does not cover those boards, U-5842)
//!
//! ## Known unknowns
//!
//! - U-5244: the time of a transfer and the points marked above.
//! - U-5842: what a NAOMI board sends past an uneven length, and count
//!   disagreement between cartridge and Holly lengths.
//! - U-5843: NAOMI G1 arbitration edges and cycle-register timing.
//! - U-5910: Atomiswave G1 transfer visibility, cancellation and cycle
//!   controls.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*, 2
//!    September 1999: §2.6 (DMA procedures), §4.1 (G1 bus), §4.2 (G2 bus),
//!    §8.4.1.3 to §8.4.1.5 (registers).
//! 2. MAME contributors, `src/mame/sega/naomig1.cpp:7–27,48–64,117–241` and
//!    `src/mame/sega/naomibd.cpp:7–58,105–131` at commits
//!    `163c0f30944484b8689670514e2d4e06ffbf1f40` and
//!    `7713cf7196a5f412c206117ce2c0d01320e5379f` (single-source).
//! 3. Flycast contributors, `core/hw/naomi/naomi.cpp:118–205` at commit
//!    `6c97987589022eb883dcdc02c02ed69f1c44d247` (single-source).
//! 4. Flycast contributors, `core/hw/gdrom/gdromv3.cpp:1299–1310` at commit
//!    `fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc` (single-source).

use top_state::Pod;

use crate::sb::{self, Interrupts, error, normal};

/// Physical address of the first register.
pub const BASE: u32 = 0x005F_7400;
/// Bytes that one step moves.
pub const UNIT: u32 = 32;
/// [`UNIT`] as a `usize`, for fixed-size burst buffers.
pub const UNIT_BYTES: usize = 32;
const UNIT_U8: u8 = 32;

/// G1 channel register offsets from [`BASE`].
pub const SB_GDSTAR: u32 = 0x004;
pub const SB_GDLEN: u32 = 0x008;
pub const SB_GDDIR: u32 = 0x00C;
pub const SB_GDEN: u32 = 0x014;
pub const SB_GDST: u32 = 0x018;
/// System boot ROM read cycle timing (write only, low 16 bits).
pub const SB_G1RRC: u32 = 0x080;
/// System boot ROM write cycle timing (write only, low 16 bits).
pub const SB_G1RWC: u32 = 0x084;
/// Flash ROM read cycle timing (write only, low 16 bits).
pub const SB_G1FRC: u32 = 0x088;
/// Flash ROM write cycle timing (write only, low 16 bits).
pub const SB_G1FWC: u32 = 0x08C;
/// G1 device PIO read cycle timing (write only, low 16 bits).
pub const SB_G1CRC: u32 = 0x090;
/// G1 device PIO write cycle timing (write only, low 16 bits).
pub const SB_G1CWC: u32 = 0x094;
/// G1 DMA read cycle timing (write only, low 16 bits).
pub const SB_G1GDRC: u32 = 0x0A0;
/// G1 DMA write cycle timing (write only, low 16 bits).
pub const SB_G1GDWC: u32 = 0x0A4;
/// G1 system mode strap register (read only).
pub const SB_G1SYSM: u32 = 0x0B0;
/// `G1IORDY` ready-signal control (write only).
pub const SB_G1CRDYC: u32 = 0x0B4;
/// G1 DMA main-memory address protection (write only, key [`GDAPRO_KEY`]).
pub const SB_GDAPRO: u32 = 0x0B8;
/// G1 DMA current memory address (read only).
pub const SB_GDSTARD: u32 = 0x0F4;
/// G1 DMA bytes transferred (read only).
pub const SB_GDLEND: u32 = 0x0F8;
/// G2 DMA main-memory address protection (write only, key [`G2APRO_KEY`]).
pub const SB_G2APRO: u32 = 0x4BC;
/// Graphics DMA main-memory address protection (write only, key [`PDAPRO_KEY`]).
pub const SB_PDAPRO: u32 = 0x880;

/// High-half write key for `SB_GDAPRO`.
pub const GDAPRO_KEY: u16 = 0x8843;
/// High-half write key for `SB_G2APRO`.
pub const G2APRO_KEY: u16 = 0x4659;
/// High-half write key for `SB_PDAPRO`.
pub const PDAPRO_KEY: u16 = 0x6702;

/// The version of the G2 block in a retail console. (official \[1])
const G2_VERSION: u32 = 0x12;
/// Channels.
const CHANNELS: usize = 6;
/// Protection that allows nothing.
const CLOSED: u32 = 0x7F00;
/// The two addresses of a protection register.
const PROTECTION_MASK: u32 = 0x7F7F;
/// G2 length bit: the channel is disabled at the end.
const DISABLE_AT_END: u32 = 1 << 31;
/// G2 trigger bits.
const BY_REQUEST: u32 = 1;
const BY_INTERRUPT: u32 = 1 << 1;
const CAN_SUSPEND: u32 = 1 << 2;

/// Registers of a channel, as offsets in its block.
const DEVICE: u32 = 0x00;
const MEMORY: u32 = 0x04;
const LENGTH: u32 = 0x08;
const DIRECTION: u32 = 0x0C;
const TRIGGER: u32 = 0x10;
const ENABLE: u32 = 0x14;
const START: u32 = 0x18;
const SUSPEND: u32 = 0x1C;

/// Inclusive physical address intervals `(first, last)`.
pub type Areas = &'static [(u32, u32)];

/// Physical address areas reachable by the bus DMA channels for a board's
/// memory population.
///
/// [`Reachability::DREAMCAST`] preserves the console's 2 MiB sound RAM and
/// 8 MiB graphics windows. [`Reachability::NAOMI`] widens those windows to
/// NAOMI's 8 MiB wave RAM and 16 MiB texture memory banks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Reachability {
    /// Device areas reachable by [`Channel::Sound`].
    pub sound_devices: Areas,
    /// Device areas reachable by [`Channel::Graphics`].
    pub graphics_devices: Areas,
    /// Device areas reachable by [`Channel::External1`], [`Channel::External2`]
    /// and [`Channel::Debug`].
    pub g2_external_devices: Areas,
    /// Non-main memory areas reachable by [`Channel::Drive`] (G1).
    pub drive_memories: Areas,
    /// Non-main memory areas reachable by the G2 channels.
    pub g2_memories: Areas,
}

impl Reachability {
    /// Retail Sega Dreamcast (and Atomiswave 16/8/2 MiB) DMA reachability.
    pub const DREAMCAST: Self = Self {
        sound_devices: &[
            (0x0070_0000, 0x0070_7FFF),
            (0x0080_0000, 0x009F_FFFF),
            (0x0270_0000, 0x02FF_FFFF),
        ],
        graphics_devices: &[
            (0x005F_8000, 0x005F_9FFF),
            (0x025F_8000, 0x025F_9FFF),
            (0x0400_0000, 0x047F_FFFF),
            (0x0500_0000, 0x057F_FFFF),
            (0x0600_0000, 0x067F_FFFF),
            (0x0700_0000, 0x077F_FFFF),
        ],
        g2_external_devices: &[
            (0x0100_0000, 0x01FF_FFFF),
            (0x0300_0000, 0x03FF_FFFF),
            (0x1400_0000, 0x17FF_FFFF),
        ],
        drive_memories: &[
            (0x0070_0000, 0x0070_7FFF),
            (0x0080_0000, 0x009F_FFFF),
            (0x0100_0000, 0x01FF_FFFF),
            (0x0270_0000, 0x03FF_FFFF),
            (0x0400_0000, 0x047F_FFFF),
            (0x0500_0000, 0x057F_FFFF),
            (0x0600_0000, 0x067F_FFFF),
            (0x0700_0000, 0x077F_FFFF),
            (0x1400_0000, 0x17FF_FFFF),
        ],
        g2_memories: &[(0x0400_0000, 0x05FF_FFFF)],
    };

    /// Sega NAOMI / NAOMI 2 (32/16/8 MiB) DMA reachability.
    pub const NAOMI: Self = Self {
        sound_devices: &[
            (0x0070_0000, 0x0070_7FFF),
            (0x0080_0000, 0x00FF_FFFF),
            (0x0270_0000, 0x02FF_FFFF),
        ],
        graphics_devices: &[
            (0x005F_8000, 0x005F_9FFF),
            (0x025F_8000, 0x025F_9FFF),
            (0x0400_0000, 0x04FF_FFFF),
            (0x0500_0000, 0x05FF_FFFF),
            (0x0600_0000, 0x06FF_FFFF),
            (0x0700_0000, 0x07FF_FFFF),
        ],
        g2_external_devices: &[
            (0x0100_0000, 0x01FF_FFFF),
            (0x0300_0000, 0x03FF_FFFF),
            (0x1400_0000, 0x17FF_FFFF),
        ],
        drive_memories: &[
            (0x0070_0000, 0x0070_7FFF),
            (0x0080_0000, 0x00FF_FFFF),
            (0x0100_0000, 0x01FF_FFFF),
            (0x0270_0000, 0x03FF_FFFF),
            (0x0400_0000, 0x04FF_FFFF),
            (0x0500_0000, 0x05FF_FFFF),
            (0x0600_0000, 0x06FF_FFFF),
            (0x0700_0000, 0x07FF_FFFF),
            (0x1400_0000, 0x17FF_FFFF),
        ],
        g2_memories: &[(0x0400_0000, 0x07FF_FFFF)],
    };

    /// Device areas reachable by `channel`.
    #[must_use]
    pub const fn devices(&self, channel: Channel) -> Areas {
        match channel {
            Channel::Drive => &[(0, u32::MAX)],
            Channel::Sound => self.sound_devices,
            Channel::Graphics => self.graphics_devices,
            Channel::External1 | Channel::External2 | Channel::Debug => self.g2_external_devices,
        }
    }

    /// Non-main memory areas reachable by `channel`.
    #[must_use]
    pub const fn memories(&self, channel: Channel) -> Areas {
        match channel {
            Channel::Graphics => &[],
            Channel::Drive => self.drive_memories,
            Channel::Sound | Channel::External1 | Channel::External2 | Channel::Debug => {
                self.g2_memories
            }
        }
    }
}

/// Decoded main-memory protection interval from `SB_GDAPRO`, `SB_G2APRO` or
/// `SB_PDAPRO`.
///
/// Bits `14:8` give the first allowed MiB and bits `6:0` the last inclusive
/// MiB, counted from `0800_0000` (so SH-4 main memory `0C00_0000..=0FFF_FFFF`
/// maps to MiB indices `0x40..=0x7F`). When `first > last` (such as the reset
/// value `0x7F00`), no main-memory address is allowed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProtectionRange {
    raw: u32,
}

impl ProtectionRange {
    /// Protection state after reset: allows no main memory.
    pub const CLOSED: Self = Self { raw: CLOSED };

    /// Constructs a range from the low 15 bits of a protection register.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self {
            raw: raw & PROTECTION_MASK,
        }
    }

    /// Encodes a register write value with its upper-half `key` and inclusive
    /// MiB bounds (`0..=0x7F`).
    #[must_use]
    pub const fn encode(key: u16, first_mib: u8, last_mib: u8) -> u32 {
        let [key_lo, key_hi] = key.to_le_bytes();
        u32::from_le_bytes([last_mib & 0x7F, first_mib & 0x7F, key_lo, key_hi])
    }

    /// Stored low 15 bits (`first_mib << 8 | last_mib`).
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.raw
    }

    /// First permitted MiB index (`0..=0x7F`, counted from `0800_0000`).
    #[must_use]
    pub const fn first_mib(self) -> u8 {
        self.raw.to_le_bytes()[1] & 0x7F
    }

    /// Last inclusive permitted MiB index (`0..=0x7F`, counted from `0800_0000`).
    #[must_use]
    pub const fn last_mib(self) -> u8 {
        self.raw.to_le_bytes()[0] & 0x7F
    }

    /// True when the interval permits no main-memory addresses.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.first_mib() > self.last_mib()
    }

    /// True when `address` lies inside SH-4 main memory (`0C00_0000..=0FFF_FFFF`)
    /// and within this protection interval.
    #[must_use]
    pub const fn contains_main(self, address: u32) -> bool {
        if !is_main(address) {
            return false;
        }
        let mib = ((address >> 20) & 0x7F).to_le_bytes()[0];
        let first = self.first_mib();
        let last = self.last_mib();
        first <= mib && mib <= last
    }

    /// True when the entire non-empty byte span `address..address + len` lies
    /// inside SH-4 main memory and within this protection interval.
    #[must_use]
    pub const fn contains_main_span(self, address: u32, len: u32) -> bool {
        if len == 0 {
            return false;
        }
        let Some(end) = address.checked_add(len - 1) else {
            return false;
        };
        self.contains_main(address) && self.contains_main(end)
    }

    /// True when the 32-byte DMA unit at `address` lies inside SH-4 main
    /// memory and within this protection interval.
    #[must_use]
    pub const fn contains_main_unit(self, address: u32) -> bool {
        self.contains_main_span(address, UNIT)
    }
}

/// G1 bus target controlled by a pair of read/write cycle-timing registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum G1Target {
    /// System boot ROM (`SB_G1RRC` / `SB_G1RWC`).
    Rom,
    /// Flash ROM (`SB_G1FRC` / `SB_G1FWC`).
    Flash,
    /// Device PIO ports (`SB_G1CRC` / `SB_G1CWC`).
    Pio,
    /// Device DMA channel (`SB_G1GDRC` / `SB_G1GDWC`).
    Dma,
}

/// G1 bus cycle-timing, system-mode, and `G1IORDY` control registers
/// (`005F_7480..=005F_74B4`).
///
/// Stored separately from [`BusDma`] so arcade boards can persist and inspect
/// G1 cycle controls without changing Dreamcast's saved-state layout for
/// [`BusDma`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct G1Timing {
    /// `SB_G1RRC`, `SB_G1RWC` (low 16 bits).
    #[id(1)]
    rom: [u16; 2],
    /// `SB_G1FRC`, `SB_G1FWC` (low 16 bits).
    #[id(2)]
    flash: [u16; 2],
    /// `SB_G1CRC`, `SB_G1CWC` (low 16 bits).
    #[id(3)]
    pio: [u16; 2],
    /// `SB_G1GDRC`, `SB_G1GDWC` (low 16 bits).
    #[id(4)]
    dma: [u16; 2],
    /// `SB_G1SYSM` (read-only board strap register).
    #[id(5)]
    system_mode: u32,
    /// `SB_G1CRDYC` (`G1IORDY` ready-signal control).
    #[id(6)]
    ready_control: u32,
}

impl G1Timing {
    /// Reset state with zeroed cycle latches and `system_mode` straps. Exact
    /// board reset values for the write-only cycle registers are unverified
    /// (U-5220, U-5910).
    #[must_use]
    pub const fn with_system_mode(system_mode: u32) -> Self {
        Self {
            rom: [0; 2],
            flash: [0; 2],
            pio: [0; 2],
            dma: [0; 2],
            system_mode,
            ready_control: 0,
        }
    }

    /// Reads a G1 timing/mode register at `offset` from [`BASE`]. Only
    /// `SB_G1SYSM` is readable; write-only cycle and ready registers return
    /// `None`.
    #[must_use]
    pub const fn read(&self, offset: u32) -> Option<u32> {
        match offset {
            SB_G1SYSM => Some(self.system_mode),
            _ => None,
        }
    }

    /// Applies a program write at `offset` from [`BASE`]. Returns `true` when
    /// `offset` belongs to this register group (including read-only
    /// `SB_G1SYSM`, which ignores writes), `false` otherwise.
    pub const fn write(&mut self, offset: u32, value: u32) -> bool {
        match offset {
            SB_G1RRC => self.rom[0] = low_u16(value),
            SB_G1RWC => self.rom[1] = low_u16(value),
            SB_G1FRC => self.flash[0] = low_u16(value),
            SB_G1FWC => self.flash[1] = low_u16(value),
            SB_G1CRC => self.pio[0] = low_u16(value),
            SB_G1CWC => self.pio[1] = low_u16(value),
            SB_G1GDRC => self.dma[0] = low_u16(value),
            SB_G1GDWC => self.dma[1] = low_u16(value),
            SB_G1SYSM => {}
            SB_G1CRDYC => self.ready_control = value,
            _ => return false,
        }
        true
    }

    /// Latched 16-bit read cycle control for `target` (side-effect-free).
    #[must_use]
    pub const fn read_cycle(&self, target: G1Target) -> u16 {
        match target {
            G1Target::Rom => self.rom[0],
            G1Target::Flash => self.flash[0],
            G1Target::Pio => self.pio[0],
            G1Target::Dma => self.dma[0],
        }
    }

    /// Latched 16-bit write cycle control for `target` (side-effect-free).
    #[must_use]
    pub const fn write_cycle(&self, target: G1Target) -> u16 {
        match target {
            G1Target::Rom => self.rom[1],
            G1Target::Flash => self.flash[1],
            G1Target::Pio => self.pio[1],
            G1Target::Dma => self.dma[1],
        }
    }

    /// Read-only `SB_G1SYSM` strap value.
    #[must_use]
    pub const fn system_mode(&self) -> u32 {
        self.system_mode
    }

    /// Updates the board-supplied `SB_G1SYSM` strap value.
    pub const fn set_system_mode(&mut self, system_mode: u32) {
        self.system_mode = system_mode;
    }

    /// Latched `SB_G1CRDYC` value (side-effect-free).
    #[must_use]
    pub const fn ready_control(&self) -> u32 {
        self.ready_control
    }

    /// Whether bit 0 of `SB_G1CRDYC` enables `G1IORDY` wait insertion.
    #[must_use]
    pub const fn iordy_enabled(&self) -> bool {
        self.ready_control & 1 != 0
    }
}

impl Default for G1Timing {
    fn default() -> Self {
        Self::with_system_mode(0)
    }
}

/// Side-effect-free snapshot of the G1 DMA channel's programmed and live
/// transfer progress.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct G1Progress {
    /// `SB_GDEN` bit 0.
    pub enabled: bool,
    /// `SB_GDST` bit 0.
    pub busy: bool,
    /// True for device-to-memory (`SB_GDDIR == 1`), false for memory-to-device.
    pub to_memory: bool,
    /// Latched starting memory address (`SB_GDSTAR`).
    pub start_address: u32,
    /// Current memory address (`SB_GDSTARD`).
    pub current_address: u32,
    /// Total transfer size in bytes, in whole units (`0` after reset, or when a
    /// zero-encoded 32 MiB length was stopped before any unit committed;
    /// otherwise retains the latched programmed length even if stopped or
    /// faulted before the first commit).
    pub total_bytes: u32,
    /// Bytes committed so far (`SB_GDLEND`).
    pub moved_bytes: u32,
    /// Remaining bytes while busy (0 when idle).
    pub remaining_bytes: u32,
}

/// Fault reported before or during a G1 DMA unit transfer.
///
/// Faults are always reported before any endpoint cursor advancement occurs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum G1Fault {
    /// `SB_GDAPRO` denies the target main-memory unit (`error::G1_DMA_OVERRUN`).
    ProtectionOverrun,
    /// Address lies outside legal G1 areas (`error::G1_ILLEGAL_ADDRESS`).
    IllegalAddress,
    /// The endpoint does not accept the requested transfer direction (for
    /// example memory-to-device on a read-only ROM board or GD-ROM drive).
    UnsupportedDirection,
    /// Unrecoverable endpoint or media error reported before memory mutation.
    EndpointFault,
    /// The board memory port rejected the burst before commit.
    MemoryFault,
}

/// Outcome of a side-effect-free readiness check on a [`G1Endpoint`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum G1Readiness {
    /// The endpoint is stalled and cannot service a unit yet; retry no earlier
    /// than `retry_at` in the board's tick domain (or wait for an external
    /// wake event when `None`).
    Pending { retry_at: Option<u64> },
    /// A full 32-byte unit is ready; `transfer_ticks` is the board-domain
    /// deadline budget for committing the unit.
    Ready { transfer_ticks: u64 },
    /// The endpoint reached end-of-stream with `valid_bytes` in `0..=32`.
    /// `0` means no bytes remain (zero mutation); `1..=32` commits the final
    /// partial unit (zero-padded to 32 bytes for device-to-memory transfers).
    End {
        valid_bytes: u8,
        transfer_ticks: u64,
    },
    /// The endpoint reports an unrecoverable fault before any memory mutation.
    Error(G1Fault),
}

/// Side-effect-free result of [`BusDma::g1_readiness`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum G1Poll {
    /// The G1 DMA channel is idle.
    Idle,
    /// The endpoint is stalled until `retry_at`.
    Pending {
        request: Move,
        retry_at: Option<u64>,
    },
    /// A full 32-byte unit is ready to transfer.
    Ready { request: Move, transfer_ticks: u64 },
    /// The endpoint reached end-of-stream (`valid_bytes` in `0..=32`).
    End {
        request: Move,
        valid_bytes: u8,
        transfer_ticks: u64,
    },
    /// Protection or endpoint fault detected before any mutation.
    Fault { request: Move, fault: G1Fault },
}

/// State of the G1 DMA channel immediately after committing one 32-byte unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum G1TransferState {
    /// More units remain; `SB_GDST` stays set.
    InProgress,
    /// The final programmed unit committed; `SB_GDST` cleared and
    /// `normal::G1_DMA_DONE` was raised.
    Completed,
    /// The current unit committed, then the next unit's address crossed out of
    /// `SB_GDAPRO`; `error::G1_DMA_OVERRUN` was raised and the channel stopped.
    Overrun,
}

/// Outcome of one atomic [`BusDma::g1_step`] attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum G1StepOutcome {
    /// The G1 DMA channel is idle.
    Idle,
    /// The endpoint is stalled; zero memory mutation and zero consumption
    /// occurred.
    Pending {
        request: Move,
        retry_at: Option<u64>,
    },
    /// One full 32-byte unit committed to memory and advanced the endpoint
    /// exactly once.
    Committed {
        request: Move,
        valid_bytes: u8,
        transfer_ticks: u64,
        state: G1TransferState,
    },
    /// The endpoint reached end-of-stream. When `valid_bytes == 0`, `state` is
    /// `None` and neither memory nor the endpoint mutated; otherwise the
    /// partial unit committed and `state` reports the post-commit channel
    /// state.
    End {
        request: Move,
        valid_bytes: u8,
        transfer_ticks: u64,
        state: Option<G1TransferState>,
    },
    /// A protection, endpoint, or memory fault occurred before committing;
    /// zero endpoint advancement occurred.
    Fault { request: Move, fault: G1Fault },
}

/// Board-supplied G1 DMA endpoint (Dreamcast GD-ROM, Atomiswave ROM board,
/// NAOMI M1/M2/M4 cartridge or DIMM).
///
/// Readiness and unit peeking take `&self`, guaranteeing that scheduler
/// checks and debugger peeks never consume stream data. Only
/// [`G1Endpoint::commit_unit`] advances stream state, and it is called
/// strictly once after a unit's memory transfer succeeds.
pub trait G1Endpoint {
    /// Inspects whether `request` can be serviced now without consuming data.
    fn readiness(&self, request: Move) -> G1Readiness;

    /// Copies up to 32 bytes for a device-to-memory `request` into `out`
    /// without advancing the endpoint. Returns the count of valid bytes
    /// written (`0..=32`); bytes beyond that count are zero-padded by Holly.
    fn peek_unit(&self, request: Move, out: &mut [u8; UNIT_BYTES]) -> u8;

    /// Post-commit advancement called exactly once after a unit's memory
    /// transfer succeeds. For device-to-memory transfers this advances the
    /// source stream by `valid_bytes`; for memory-to-device transfers `data`
    /// holds the 32 bytes read from memory.
    fn commit_unit(&mut self, request: Move, data: &[u8; UNIT_BYTES], valid_bytes: u8);
}

/// Memory port used by [`BusDma::g1_step`] to read or write 32-byte bursts.
pub trait G1Memory {
    /// Reads one 32-byte unit from `address` (memory-to-device G1 DMA).
    ///
    /// # Errors
    ///
    /// Returns a [`G1Fault`] if the board bus rejects the read before commit.
    fn read_g1_unit(&mut self, address: u32, out: &mut [u8; UNIT_BYTES]) -> Result<(), G1Fault>;

    /// Writes one 32-byte unit to `address` (device-to-memory G1 DMA).
    ///
    /// # Errors
    ///
    /// Returns a [`G1Fault`] if the board bus rejects the write before commit.
    fn write_g1_unit(&mut self, address: u32, data: &[u8; UNIT_BYTES]) -> Result<(), G1Fault>;
}

#[derive(Clone, Copy)]
struct G1PendingUnit {
    request: Move,
    max_valid: u8,
    transfer_ticks: u64,
    is_end: bool,
}

/// The six channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    /// The GD-ROM drive.
    Drive = 0,
    /// The sound chip.
    Sound = 1,
    /// First expansion device.
    External1 = 2,
    /// Second expansion device.
    External2 = 3,
    /// Development port.
    Debug = 4,
    /// Registers and memory of the graphics core.
    Graphics = 5,
}

impl Channel {
    /// All of them, in the order of their numbers.
    pub const ALL: [Self; CHANNELS] = [
        Self::Drive,
        Self::Sound,
        Self::External1,
        Self::External2,
        Self::Debug,
        Self::Graphics,
    ];

    /// The four channels of the G2 bus.
    const G2: [Self; 4] = [Self::Sound, Self::External1, Self::External2, Self::Debug];

    /// The channel and the register at `offset`, if a channel is there.
    const fn at(offset: u32) -> Option<(Self, u32)> {
        let channel = match offset & !0x1F {
            0x000 => Self::Drive,
            0x400 => Self::Sound,
            0x420 => Self::External1,
            0x440 => Self::External2,
            0x460 => Self::Debug,
            0x800 => Self::Graphics,
            _ => return None,
        };
        Some((channel, offset & 0x1F))
    }

    const fn on_g2(self) -> bool {
        !matches!(self, Self::Drive | Self::Graphics)
    }

    /// Which protection register covers the channel.
    const fn guard(self) -> usize {
        match self {
            Self::Drive => 0,
            Self::Graphics => 2,
            _ => 1,
        }
    }

    /// Interrupt bits: end of the transfer, illegal address, overrun.
    const fn interrupts(self) -> [u32; 3] {
        match self {
            Self::Drive => [
                normal::GD_DMA_DONE,
                error::G1_ILLEGAL_ADDRESS,
                error::G1_GD_DMA_OVERRUN,
            ],
            Self::Graphics => [
                normal::PVR_DMA_DONE,
                error::PVR_ILLEGAL_ADDRESS,
                error::PVR_DMA_OVERRUN,
            ],
            _ => {
                let number = self as u32 - Self::Sound as u32;
                [
                    normal::AICA_DMA_DONE + number,
                    error::G2_ILLEGAL_ADDRESS_FIRST + number,
                    error::G2_DMA_OVERRUN_FIRST + number,
                ]
            }
        }
    }

    /// Bits that the address registers keep.
    const fn address_mask(self) -> u32 {
        match self {
            Self::Graphics => 0x0FFF_FFE0,
            _ => 0x1FFF_FFE0,
        }
    }

    /// Bits of the length register that count bytes (quirk 10).
    const fn length_mask(self) -> u32 {
        match self {
            Self::Graphics => 0x00FF_FFE0,
            Self::Drive => 0x01FF_FFFF,
            _ => 0x01FF_FFE0,
        }
    }
}

/// The 32 bytes that a channel moves next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Move {
    /// Physical address at the device; 0 for the GD-ROM drive, which sends
    /// its data in order.
    pub device: u32,
    /// Physical address in memory.
    pub memory: u32,
    /// From the device to the memory.
    pub to_memory: bool,
}

/// The settings of a channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Settings {
    #[id(1)]
    device: u32,
    #[id(2)]
    memory: u32,
    #[id(3)]
    length: u32,
    #[id(4)]
    direction: u32,
    #[id(5)]
    trigger: u32,
}

impl Settings {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            device: 0,
            memory: 0,
            length: 0,
            direction: 0,
            trigger: 0,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::blank()
    }
}

/// One channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct State {
    /// The registers, as written.
    #[id(1)]
    set: Settings,
    /// The settings that count (quirk 1).
    #[id(2)]
    used: Settings,
    #[id(3)]
    enabled: bool,
    #[id(4)]
    busy: bool,
    /// The device holds its request line back (quirk 6).
    #[id(5)]
    waits: bool,
    #[id(6)]
    suspend: u32,
    /// Bytes moved since the start.
    #[id(7)]
    moved: u32,
}

impl State {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            set: Settings::blank(),
            used: Settings::blank(),
            enabled: false,
            busy: false,
            waits: false,
            suspend: 0,
            moved: 0,
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self::blank()
    }
}

/// The registers and the state of all channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BusDma {
    #[id(1)]
    channels: [State; CHANNELS],
    /// Allowed main memory of G1, G2 and the graphics channel.
    #[id(2)]
    allowed: [u32; 3],
    /// Interrupts that start the graphics channel: normal, external.
    #[id(3)]
    graphics_select: [u32; 2],
    /// Interrupts that start the G2 channels: normal, external.
    #[id(4)]
    g2_select: [u32; 2],
    /// `SB_G2DSTO`, `SB_G2TRTO`, `SB_G2MDMTO`, `SB_G2MDMW`.
    #[id(5)]
    g2_waits: [u32; 4],
}

impl Default for BusDma {
    /// After a reset. The address and length registers have no documented
    /// reset value; they are clear here.
    fn default() -> Self {
        Self {
            channels: [State::default(); CHANNELS],
            allowed: [CLOSED; 3],
            graphics_select: [0; 2],
            g2_select: [0; 2],
            g2_waits: [0x3FF, 0x3FF, 0, 0],
        }
    }
}

impl BusDma {
    /// Whether every running transfer has bytes left. A saved state is
    /// checked with it.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        Channel::ALL
            .into_iter()
            .zip(&self.channels)
            .all(|(channel, state)| !state.busy || state.moved < bytes(channel, state.used.length))
    }

    /// Reads the register at `offset`. `None` when this block has none there
    /// or it is write only.
    #[must_use]
    pub fn read(&self, offset: u32) -> Option<u32> {
        if let Some((channel, register)) = Channel::at(offset) {
            return self.read_channel(channel, register);
        }
        Some(match offset {
            0x0F4 => self.memory_now(Channel::Drive),
            0x0F8 => self.channels[Channel::Drive as usize].moved & Channel::Drive.length_mask(),
            0x480 => G2_VERSION,
            0x490..=0x49F => self.g2_waits[((offset - 0x490) / 4) as usize],
            0x4C0..=0x4FF => {
                let channel = Channel::G2[((offset - 0x4C0) / 0x10) as usize];
                return self.read_counter(channel, offset & 0xF);
            }
            0x8F0..=0x8FF => return self.read_counter(Channel::Graphics, offset & 0xF),
            _ => return None,
        })
    }

    fn read_channel(&self, channel: Channel, register: u32) -> Option<u32> {
        let state = &self.channels[channel as usize];
        let known = match channel {
            Channel::Drive => !matches!(register, DEVICE | TRIGGER | SUSPEND),
            Channel::Graphics => register != SUSPEND,
            _ => true,
        };
        if !known {
            return None;
        }
        Some(match register {
            DEVICE => state.set.device,
            MEMORY => state.set.memory,
            LENGTH => state.set.length,
            DIRECTION => state.set.direction,
            TRIGGER => state.set.trigger,
            ENABLE => u32::from(state.enabled),
            START => u32::from(state.busy),
            SUSPEND if state.used.trigger & CAN_SUSPEND != 0 => {
                let stopped = !state.busy || state.suspend & 1 != 0;
                (u32::from(stopped) << 4) | (u32::from(!state.waits) << 5)
            }
            SUSPEND => 0,
            _ => return None,
        })
    }

    fn read_counter(&self, channel: Channel, register: u32) -> Option<u32> {
        let state = &self.channels[channel as usize];
        Some(match register {
            0x0 => state.used.device.wrapping_add(state.moved) & channel.address_mask(),
            0x4 => self.memory_now(channel),
            // Back to the whole length when nothing runs.
            0x8 if !state.busy => state.used.length & channel.length_mask(),
            0x8 => (bytes(channel, state.used.length) - state.moved) & channel.length_mask(),
            _ => return None,
        })
    }

    fn memory_now(&self, channel: Channel) -> u32 {
        let state = &self.channels[channel as usize];
        state.used.memory.wrapping_add(state.moved) & channel.address_mask()
    }

    /// Applies a program write using the Dreamcast reachability ranges.
    /// Unknown offsets ignore it.
    pub fn write(&mut self, offset: u32, value: u32, irq: &mut Interrupts) {
        self.write_with_reachability(offset, value, &Reachability::DREAMCAST, irq);
    }

    /// Applies a program write using the board's `policy` reachability ranges.
    /// Unknown offsets ignore it.
    pub fn write_with_reachability(
        &mut self,
        offset: u32,
        value: u32,
        policy: &Reachability,
        irq: &mut Interrupts,
    ) {
        if let Some((channel, register)) = Channel::at(offset) {
            self.write_channel(channel, register, value, policy, irq);
            return;
        }
        match (offset, value >> 16) {
            (SB_GDAPRO, 0x8843) => self.allowed[0] = value & PROTECTION_MASK,
            (SB_G2APRO, 0x4659) => self.allowed[1] = value & PROTECTION_MASK,
            (SB_PDAPRO, 0x6702) => self.allowed[2] = value & PROTECTION_MASK,
            (0x490, _) => self.g2_waits[0] = value & 0xFFF,
            (0x494, _) => self.g2_waits[1] = value & 0xFFF,
            (0x498, _) => self.g2_waits[2] = value & 0xFF,
            (0x49C, _) => self.g2_waits[3] = value & 0xFF,
            _ => {}
        }
    }

    fn write_channel(
        &mut self,
        channel: Channel,
        register: u32,
        value: u32,
        policy: &Reachability,
        irq: &mut Interrupts,
    ) {
        let bit = value & 1 != 0;
        let state = &mut self.channels[channel as usize];
        match register {
            DEVICE if channel != Channel::Drive => {
                let address = value & channel.address_mask();
                state.set.device = address;
                let legal = channel.on_g2() || inside(policy.devices(channel), address);
                Self::check(channel, legal, irq);
            }
            MEMORY => {
                let address = value & channel.address_mask();
                state.set.memory = address;
                let legal = channel.on_g2() || self.memory_legal_with(channel, address, policy);
                Self::check(channel, legal, irq);
            }
            LENGTH if channel.on_g2() => {
                state.set.length = value & (channel.length_mask() | DISABLE_AT_END);
            }
            LENGTH => state.set.length = value & channel.length_mask(),
            DIRECTION => state.set.direction = value & 1,
            TRIGGER if channel.on_g2() => state.set.trigger = value & 7,
            TRIGGER if channel == Channel::Graphics => state.set.trigger = value & 1,
            ENABLE => {
                let starts = bit && !state.enabled;
                state.enabled = bit;
                state.busy &= bit;
                if channel.on_g2() && starts {
                    state.used = state.set;
                    self.legal_with(channel, policy, irq);
                }
            }
            START if bit && state.enabled && !state.busy && state.by_processor(channel) => {
                self.start_with(channel, policy, irq);
            }
            SUSPEND if channel.on_g2() => state.suspend = value & 3,
            _ => {}
        }
    }

    /// Raises the error of an illegal address when `legal` is false.
    fn check(channel: Channel, legal: bool, irq: &mut Interrupts) {
        let [_, illegal, _] = channel.interrupts();
        if !legal {
            irq.raise_error(illegal);
        }
    }

    /// Decoded main-memory protection interval for `channel`
    /// (`SB_GDAPRO`, `SB_G2APRO` or `SB_PDAPRO`), without side effects.
    #[must_use]
    pub const fn protection(&self, channel: Channel) -> ProtectionRange {
        ProtectionRange::from_raw(self.allowed[channel.guard()])
    }

    /// Whether `address` is legal for `channel` under Dreamcast reachability
    /// and the active protection register (quirk 2).
    #[must_use]
    pub fn allows_memory(&self, channel: Channel, address: u32) -> bool {
        self.memory_legal_with(channel, address, &Reachability::DREAMCAST)
    }

    /// Whether `address` is legal for `channel` under `policy` reachability
    /// and the active protection register (quirk 2).
    #[must_use]
    pub fn allows_memory_with(
        &self,
        channel: Channel,
        address: u32,
        policy: &Reachability,
    ) -> bool {
        self.memory_legal_with(channel, address, policy)
    }

    /// Whether the memory address is allowed under `policy` (quirk 2).
    fn memory_legal_with(&self, channel: Channel, address: u32, policy: &Reachability) -> bool {
        if is_main(address) {
            self.allows(channel, address)
        } else {
            inside(policy.memories(channel), address)
        }
    }

    /// Whether the protection allows an address of main memory (quirk 5).
    fn allows(&self, channel: Channel, address: u32) -> bool {
        self.protection(channel).contains_main(address)
    }

    /// Looks at both addresses that count. True when they are allowed.
    fn legal_with(&self, channel: Channel, policy: &Reachability, irq: &mut Interrupts) -> bool {
        let used = self.channels[channel as usize].used;
        let legal = inside(policy.devices(channel), used.device)
            && self.memory_legal_with(channel, used.memory, policy);
        Self::check(channel, legal, irq);
        legal
    }

    fn start_with(&mut self, channel: Channel, policy: &Reachability, irq: &mut Interrupts) {
        let state = &mut self.channels[channel as usize];
        if !channel.on_g2() {
            state.used = state.set;
        }
        state.moved = 0;
        state.busy = true;
        if !self.legal_with(channel, policy, irq) {
            self.fail(channel);
        }
    }

    /// Stops a channel after an error (quirk 4).
    fn fail(&mut self, channel: Channel) {
        let state = &mut self.channels[channel as usize];
        state.busy = false;
        state.enabled &= channel.on_g2();
    }

    /// Whether a transfer of `channel` runs or waits. The boot ROM and the
    /// flash ROM cannot be read while the GD-ROM channel is busy.
    #[must_use]
    pub const fn busy(&self, channel: Channel) -> bool {
        self.channels[channel as usize].busy
    }

    /// A device of the G2 bus drives its request line (quirk 6).
    pub const fn set_request(&mut self, channel: Channel, requests: bool) {
        self.channels[channel as usize].waits = !requests;
    }

    /// What `channel` moves next. `None` while it does nothing or waits.
    #[must_use]
    pub fn next(&self, channel: Channel) -> Option<Move> {
        let state = &self.channels[channel as usize];
        let trigger = if channel.on_g2() {
            state.used.trigger
        } else {
            0
        };
        let held = (trigger & BY_REQUEST != 0 && state.waits)
            || (trigger & CAN_SUSPEND != 0 && state.suspend & 1 != 0);
        if !state.busy || held {
            return None;
        }
        Some(Move {
            device: match channel {
                Channel::Drive => 0,
                _ => state.used.device.wrapping_add(state.moved) & channel.address_mask(),
            },
            memory: self.memory_now(channel),
            to_memory: state.used.direction != 0,
        })
    }

    /// Bytes of the unit of [`BusDma::next`] that the length covers. Less
    /// than [`UNIT`] only in the last unit of an uneven G1 length (quirk 10),
    /// and 0 when nothing runs.
    #[must_use]
    pub const fn unit_length(&self, channel: Channel) -> u32 {
        let state = &self.channels[channel as usize];
        if !state.busy {
            return 0;
        }
        let left = programmed(channel, state.used.length).saturating_sub(state.moved);
        if left < UNIT { left } else { UNIT }
    }

    /// The owner has moved the 32 bytes of [`BusDma::next`].
    pub fn moved(&mut self, channel: Channel, irq: &mut Interrupts) {
        let [done, _, overrun] = channel.interrupts();
        let state = &mut self.channels[channel as usize];
        if !state.busy {
            return;
        }
        let main = is_main(state.used.memory);
        state.moved += UNIT;
        if state.moved >= bytes(channel, state.used.length) {
            state.busy = false;
            if state.used.length & DISABLE_AT_END != 0 {
                state.enabled = false;
            }
            irq.raise_normal(done);
            return;
        }
        let next = self.memory_now(channel);
        if main && !(is_main(next) && self.allows(channel, next)) {
            irq.raise_error(overrun);
            self.fail(channel);
        }
    }

    /// Side-effect-free snapshot of the G1 DMA channel's progress.
    #[must_use]
    pub const fn g1_progress(&self) -> G1Progress {
        let state = &self.channels[Channel::Drive as usize];
        let total_bytes = if state.busy || state.moved != 0 || state.used.length != 0 {
            bytes(Channel::Drive, state.used.length)
        } else {
            0
        };
        let remaining_bytes = if state.busy {
            total_bytes.saturating_sub(state.moved)
        } else {
            0
        };
        G1Progress {
            enabled: state.enabled,
            busy: state.busy,
            to_memory: state.used.direction != 0,
            start_address: state.used.memory,
            current_address: state.used.memory.wrapping_add(state.moved)
                & Channel::Drive.address_mask(),
            total_bytes,
            moved_bytes: state.moved,
            remaining_bytes,
        }
    }

    /// Side-effect-free readiness check for the next G1 DMA unit under
    /// [`Reachability::DREAMCAST`] (quirk 8).
    ///
    /// Checks `SB_GDAPRO` and destination reachability before consulting
    /// `endpoint`, and never consumes endpoint data or mutates memory.
    #[must_use]
    pub fn g1_readiness<E: G1Endpoint>(&self, endpoint: &E) -> G1Poll {
        self.g1_readiness_with(endpoint, &Reachability::DREAMCAST)
    }

    /// As [`BusDma::g1_readiness`], validating non-main destination addresses
    /// against `policy` before every unit.
    #[must_use]
    pub fn g1_readiness_with<E: G1Endpoint>(&self, endpoint: &E, policy: &Reachability) -> G1Poll {
        let Some(request) = self.next(Channel::Drive) else {
            return G1Poll::Idle;
        };
        if let Some(fault) = self.check_g1_destination(request.memory, policy) {
            return G1Poll::Fault { request, fault };
        }
        match endpoint.readiness(request) {
            G1Readiness::Pending { retry_at } => G1Poll::Pending { request, retry_at },
            G1Readiness::Ready { transfer_ticks } => G1Poll::Ready {
                request,
                transfer_ticks,
            },
            G1Readiness::End {
                valid_bytes,
                transfer_ticks,
            } => G1Poll::End {
                request,
                valid_bytes: valid_bytes.min(UNIT_U8),
                transfer_ticks,
            },
            G1Readiness::Error(fault) => G1Poll::Fault { request, fault },
        }
    }

    /// Attempts one atomic 32-byte G1 DMA unit transfer under
    /// [`Reachability::DREAMCAST`] (quirk 8).
    ///
    /// Protection bounds, destination reachability, and endpoint readiness are
    /// checked before any memory mutation occurs. [`G1Endpoint::commit_unit`]
    /// and [`BusDma::moved`] run strictly once after memory transfer succeeds.
    pub fn g1_step<E: G1Endpoint, M: G1Memory>(
        &mut self,
        endpoint: &mut E,
        memory: &mut M,
        irq: &mut Interrupts,
    ) -> G1StepOutcome {
        self.g1_step_with(endpoint, memory, &Reachability::DREAMCAST, irq)
    }

    /// As [`BusDma::g1_step`], validating non-main destination addresses
    /// against `policy` before every unit.
    pub fn g1_step_with<E: G1Endpoint, M: G1Memory>(
        &mut self,
        endpoint: &mut E,
        memory: &mut M,
        policy: &Reachability,
        irq: &mut Interrupts,
    ) -> G1StepOutcome {
        let Some(request) = self.next(Channel::Drive) else {
            return G1StepOutcome::Idle;
        };
        if let Some(fault) = self.check_g1_destination(request.memory, policy) {
            self.apply_g1_fault(fault, irq);
            return G1StepOutcome::Fault { request, fault };
        }
        match endpoint.readiness(request) {
            G1Readiness::Pending { retry_at } => G1StepOutcome::Pending { request, retry_at },
            G1Readiness::Error(fault) => {
                self.apply_g1_fault(fault, irq);
                G1StepOutcome::Fault { request, fault }
            }
            G1Readiness::End {
                valid_bytes: 0,
                transfer_ticks,
            } => G1StepOutcome::End {
                request,
                valid_bytes: 0,
                transfer_ticks,
                state: None,
            },
            G1Readiness::Ready { transfer_ticks } => self.commit_g1_unit(
                G1PendingUnit {
                    request,
                    max_valid: UNIT_U8,
                    transfer_ticks,
                    is_end: false,
                },
                endpoint,
                memory,
                irq,
            ),
            G1Readiness::End {
                valid_bytes,
                transfer_ticks,
            } => self.commit_g1_unit(
                G1PendingUnit {
                    request,
                    max_valid: valid_bytes.min(UNIT_U8),
                    transfer_ticks,
                    is_end: true,
                },
                endpoint,
                memory,
                irq,
            ),
        }
    }

    fn check_g1_destination(&self, address: u32, policy: &Reachability) -> Option<G1Fault> {
        if is_main(address) {
            if !self.protection(Channel::Drive).contains_main_unit(address) {
                return Some(G1Fault::ProtectionOverrun);
            }
        } else {
            let Some(end) = address.checked_add(UNIT - 1) else {
                return Some(G1Fault::IllegalAddress);
            };
            if !(self.allows_memory_with(Channel::Drive, address, policy)
                && self.allows_memory_with(Channel::Drive, end, policy))
            {
                return Some(G1Fault::IllegalAddress);
            }
        }
        None
    }

    fn commit_g1_unit<E: G1Endpoint, M: G1Memory>(
        &mut self,
        unit: G1PendingUnit,
        endpoint: &mut E,
        memory: &mut M,
        irq: &mut Interrupts,
    ) -> G1StepOutcome {
        let mut buf = [0u8; UNIT_BYTES];
        let valid_bytes = if unit.request.to_memory {
            let peeked = endpoint
                .peek_unit(unit.request, &mut buf)
                .min(unit.max_valid)
                .min(UNIT_U8);
            buf[usize::from(peeked)..].fill(0);
            if let Err(fault) = memory.write_g1_unit(unit.request.memory, &buf) {
                self.apply_g1_fault(fault, irq);
                return G1StepOutcome::Fault {
                    request: unit.request,
                    fault,
                };
            }
            peeked
        } else {
            if let Err(fault) = memory.read_g1_unit(unit.request.memory, &mut buf) {
                self.apply_g1_fault(fault, irq);
                return G1StepOutcome::Fault {
                    request: unit.request,
                    fault,
                };
            }
            unit.max_valid
        };
        endpoint.commit_unit(unit.request, &buf, valid_bytes);
        let state = self.advance_g1_unit(irq);
        if unit.is_end {
            G1StepOutcome::End {
                request: unit.request,
                valid_bytes,
                transfer_ticks: unit.transfer_ticks,
                state: Some(state),
            }
        } else {
            G1StepOutcome::Committed {
                request: unit.request,
                valid_bytes,
                transfer_ticks: unit.transfer_ticks,
                state,
            }
        }
    }

    fn advance_g1_unit(&mut self, irq: &mut Interrupts) -> G1TransferState {
        let state = &self.channels[Channel::Drive as usize];
        let will_complete =
            state.moved.saturating_add(UNIT) >= bytes(Channel::Drive, state.used.length);
        self.moved(Channel::Drive, irq);
        if will_complete {
            G1TransferState::Completed
        } else if !self.busy(Channel::Drive) {
            G1TransferState::Overrun
        } else {
            G1TransferState::InProgress
        }
    }

    fn apply_g1_fault(&mut self, fault: G1Fault, irq: &mut Interrupts) {
        match fault {
            G1Fault::IllegalAddress => irq.raise_error(error::G1_ILLEGAL_ADDRESS),
            G1Fault::ProtectionOverrun => irq.raise_error(error::G1_GD_DMA_OVERRUN),
            G1Fault::UnsupportedDirection | G1Fault::EndpointFault | G1Fault::MemoryFault => {}
        }
        self.fail(Channel::Drive);
    }

    /// Interrupts were just raised, as bits of `SB_ISTNRM` and `SB_ISTEXT`.
    /// Starts the channels that wait for one of them under Dreamcast
    /// reachability.
    pub fn interrupted(&mut self, raised: [u32; 2], irq: &mut Interrupts) {
        self.interrupted_with_reachability(raised, &Reachability::DREAMCAST, irq);
    }

    /// As [`BusDma::interrupted`], using the board's `policy` reachability
    /// ranges.
    pub fn interrupted_with_reachability(
        &mut self,
        raised: [u32; 2],
        policy: &Reachability,
        irq: &mut Interrupts,
    ) {
        for channel in Channel::ALL {
            let (select, by_interrupt) = match channel {
                Channel::Drive => continue,
                Channel::Graphics => (self.graphics_select, 1),
                _ => (self.g2_select, BY_INTERRUPT),
            };
            let state = &self.channels[channel as usize];
            let trigger = if channel.on_g2() {
                state.used.trigger
            } else {
                state.set.trigger
            };
            let chosen = raised[0] & select[0] != 0 || raised[1] & select[1] != 0;
            if chosen && trigger & by_interrupt != 0 && state.enabled && !state.busy {
                self.start_with(channel, policy, irq);
            }
        }
    }

    /// Reads one of the four registers of the system block that choose the
    /// interrupts for [`BusDma::interrupted`]. `offset` counts from
    /// [`sb::BASE`].
    #[must_use]
    pub const fn read_select(&self, offset: u32) -> Option<u32> {
        match offset {
            sb::SB_PDTNRM => Some(self.graphics_select[0]),
            sb::SB_PDTEXT => Some(self.graphics_select[1]),
            sb::SB_G2DTNRM => Some(self.g2_select[0]),
            sb::SB_G2DTEXT => Some(self.g2_select[1]),
            _ => None,
        }
    }

    /// As [`BusDma::read_select`], for a write. False for other offsets.
    pub const fn write_select(&mut self, offset: u32, value: u32) -> bool {
        let normal = value & normal::SOURCE_MASK;
        let external = value & sb::external::SOURCE_MASK;
        match offset {
            sb::SB_PDTNRM => self.graphics_select[0] = normal,
            sb::SB_PDTEXT => self.graphics_select[1] = external,
            sb::SB_G2DTNRM => self.g2_select[0] = normal,
            sb::SB_G2DTEXT => self.g2_select[1] = external,
            _ => return false,
        }
        true
    }
}

impl State {
    /// Whether the start register works with the chosen trigger. On G2 an
    /// interrupt trigger shuts it out, unless the channel is disabled at the
    /// end. (official \[1], table of the DMA modes)
    const fn by_processor(&self, channel: Channel) -> bool {
        match channel {
            Channel::Drive => true,
            Channel::Graphics => self.set.trigger == 0,
            _ => self.used.trigger & BY_INTERRUPT == 0 || self.used.length & DISABLE_AT_END != 0,
        }
    }
}

/// Whether one of `areas` contains `address`.
fn inside(areas: Areas, address: u32) -> bool {
    areas
        .iter()
        .any(|&(first, last)| (first..=last).contains(&address))
}

/// Whether an address is in the area of main memory.
const fn is_main(address: u32) -> bool {
    address >> 26 == 3
}

/// Low 16 bits of a 32-bit register write without narrowing casts.
const fn low_u16(value: u32) -> u16 {
    let [lo, hi, ..] = value.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

/// The length in the register: zero is the maximum.
const fn programmed(channel: Channel, length: u32) -> u32 {
    let mask = channel.length_mask();
    match length & mask {
        0 => (mask | (UNIT - 1)) + 1,
        length => length,
    }
}

/// Bytes that a transfer moves: the length in whole units (quirk 10).
const fn bytes(channel: Channel, length: u32) -> u32 {
    programmed(channel, length).next_multiple_of(UNIT)
}
