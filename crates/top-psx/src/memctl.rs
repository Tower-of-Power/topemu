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
//! RAM size register: bit 7 adds one cycle when code and data are fetched
//! from RAM at once; bits 11..9 select the RAM window. The other bits are
//! not understood \[1].
//!
//! # Behaviour and quirks
//!
//! 1. The values in the register table are what the firmware writes, not
//!    the state at power-on. The power-on values and the exact set of bits
//!    each register keeps are not documented (U-4583). [`MemoryControl::new`]
//!    starts with every register zero and says so.
//! 2. How the delay fields add up to the cycle count of one access is only
//!    partly documented, and differs for the first and the following
//!    accesses of a sequence. This module exposes the fields and computes no
//!    cycle count (U-4501).
//! 3. RAM window values \[1]: 0 = 1 MiB; 1 = 4 MiB; 2 = 1 MiB then 1 MiB
//!    floating; 3 = 4 MiB then 4 MiB floating; 4 = 2 MiB; 5 = 8 MiB (the
//!    firmware's choice: the 2 MiB of a retail console repeat four times);
//!    6 = 2 MiB then 2 MiB floating; 7 = 8 MiB. The rest of the 8 MiB range
//!    is locked. What a locked or floating address does is U-4581.
//!
//! # Known unknowns
//!
//! - U-4501: bus wait cycles per region and access width.
//! - U-4581: locked and floating parts of the RAM window.
//! - U-4583: power-on values and writable bits of these registers.
//!
//! # References
//!
//! 1. `psx-spx`, "Memory Control",
//!    <https://psx-spx.consoledev.net/memorycontrol/>. Community
//!    specification.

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

/// How the first 8 MiB answer, from bits 11..9 of the RAM size register
/// (quirk 3). Sizes are in bytes; the rest of the 8 MiB is locked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RamWindow {
    /// Bytes that answer as RAM, starting at address zero.
    pub present: u32,
    /// Bytes after them whose data lines float.
    pub floating: u32,
}

impl RamWindow {
    /// Decodes the window field of a RAM size value.
    #[must_use]
    pub const fn from_ram_size(value: u32) -> Self {
        const MIB: u32 = 0x0010_0000;
        let (present, floating) = match (value >> 9) & 7 {
            0 => (MIB, 0),
            1 => (4 * MIB, 0),
            2 => (MIB, MIB),
            3 => (4 * MIB, 4 * MIB),
            4 => (2 * MIB, 0),
            6 => (2 * MIB, 2 * MIB),
            _ => (8 * MIB, 0),
        };
        Self { present, floating }
    }
}

/// The memory control block and the RAM size register.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MemoryControl {
    registers: [u32; REGISTERS],
    ram_size: u32,
}

pod_struct!(MemoryControl {
    1 => registers: [u32; REGISTERS],
    2 => ram_size: u32,
});

impl MemoryControl {
    /// Every register zero. This is a placeholder for the undocumented
    /// power-on state, not a hardware fact (quirk 1, U-4583).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            registers: [0; REGISTERS],
            ram_size: 0,
        }
    }

    /// The state after the firmware's start-up writes (register table).
    #[must_use]
    pub const fn after_firmware() -> Self {
        Self {
            registers: FIRMWARE_VALUES,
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

    /// The RAM size register.
    #[must_use]
    pub const fn ram_size(&self) -> u32 {
        self.ram_size
    }

    /// The RAM window the RAM size register selects.
    #[must_use]
    pub const fn ram_window(&self) -> RamWindow {
        RamWindow::from_ram_size(self.ram_size)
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
        } else {
            value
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

    /// Writes the RAM size register.
    pub fn write_ram_size(&mut self, value: u32) {
        self.ram_size = value;
    }
}
