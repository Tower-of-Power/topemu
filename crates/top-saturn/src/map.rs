// SPDX-License-Identifier: MPL-2.0
//! Address decode of the Saturn CPU bus, as either SH-2 sees it.
//!
//! All ranges are 27-bit physical addresses, endpoints included. Official
//! \[6] of the crate header, pp. 4 and 6, for the start and the size of each
//! device; "reading" marks a mirror extent or a gap (U-4801).
//!
//! ```text
//! 000_0000–00F_FFFF  boot ROM, 512 KiB, mirrored (reading)
//! 010_0000–017_FFFF  SMPC registers, 80h bytes, mirrored (reading)
//! 018_0000–01F_FFFF  internal backup RAM, 64 KiB window, odd bytes (reading)
//! 020_0000–02F_FFFF  work RAM low, 1 MiB
//! 030_0000–03F_FFFF  no RAM on the first boards, reads as ones (reading)
//! 040_0000–0FF_FFFF  unmapped
//! 100_0000–17F_FFFF  MINIT
//! 180_0000–1FF_FFFF  SINIT
//! 200_0000–3FF_FFFF  A-bus CS0 (cartridge)
//! 400_0000–4FF_FFFF  A-bus CS1 (cartridge)
//! 500_0000–57F_FFFF  A-bus dummy
//! 580_0000–58F_FFFF  A-bus CS2 (CD block)
//! 5A0_0000–5AF_FFFF  B-bus: sound RAM
//! 5B0_0000–5BF_FFFF  B-bus: SCSP registers
//! 5C0_0000–5C7_FFFF  B-bus: VDP1 VRAM
//! 5C8_0000–5CF_FFFF  B-bus: VDP1 frame buffer
//! 5D0_0000–5D7_FFFF  B-bus: VDP1 registers
//! 5E0_0000–5EF_FFFF  B-bus: VDP2 VRAM
//! 5F0_0000–5F7_FFFF  B-bus: VDP2 colour RAM
//! 5F8_0000–5FB_FFFF  B-bus: VDP2 registers
//! 5FE_0000–5FE_FFFF  SCU registers
//! 600_0000–7FF_FFFF  work RAM high, 1 MiB, mirrored
//! ```

/// Physical address bits that reach the board.
pub const ADDRESS_MASK: u32 = 0x07FF_FFFF;
/// Boot ROM size in bytes.
pub const BOOT_ROM_BYTES: u32 = 0x8_0000;
/// Size of each work RAM in bytes.
pub const WORK_RAM_BYTES: u32 = 0x10_0000;
/// Internal backup RAM size in bytes (one byte per odd address).
pub const BACKUP_RAM_BYTES: u32 = 0x8000;
/// Sound RAM size in bytes.
pub const SOUND_RAM_BYTES: u32 = 0x8_0000;
/// Address of the cartridge identification byte (in A-bus CS1).
pub const CARTRIDGE_ID_ADDRESS: u32 = 0x04FF_FFFF;

/// The bus a region sits on, which decides its access cost and whether the
/// SCU is in the path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Bus {
    /// Directly on the CPU bus.
    Cpu,
    /// Behind the SCU on the A-bus.
    ABus,
    /// Behind the SCU on the B-bus.
    BBus,
    /// Inside the SCU.
    Scu,
}

/// The device an address selects. Offsets are relative to the start of the
/// device and already reduced by its documented mirror; devices with their
/// own decode (cartridge, CD block, SCSP) receive the window offset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    BootRom(u32),
    /// Register byte offset, 0 to `7Fh`. Only odd offsets hold a register.
    Smpc(u32),
    /// Byte offset into the 64 KiB window. Only odd offsets hold memory, see
    /// [`crate::backup`].
    BackupRam(u32),
    WorkRamLow(u32),
    /// The second half of the work RAM low window.
    WorkRamLowGap,
    /// A write pulses the slave's input capture.
    Minit,
    /// A write pulses the master's input capture.
    Sinit,
    /// Offset into the 32 MiB cartridge window CS0.
    AbusCs0(u32),
    /// Offset into the 16 MiB cartridge window CS1.
    AbusCs1(u32),
    AbusDummy(u32),
    /// Offset into the CD block window CS2.
    CdBlock(u32),
    SoundRam(u32),
    ScspRegisters(u32),
    Vdp1Vram(u32),
    Vdp1FrameBuffer(u32),
    Vdp1Registers(u32),
    Vdp2Vram(u32),
    Vdp2ColourRam(u32),
    Vdp2Registers(u32),
    ScuRegisters(u32),
    WorkRamHigh(u32),
    /// No device behind the SCU. The value of a read is that of
    /// [`crate::bus::undriven`].
    Gap,
    /// No device on the CPU bus. The same function gives the value.
    Unmapped,
}

impl Region {
    /// The bus this region is on; `None` for an unmapped address.
    #[must_use]
    pub const fn bus(self) -> Option<Bus> {
        match self {
            Self::BootRom(_)
            | Self::Smpc(_)
            | Self::BackupRam(_)
            | Self::WorkRamLow(_)
            | Self::WorkRamLowGap
            | Self::Minit
            | Self::Sinit
            | Self::WorkRamHigh(_) => Some(Bus::Cpu),
            Self::AbusCs0(_) | Self::AbusCs1(_) | Self::AbusDummy(_) | Self::CdBlock(_) => {
                Some(Bus::ABus)
            }
            Self::SoundRam(_)
            | Self::ScspRegisters(_)
            | Self::Vdp1Vram(_)
            | Self::Vdp1FrameBuffer(_)
            | Self::Vdp1Registers(_)
            | Self::Vdp2Vram(_)
            | Self::Vdp2ColourRam(_)
            | Self::Vdp2Registers(_) => Some(Bus::BBus),
            Self::ScuRegisters(_) => Some(Bus::Scu),
            Self::Gap | Self::Unmapped => None,
        }
    }
}

/// Decode a CPU bus address. The cache-mode bits above bit 26 are ignored.
#[must_use]
pub const fn decode(address: u32) -> Region {
    let a = address & ADDRESS_MASK;
    match a {
        0x000_0000..=0x00F_FFFF => Region::BootRom(a & (BOOT_ROM_BYTES - 1)),
        0x010_0000..=0x017_FFFF => Region::Smpc(a & 0x7F),
        0x018_0000..=0x01F_FFFF => Region::BackupRam(a & (2 * BACKUP_RAM_BYTES - 1)),
        0x020_0000..=0x02F_FFFF => Region::WorkRamLow(a & (WORK_RAM_BYTES - 1)),
        0x030_0000..=0x03F_FFFF => Region::WorkRamLowGap,
        0x100_0000..=0x17F_FFFF => Region::Minit,
        0x180_0000..=0x1FF_FFFF => Region::Sinit,
        0x200_0000..=0x3FF_FFFF => Region::AbusCs0(a - 0x200_0000),
        0x400_0000..=0x4FF_FFFF => Region::AbusCs1(a - 0x400_0000),
        0x500_0000..=0x57F_FFFF => Region::AbusDummy(a - 0x500_0000),
        0x580_0000..=0x58F_FFFF => Region::CdBlock(a - 0x580_0000),
        0x5A0_0000..=0x5AF_FFFF => Region::SoundRam(a & (SOUND_RAM_BYTES - 1)),
        0x5B0_0000..=0x5BF_FFFF => Region::ScspRegisters(a & 0xFFF),
        0x5C0_0000..=0x5C7_FFFF => Region::Vdp1Vram(a & 0x7_FFFF),
        0x5C8_0000..=0x5CF_FFFF => Region::Vdp1FrameBuffer(a & 0x3_FFFF),
        0x5D0_0000..=0x5D7_FFFF => Region::Vdp1Registers(a & 0x1F),
        0x5E0_0000..=0x5EF_FFFF => Region::Vdp2Vram(a & 0x7_FFFF),
        0x5F0_0000..=0x5F7_FFFF => Region::Vdp2ColourRam(a & 0xFFF),
        0x5F8_0000..=0x5FB_FFFF => Region::Vdp2Registers(a & 0x1FF),
        0x5FE_0000..=0x5FE_FFFF => Region::ScuRegisters(a & 0xFF),
        0x600_0000..=0x7FF_FFFF => Region::WorkRamHigh(a & (WORK_RAM_BYTES - 1)),
        0x590_0000.. => Region::Gap,
        _ => Region::Unmapped,
    }
}
