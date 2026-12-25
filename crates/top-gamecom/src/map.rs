// SPDX-License-Identifier: MPL-2.0
//! The 64 KiB address space of the console (crate header, memory map).

/// The size of one banked window.
pub const WINDOW_LEN: usize = 0x2000;
/// The number of banked windows.
pub const WINDOWS: u8 = 4;
/// The first address of the video RAM.
pub const VIDEO_RAM_START: u16 = 0xa000;
/// The size of the video RAM.
pub const VIDEO_RAM_LEN: usize = 0x4000;
/// The first address of the internal mask ROM.
pub const INTERNAL_ROM_START: u16 = 0x1000;
/// The size of the internal mask ROM \[4].
pub const INTERNAL_ROM_LEN: usize = 0x1000;
/// The size of the external system ROM \[6].
pub const EXTERNAL_ROM_LEN: usize = 0x4_0000;

/// What an address selects.
///
/// The split below `1000h` and the region boundaries above it are
/// `official` \[3] pp. 2, 20, 45, 46 (internal RAM is `0000h..03FFh`,
/// 1,024 bytes; `0400h..0FFFh` is reserved).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Region {
    /// `0000h..0FFFh`: the register file (`0000h..007Fh`), internal RAM
    /// (`0000h..03FFh`) and reserved space (`0400h..0FFFh`). Write-only
    /// and reserved register readback is U-4426.
    Internal,
    /// `1000h..1FFFh`: the internal mask ROM.
    InternalRom,
    /// `2000h..9FFFh`: banked window 0..3. What a bank value selects
    /// (external ROM, a cartridge slot) is U-4450.
    Window(u8),
    /// `A000h..DFFFh`: video RAM.
    VideoRam,
    /// `E000h..FFFFh`: extended RAM and I/O. Its content is U-4451.
    Extended,
}

/// The region of an address.
#[must_use]
pub const fn region(address: u16) -> Region {
    match address {
        0x0000..=0x0fff => Region::Internal,
        0x1000..=0x1fff => Region::InternalRom,
        0x2000..=0x3fff => Region::Window(0),
        0x4000..=0x5fff => Region::Window(1),
        0x6000..=0x7fff => Region::Window(2),
        0x8000..=0x9fff => Region::Window(3),
        0xa000..=0xdfff => Region::VideoRam,
        0xe000..=0xffff => Region::Extended,
    }
}

/// The offset of an address inside its banked window.
#[must_use]
pub const fn window_offset(address: u16) -> u16 {
    address & 0x1fff
}
