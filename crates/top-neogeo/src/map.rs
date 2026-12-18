// SPDX-License-Identifier: MPL-2.0
//! The 68000 address map of the cartridge boards and its wait states
//! (S-NG-SYS "68000 address space", quirks 3, 5, 17, 18, 19).
//!
//! [`decode`] names the device behind a 24-bit byte address. The mirrors of
//! each range are applied by the device that owns it. A cartridge may claim
//! parts of the P windows (S-NG-PROT), which this map leaves to the
//! cartridge.

/// What a 68000 byte address selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    /// `$000000..=$00007F`: the vector overlay. BIOS or cartridge by latch Q1.
    Vectors,
    /// `$000080..=$0FFFFF`: the fixed P window, read only.
    PFixed,
    /// `$100000..=$1FFFFF`: 64 KiB work RAM, mirrored.
    WorkRam,
    /// `$200000..=$2FFFEF`: the banked P window, read only.
    PBanked,
    /// `$2FFFF0..=$2FFFFF`: the bank register (a write), the window otherwise.
    PBankSelect,
    /// `$300000..=$31FFFF`: P1 inputs, DIPs, test button, watchdog kick.
    Inputs300,
    /// `$320000..=$33FFFF`: Z80 command and reply, coins and service.
    Link320,
    /// `$340000..=$35FFFF`: P2 inputs.
    Inputs340,
    /// `$380000..=$39FFFF`: status B and the MVS output registers.
    Status380,
    /// `$3A0000..=$3BFFFF`: the system latch.
    Latch,
    /// `$3C0000..=$3DFFFF`: the LSPC registers.
    Lspc,
    /// `$400000..=$7FFFFF`: the palette aperture.
    Palette,
    /// `$800000..=$BFFFFF`: the memory-card window.
    Card,
    /// `$C00000..=$CFFFFF`: the BIOS.
    Bios,
    /// `$D00000..=$DFFFFF`: the MVS battery RAM.
    Backup,
    /// Everything else reads open bus.
    Open,
}

/// Decode a 24-bit byte address.
#[must_use]
pub const fn decode(address: u32) -> Region {
    match address & 0xff_ffff {
        0..=0x7f => Region::Vectors,
        0x80..=0xf_ffff => Region::PFixed,
        0x10_0000..=0x1f_ffff => Region::WorkRam,
        0x20_0000..=0x2f_ffef => Region::PBanked,
        0x2f_fff0..=0x2f_ffff => Region::PBankSelect,
        0x30_0000..=0x31_ffff => Region::Inputs300,
        0x32_0000..=0x33_ffff => Region::Link320,
        0x34_0000..=0x35_ffff => Region::Inputs340,
        0x38_0000..=0x39_ffff => Region::Status380,
        0x3a_0000..=0x3b_ffff => Region::Latch,
        0x3c_0000..=0x3d_ffff => Region::Lspc,
        0x40_0000..=0x7f_ffff => Region::Palette,
        0x80_0000..=0xbf_ffff => Region::Card,
        0xc0_0000..=0xcf_ffff => Region::Bios,
        0xd0_0000..=0xdf_ffff => Region::Backup,
        _ => Region::Open,
    }
}

/// Extra 68000 clocks of one access to a region (quirk 18).
///
/// Adopted: no cartridge wait states, two for the memory card. The hardware
/// table of ROMWAIT, PWAIT0, PWAIT1 and PDTACT is U-2400.
#[must_use]
pub const fn wait_clocks(region: Region) -> u8 {
    match region {
        Region::Card => 2,
        _ => 0,
    }
}

/// The byte of an absent cartridge window (quirk 19). An unmapped read is
/// the 68000 prefetch word, supplied where the CPU is visible; this constant
/// is only the filled-window value. [U-2401]
pub const OPEN_BUS: u8 = 0xff;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_range_edge_decodes_to_its_device() {
        let edges = [
            (0x00_0000, Region::Vectors),
            (0x00_007f, Region::Vectors),
            (0x00_0080, Region::PFixed),
            (0x0f_ffff, Region::PFixed),
            (0x10_0000, Region::WorkRam),
            (0x1f_ffff, Region::WorkRam),
            (0x20_0000, Region::PBanked),
            (0x2f_ffef, Region::PBanked),
            (0x2f_fff0, Region::PBankSelect),
            (0x2f_ffff, Region::PBankSelect),
            (0x30_0000, Region::Inputs300),
            (0x31_ffff, Region::Inputs300),
            (0x32_0000, Region::Link320),
            (0x34_0000, Region::Inputs340),
            (0x36_0000, Region::Open),
            (0x37_ffff, Region::Open),
            (0x38_0000, Region::Status380),
            (0x3a_0000, Region::Latch),
            (0x3c_0000, Region::Lspc),
            (0x3e_0000, Region::Open),
            (0x40_0000, Region::Palette),
            (0x7f_ffff, Region::Palette),
            (0x80_0000, Region::Card),
            (0xbf_ffff, Region::Card),
            (0xc0_0000, Region::Bios),
            (0xcf_ffff, Region::Bios),
            (0xd0_0000, Region::Backup),
            (0xdf_ffff, Region::Backup),
            (0xe0_0000, Region::Open),
            (0xff_ffff, Region::Open),
        ];
        for (address, region) in edges {
            assert_eq!(decode(address), region, "{address:#08x}");
        }
        // Only the low 24 bits count.
        assert_eq!(decode(0xff00_0080), Region::PFixed);
    }

    #[test]
    fn only_the_card_adds_wait_states() {
        for address in [0, 0x10_0000, 0x20_0000, 0x3c_0000, 0x40_0000, 0xc0_0000] {
            assert_eq!(wait_clocks(decode(address)), 0);
        }
        assert_eq!(wait_clocks(decode(0x80_0000)), 2);
    }
}
