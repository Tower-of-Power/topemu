// SPDX-License-Identifier: MPL-2.0
//! PlayStation memory control registers and the RAM size register.
//!
//! # Used in
//!
//! - Every console model, inside the CPU package.
//!
//! # Overview
//!
//! Nine registers set the base address of two expansion regions and, for
//! each external region, the access delays, the data bus width and the size
//! of the address window. One more register selects how much of the first
//! 8 MiB answers as RAM. The firmware writes all of them at start-up and
//! titles normally leave them alone \[1] (`doc (psx-spx)`).
//!
//! # Register / port map
//!
//! | Address | Register | Value the firmware writes \[1] |
//! |---|---|---|
//! | `0x1f80_1000` | expansion 1 base address | `0x1f00_0000` |
//! | `0x1f80_1004` | expansion 2 base address | `0x1f80_2000` |
//! | `0x1f80_1008` | expansion 1 delay and size | `0x0013_243f` |
//! | `0x1f80_100c` | expansion 3 delay and size | `0x0000_3022` |
//! | `0x1f80_1010` | firmware ROM delay and size | `0x0013_243f` |
//! | `0x1f80_1014` | sound delay and size | `0x2009_31e1` |
//! | `0x1f80_1018` | CD-ROM delay and size | `0x0002_0843` (some versions `0x0002_0943`) |
//! | `0x1f80_101c` | expansion 2 delay and size | `0x0007_0777` |
//! | `0x1f80_1020` | common delay | `0x0003_1125` (other versions differ) |
//! | `0x1f80_1060` | RAM size | `0x0000_0b88` |
//!
//! Delay and size register:
//!
//! | Bits | Field |
//! |---|---|
//! | 3..0 | write delay, value + 1 cycles |
//! | 7..4 | read delay, value + 1 cycles |
//! | 8 | recovery period, length from common delay field 0 |
//! | 9 | hold period, length from common delay field 1 |
//! | 10 | floating period, length from common delay field 2 |
//! | 11 | pre-strobe period, length from common delay field 3 |
//! | 12 | data bus width: 0 = 8 bits, 1 = 16 bits |
//! | 13 | address auto-increment |
//! | 15..14 | not known, read back as written |
//! | 20..16 | window size: 1 << value bytes |
//! | 23..21 | always zero |
//! | 27..24 | DMA timing override |
//! | 28 | address error flag; writing 1 clears it |
//! | 29 | use the DMA timing override |
//! | 30 | wide DMA: full 32-bit transfers |
//! | 31 | wait for the external device |
//!
//! Common delay register: four 4-bit fields, bits 3..0 recovery, 7..4 hold,
//! 11..8 floating, 15..12 pre-strobe.
//!
//! RAM size register:
//!
//! | Bits | Field |
//! |---|---|
//! | 2..0 | how long a DMA transfer can hold off a refresh |
//! | 3 | byte masking by column strobe instead of write enable; later CPUs |
//! | 5..4 | refresh period: 256 + 64 × value cycles |
//! | 7 | one wait cycle between two consecutive accesses |
//! | 8, 9 | upper size bit of the second and of the first bank |
//! | 10 | second bank present |
//! | 11 | lower size bit of both banks |
//! | 6, 15..12 | not known, read back as written |
//!
//! # Behaviour and quirks
//!
//! 1. The values in the register table are what the firmware writes. At
//!    power-on every region has the longest read and write delay \[1]. The
//!    other power-on values, and some of the writable bits, are not
//!    documented (U-4583). The firmware window must hold the first
//!    instructions, which run before any register is written, so it covers
//!    the whole ROM from the start (`inferred`).
//! 2. **Access time.** An access wider than the data bus becomes a sequence
//!    of bus cycles. \[1] gives a formula for the first cycle and for each
//!    following one and marks it "somewhat like so"; [`AccessTime`]
//!    implements it (`doc (psx-spx)`, low confidence, U-4501):
//!
//!    - Start both at zero. Recovery adds its length minus one to both;
//!      floating adds its length to both. Pre-strobe sets a minimum `m`,
//!      otherwise `m` is zero. The formula has no term for hold.
//!    - The first cycle gets one more clock when its sum is below six.
//!    - Both add the raw delay field plus two.
//!    - The first cycle takes at least `m` + 6, a following one `m` + 2.
//!
//!    The same page says that a byte access with all sixteen low bits zero
//!    takes three clocks, where the formula gives six. A recovery length of
//!    zero would subtract one; here it adds nothing (`choice`). Code that
//!    runs from uncached RAM sees 0 to 4 more clocks, which are not added.
//! 3. **RAM banks.** Two banks follow each other from address zero. Each is
//!    1 MiB shifted left by its two size bits. An address past the enabled
//!    banks raises a bus error \[1].
//! 4. The firmware selects one bank of 8 MiB although a retail console has
//!    2 MiB, which is why RAM appears four times. Some titles rely on it
//!    \[1]. The first boards get `0x0b80` instead of `0x0b88` \[1].
//! 5. The upper byte of the two base registers is always `0x1f`. Bits
//!    31..16 of the common delay register read as zero \[1], so the value
//!    the firmware writes reads back as `0x1125`.
//! 6. An access past the window size of a region raises a bus error \[1]
//!    and sets its address error flag. The size is ignored for the sound
//!    and CD-ROM regions \[1].
//!
//! # Known unknowns
//!
//! - U-4501: bus wait cycles per region and access width.
//! - U-4581: reads of an enabled bank with no chips behind it.
//! - U-4583: power-on values and writable bits of these registers.
//!
//! # References
//!
//! 1. `psx-spx`, "Memory Control",
//!    <https://psx-spx.consoledev.net/memorycontrol/>. Community
//!    specification.

use crate::map::Region;
use top_state::pod_struct;

/// The nine registers at `0x1f80_1000`, in address order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Register {
    Expansion1Base = 0,
    Expansion2Base = 1,
    Expansion1Delay = 2,
    Expansion3Delay = 3,
    FirmwareDelay = 4,
    SpuDelay = 5,
    CdromDelay = 6,
    Expansion2Delay = 7,
    CommonDelay = 8,
}

impl Register {
    /// Whether the register has the delay and size layout.
    #[must_use]
    pub const fn is_delay_size(self) -> bool {
        !matches!(
            self,
            Self::Expansion1Base | Self::Expansion2Base | Self::CommonDelay
        )
    }
}

/// Number of registers in the block at `0x1f80_1000`.
pub const REGISTERS: usize = 9;

/// The values the firmware writes, in [`Register`] order (register table).
pub const FIRMWARE_VALUES: [u32; REGISTERS] = [
    0x1f00_0000,
    0x1f80_2000,
    0x0013_243f,
    0x0000_3022,
    0x0013_243f,
    0x2009_31e1,
    0x0002_0843,
    0x0007_0777,
    0x0003_1125,
];

/// The RAM size value the firmware writes (register table).
pub const FIRMWARE_RAM_SIZE: u32 = 0x0000_0b88;

/// Bits 23..21 of a delay and size register always read zero \[1].
const DELAY_SIZE_ZERO: u32 = 0x00e0_0000;
/// The fixed upper byte of a base register (quirk 5).
const BASE_FIXED: u32 = 0x1f00_0000;
/// The bits of a base register that software cannot change.
const BASE_FIXED_BITS: u32 = 0xff00_0000;
/// The bits the common delay register keeps (quirk 5).
const COMMON_DELAY_BITS: u32 = 0xffff;
/// The address error flag of a delay and size register \[1].
const ADDRESS_ERROR: u32 = 1 << 28;

/// One delay and size register value.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DelaySize(pub u32);

impl DelaySize {
    /// Write delay in cycles, 1 to 16.
    #[must_use]
    pub const fn write_delay(self) -> u8 {
        (self.0 & 0xf) as u8 + 1
    }

    /// Read delay in cycles, 1 to 16.
    #[must_use]
    pub const fn read_delay(self) -> u8 {
        ((self.0 >> 4) & 0xf) as u8 + 1
    }

    /// Whether a recovery period follows the access.
    #[must_use]
    pub const fn recovery(self) -> bool {
        self.0 & (1 << 8) != 0
    }

    /// Whether a hold period follows the access.
    #[must_use]
    pub const fn hold(self) -> bool {
        self.0 & (1 << 9) != 0
    }

    /// Whether a floating period follows the access.
    #[must_use]
    pub const fn floating(self) -> bool {
        self.0 & (1 << 10) != 0
    }

    /// Whether a pre-strobe period precedes the access.
    #[must_use]
    pub const fn pre_strobe(self) -> bool {
        self.0 & (1 << 11) != 0
    }

    /// Whether the region has a 16-bit data bus (otherwise 8 bits).
    #[must_use]
    pub const fn wide(self) -> bool {
        self.0 & (1 << 12) != 0
    }

    /// Whether the address increments by itself in a multi-byte access.
    #[must_use]
    pub const fn auto_increment(self) -> bool {
        self.0 & (1 << 13) != 0
    }

    /// Size of the region's address window in bytes.
    #[must_use]
    pub const fn window_bytes(self) -> u32 {
        1 << ((self.0 >> 16) & 0x1f)
    }

    /// The DMA timing override field.
    #[must_use]
    pub const fn dma_timing(self) -> u8 {
        ((self.0 >> 24) & 0xf) as u8
    }

    /// Whether the address error flag is set.
    #[must_use]
    pub const fn address_error(self) -> bool {
        self.0 & ADDRESS_ERROR != 0
    }

    /// Whether DMA uses the override field instead of the normal delays.
    #[must_use]
    pub const fn dma_timing_selected(self) -> bool {
        self.0 & (1 << 29) != 0
    }

    /// Whether DMA transfers full 32-bit words whatever the bus width.
    #[must_use]
    pub const fn wide_dma(self) -> bool {
        self.0 & (1 << 30) != 0
    }

    /// Whether the access waits for the external device.
    #[must_use]
    pub const fn wait(self) -> bool {
        self.0 & (1 << 31) != 0
    }
}

/// The common delay register value.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CommonDelay(pub u32);

impl CommonDelay {
    /// Recovery period field.
    #[must_use]
    pub const fn recovery(self) -> u8 {
        (self.0 & 0xf) as u8
    }

    /// Hold period field.
    #[must_use]
    pub const fn hold(self) -> u8 {
        ((self.0 >> 4) & 0xf) as u8
    }

    /// Floating period field.
    #[must_use]
    pub const fn floating(self) -> u8 {
        ((self.0 >> 8) & 0xf) as u8
    }

    /// Pre-strobe period field.
    #[must_use]
    pub const fn pre_strobe(self) -> u8 {
        ((self.0 >> 12) & 0xf) as u8
    }
}

/// Clocks of the bus cycles of one access (quirk 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccessTime {
    /// Clocks of the first bus cycle.
    pub first: u32,
    /// Clocks of each following bus cycle.
    pub following: u32,
}

impl AccessTime {
    /// The times for a delay and size value, for a write or a read.
    #[must_use]
    pub fn new(delay: DelaySize, common: CommonDelay, write: bool) -> Self {
        let field = if write { delay.0 } else { delay.0 >> 4 } & 0xf;
        let mut period = 0;
        if delay.recovery() {
            period += u32::from(common.recovery()).saturating_sub(1);
        }
        if delay.floating() {
            period += u32::from(common.floating());
        }
        let minimum = if delay.pre_strobe() {
            u32::from(common.pre_strobe())
        } else {
            0
        };
        let start = period + u32::from(period < 6);
        Self {
            first: (start + field + 2).max(minimum + 6),
            following: (period + field + 2).max(minimum + 2),
        }
    }

    /// Clocks of an access of `bytes` bytes on an 8-bit or 16-bit bus.
    #[must_use]
    pub const fn total(self, bytes: u32, wide_bus: bool) -> u32 {
        let cycles = if wide_bus { bytes.div_ceil(2) } else { bytes };
        self.first + self.following * cycles.saturating_sub(1)
    }
}

/// The two RAM banks a RAM size value configures (quirk 3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RamBanks {
    /// Bytes of the first bank, from address zero.
    pub first: u32,
    /// Bytes of the second bank, right after the first; zero when it is
    /// disabled.
    pub second: u32,
}

impl RamBanks {
    /// Decodes the bank fields of a RAM size value.
    #[must_use]
    pub const fn from_ram_size(value: u32) -> Self {
        const MIB: u32 = 0x0010_0000;
        let low = (value >> 11) & 1;
        let first = MIB << (((value >> 8) & 2) | low);
        let second = if value & (1 << 10) == 0 {
            0
        } else {
            MIB << (((value >> 7) & 2) | low)
        };
        Self { first, second }
    }

    /// The end of the enabled banks. Accesses from here on raise a bus
    /// error.
    #[must_use]
    pub const fn end(self) -> u32 {
        self.first + self.second
    }
}

/// The memory control block and the RAM size register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryControl {
    registers: [u32; REGISTERS],
    ram_size: u32,
}

pod_struct!(MemoryControl {
    1 => registers: [u32; REGISTERS],
    2 => ram_size: u32,
});

impl Default for MemoryControl {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryControl {
    /// The power-on state: the longest delays, and a firmware window that
    /// covers the ROM (quirk 1). Every other field that is not documented is
    /// zero (U-4583).
    #[must_use]
    pub const fn new() -> Self {
        const SLOWEST: u32 = 0xff;
        // 1 << 19 is 512 KiB.
        const FIRMWARE: u32 = SLOWEST | 19 << 16;
        Self {
            registers: [
                BASE_FIXED, BASE_FIXED, SLOWEST, SLOWEST, FIRMWARE, SLOWEST, SLOWEST, SLOWEST, 0,
            ],
            ram_size: 0,
        }
    }

    /// The state after the firmware's start-up writes (register table).
    #[must_use]
    pub const fn after_firmware() -> Self {
        let mut registers = FIRMWARE_VALUES;
        registers[Register::CommonDelay as usize] &= COMMON_DELAY_BITS;
        Self {
            registers,
            ram_size: FIRMWARE_RAM_SIZE,
        }
    }

    /// The current value of one register.
    #[must_use]
    pub const fn register(&self, register: Register) -> u32 {
        self.registers[register as usize]
    }

    /// One delay and size register, or `None` for the three others.
    #[must_use]
    pub const fn delay_size(&self, register: Register) -> Option<DelaySize> {
        if register.is_delay_size() {
            Some(DelaySize(self.registers[register as usize]))
        } else {
            None
        }
    }

    /// The common delay register.
    #[must_use]
    pub const fn common_delay(&self) -> CommonDelay {
        CommonDelay(self.registers[Register::CommonDelay as usize])
    }

    /// The delay and size register that governs a region, or `None` for RAM
    /// and for everything inside the CPU package.
    #[must_use]
    pub const fn governing(region: Region) -> Option<Register> {
        match region {
            Region::Expansion1(_) => Some(Register::Expansion1Delay),
            Region::Expansion2(_) => Some(Register::Expansion2Delay),
            Region::Expansion3(_) => Some(Register::Expansion3Delay),
            Region::Firmware(_) => Some(Register::FirmwareDelay),
            Region::Spu(_) => Some(Register::SpuDelay),
            Region::Cdrom(_) => Some(Register::CdromDelay),
            _ => None,
        }
    }

    /// System clocks of a CPU access of `bytes` bytes to a region (quirk 2),
    /// or `None` when no delay register governs it.
    #[must_use]
    pub fn access_clocks(&self, region: Region, bytes: u32, write: bool) -> Option<u32> {
        let delay = self.delay_size(Self::governing(region)?)?;
        Some(AccessTime::new(delay, self.common_delay(), write).total(bytes, delay.wide()))
    }

    /// Whether an offset lies inside the window its region has now
    /// (quirk 6). Regions without a window size always answer `true`.
    #[must_use]
    pub fn in_window(&self, region: Region) -> bool {
        let (Region::Expansion1(offset)
        | Region::Expansion2(offset)
        | Region::Expansion3(offset)
        | Region::Firmware(offset)) = region
        else {
            return true;
        };
        Self::governing(region)
            .and_then(|register| self.delay_size(register))
            .is_none_or(|delay| offset < delay.window_bytes())
    }

    /// The RAM size register.
    #[must_use]
    pub const fn ram_size(&self) -> u32 {
        self.ram_size
    }

    /// The RAM banks the RAM size register configures.
    #[must_use]
    pub const fn ram_banks(&self) -> RamBanks {
        RamBanks::from_ram_size(self.ram_size)
    }

    /// Reads the word at a byte offset from `0x1f80_1000`. `None` means the
    /// offset is not one of the nine registers.
    #[must_use]
    pub fn read(&self, offset: u32) -> Option<u32> {
        let index = usize::try_from(offset >> 2).ok()?;
        self.registers.get(index).copied()
    }

    /// Writes the word at a byte offset from `0x1f80_1000`. Returns `false`
    /// when the offset is not one of the nine registers.
    ///
    /// Delay and size registers keep bits 23..21 at zero, and a one in
    /// bit 28 clears the address error flag instead of setting it. Which
    /// other bits each register really keeps is U-4583; meanwhile every
    /// other bit is stored as written.
    pub fn write(&mut self, offset: u32, value: u32) -> bool {
        let Ok(index) = usize::try_from(offset >> 2) else {
            return false;
        };
        let Some(slot) = self.registers.get_mut(index) else {
            return false;
        };
        let delay_size = (Register::Expansion1Delay as usize..=Register::Expansion2Delay as usize)
            .contains(&index);
        *slot = if delay_size {
            let error = *slot & ADDRESS_ERROR & !value;
            (value & !(DELAY_SIZE_ZERO | ADDRESS_ERROR)) | error
        } else if index == Register::CommonDelay as usize {
            value & COMMON_DELAY_BITS
        } else {
            BASE_FIXED | (value & !BASE_FIXED_BITS)
        };
        true
    }

    /// Sets the address error flag of a delay and size register, as the
    /// hardware does on a faulting access to that region.
    pub fn flag_address_error(&mut self, register: Register) {
        if register.is_delay_size() {
            self.registers[register as usize] |= ADDRESS_ERROR;
        }
    }

    /// Writes the RAM size register. The upper half does not exist.
    pub fn write_ram_size(&mut self, value: u32) {
        self.ram_size = value & 0xffff;
    }
}
