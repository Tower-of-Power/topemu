// SPDX-License-Identifier: MPL-2.0
//! NEO-ZMC Z80 memory controller: fixed and banked windows of the M1 ROM (S-NG-CART, part 5).
//!
//! The specification and its implementation (I-NG-CORE1, #874): [`Z80Banks`]
//! holds the four bank numbers. It shares the cartridge overview in [`super`] and the sample buses in
//! [`super::pcm_buses`]. The Z80 core and the sound latch are S-NG-SYS and
//! S-NG-AV.
//!
//! # Used in
//!
//! Every Neo Geo AES and MVS cartridge. The NEO-ZMC and NEO-ZMC2 chips sit on
//! the CHA board. Later cartridges fold the same bank scheme into larger
//! protection and decryption chips (CMC) that behave the same towards the Z80
//! \[1].
//!
//! # Overview
//!
//! The Z80 has 64 KiB of address space. The lower 32 KiB is fixed. Four windows
//! from `$8000` up are banked from M1. The top 2 KiB is RAM. A bank is selected
//! by *reading* a Z80 I/O port. The upper 8 bits of the port address, which the
//! Z80 drives from register A or B during an I/O instruction, are the bank
//! number. The value read back is not used.
//!
//! # Memory map (Z80)
//!
//! ```text
//! Range           Size    Content
//! $0000..$7FFF    32 KiB  fixed: M1 bytes $0000..$7FFF, or the BIOS Z80 ROM (SM1) when the
//!                         BIOS bit of the system latch selects the board ROM
//! $8000..$BFFF    16 KiB  window 3: M1 bank, unit 16 KiB
//! $C000..$DFFF     8 KiB  window 2: M1 bank, unit 8 KiB
//! $E000..$EFFF     4 KiB  window 1: M1 bank, unit 4 KiB
//! $F000..$F7FF     2 KiB  window 0: M1 bank, unit 2 KiB
//! $F800..$FFFF     2 KiB  Z80 RAM
//! ```
//!
//! # Port map (Z80 I/O, low 8 bits of the port address)
//!
//! ```text
//! Port   Read                               Write
//! $00    sound command from the 68000,      clear the pending-command flag
//!        acknowledges the NMI request
//! $04-07 YM2610 registers                   YM2610 registers
//! $08    select window 0 bank (2 KiB)       NMI enable
//! $09    select window 1 bank (4 KiB)       (none; Geolith also treats it as NMI enable)
//! $0A    select window 2 bank (8 KiB)       (none; Geolith also treats it as NMI enable)
//! $0B    select window 3 bank (16 KiB)      (none; Geolith also treats it as NMI enable)
//! $0C    (see S-NG-SYS)                     reply to the 68000
//! $18    (see quirk 7)                      NMI disable
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Bank number is the high port byte.** A read of port `$08..$0B` selects
//!    the bank given by bits 15 to 8 of the I/O address. With `IN A,(n)` those
//!    bits are the old value of A. With `IN r,(C)` they are B. The 8-bit
//!    port number is `n` or C. The `top-z80` I/O read hook must therefore pass
//!    the full 16-bit I/O address. A core that passes only the low byte cannot
//!    implement this chip. Confidence `consensus` (MAME, Geolith, `FBNeo`)
//!    \[2]\[3]\[4].
//! 2. **Window assignment.** Port `$08` selects the 2 KiB window at `$F000`,
//!    `$09` the 4 KiB window at `$E000`, `$0A` the 8 KiB window at `$C000`,
//!    `$0B` the 16 KiB window at `$8000`. Confidence `consensus`.
//! 3. **Bank width and base.** The bank address is the bank number times the
//!    window size, taken inside a 256 KiB bank space. The usable bank bits are
//!    4 for 16 KiB, 5 for 8 KiB, 6 for 4 KiB and 7 for 2 KiB, so the high port
//!    bits above those are ignored. The window shows M1 bytes starting at that
//!    address, counted from the start of the M1 member. Confidence
//!    `consensus` (the three emulators apply the same masks \[2]\[3]\[4]).
//! 4. **Reset mapping.** All four windows start linear: the window at `$8000`
//!    shows M1 `$8000..$BFFF`, `$C000` shows `$C000..$DFFF`, `$E000` shows
//!    `$E000..$EFFF` and `$F000` shows `$F000..$F7FF`, so the Z80 sees the M1
//!    image of a 64 KiB program at its natural addresses. Confidence
//!    `consensus (MAME, Geolith, FBNeo)` for the emulation contract \[2]\[3]\[4].
//!    Both MAME and Geolith state in comments that the real chip starts with
//!    every bank at zero and that the linear start exists for games that never
//!    bank \[2]\[3]. The comment is `single-source` (a quote of the community wiki
//!    and a hardware verification claim, not re-read). U-2416.
//! 5. **Small M1 images.** A 64 KiB M1 has no banking need. The linear reset
//!    mapping shows it at its natural addresses (`$F800..$FFFF` of the image is
//!    hidden behind Z80 RAM). A 32 KiB image is not in the catalogue. MAME
//!    doubles the member in memory so that bank math needs no special case
//!    \[5]; `TopEmu` keeps M1 once and wraps a bank address with the rule in
//!    quirk 6.
//! 6. **Bank address beyond the M1 size.** MAME masks the bank address with
//!    `(M1 size - 1) & $3FFFF`. For a power-of-two M1 of at most 256 KiB this is a
//!    wrap by the M1 size (a 64 KiB M1 repeats every 64 KiB, a 128 KiB M1 every
//!    128 KiB). `FBNeo` and Geolith do not wrap by the M1 size and index their buffer with the
//!    bank address as is \[3]\[4].
//!    Contract: MAME, `single-source (MAME)`. Two catalogue facts are outside
//!    the rule: M1 sizes above 256 KiB (512 KiB for 12 entries), whose upper
//!    part no 18-bit bank address reaches, and one 192 KiB M1. U-2424.
//! 7. **Port decode.** MAME ignores bits 4 to 7 of the low port byte for these
//!    reads, so `$18..$1B`, `$28..$2B` and so on also bank-select. Geolith and
//!    `FBNeo` decode the whole low byte and treat `$18` as the NMI-disable write
//!    port only \[2]\[3]\[4]. The writes at `$08` and `$18` (NMI enable and
//!    disable) are read-versus-write splits at the same decode in all three, and
//!    games use `$08`/`$18` for NMI. Contract: only `$08..$0B` read ports select
//!    banks (the cleaner consensus of Geolith and `FBNeo`). Whether a read at
//!    `$18..$1B` or the other mirrors selects a bank on hardware is U-2417.
//! 8. **The fixed window and the BIOS.** The 32 KiB fixed window reads the cartridge
//!    M1 or the BIOS ROM, chosen by the system latch (S-NG-SYS). Banked windows
//!    always read the cartridge M1. On an AES the Z80 BIOS ROM may be absent, and
//!    then the fixed window always reads the cartridge M1 \[2].
//! 9. **RAM.** `$F800..$FFFF` is 2 KiB RAM. The mirror and bus behaviour of writes
//!    into ROM ranges is S-NG-SYS.
//! 10. **State.** The four bank numbers (not their addresses) are the saved
//!     state, with the system latch bit. Order of stores for the savestate chunk
//!     is S-NG-SYS. A restored state must show the same windows.
//! 11. **Bank selection is not instruction timing.** The bank takes effect for
//!     the next opcode or data fetch after the I/O read completes. A fetch in
//!     the same instruction that selected the window (the rest of the M1 cycle of
//!     the next instruction) belongs to the Z80 timing spec. U-2417 lists the
//!     sub-cycle case.
//!
//! # Known unknowns
//!
//! - U-2416: reset value of the banks on hardware (zero versus linear).
//! - U-2417: decode of mirrors of the select ports, the bank bits above the
//!   window-specific width, and the effective cycle of a switch.
//! - U-2424: M1 sizes that are not powers of two or exceed 256 KiB.
//!
//! # References
//!
//! 1. MAME board notes for the NEO-ZMC family (`ref:
//!    MAME@7713cf7:src/mame/snk/neogeo.cpp:185-212`) and the comment on
//!    banking by later chips (`:1339-1349`).
//! 2. MAME Z80 map, port map, bank-select read, bank tables and reset hack
//!    (`ref: MAME@7713cf7:src/mame/snk/neogeo.cpp:1112-1118` bank read,
//!    `:1313-1350` tables and initial banks, `:1777-1801` maps).
//! 3. Geolith Z80 (`ref: Geolith@b165a0d:src/geo_z80.c:66-97` map,
//!    `:109-150` ports and bank math, `:246-256` reset and its comment).
//! 4. `FBNeo` Z80 (`ref: FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:881-935`
//!    bank setters, `:1262-1270` initial banks, `:1708-1740` port reads).
//! 5. MAME cartridge slot loader duplicating the Z80 member (`ref:
//!    MAME@7713cf7:src/devices/bus/neogeo/slot.cpp:252-259`).
//!
//! Provenance. The three emulators were read at the pinned revisions. No code or
//! comment text is copied. The community wiki page on Z80 banking, which MAME's
//! board notes and Geolith's reset comment name, was not re-read for this spec.

use top_state::pod_struct;

/// Bytes in the 18-bit bank space of the NEO-ZMC (quirk 3).
pub const BANK_SPACE: usize = 0x4_0000;
/// Z80 address of each window, in port order `$08..=$0B`.
pub const WINDOW_BASE: [u16; 4] = [0xf000, 0xe000, 0xc000, 0x8000];
/// Window size in bytes, in port order.
pub const WINDOW_SIZE: [usize; 4] = [0x800, 0x1000, 0x2000, 0x4000];
/// Usable bank bits, in port order (quirk 3).
pub const BANK_BITS: [u32; 4] = [7, 6, 5, 4];

/// The four NEO-ZMC bank numbers, in the order of the select ports
/// `$08..=$0B` (window 0 is the 2 KiB window at `$F000`).
///
/// The state is the numbers, never the derived addresses (quirk 10). The
/// reset mapping is linear (quirk 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Z80Banks {
    banks: [u8; 4],
}

pod_struct!(Z80Banks { 1 => banks: [u8; 4] });

impl Default for Z80Banks {
    fn default() -> Self {
        Self::linear()
    }
}

impl Z80Banks {
    /// The reset mapping: each window shows M1 at its own Z80 address.
    #[must_use]
    pub const fn linear() -> Self {
        Self {
            banks: [30, 14, 6, 2],
        }
    }

    #[must_use]
    pub const fn banks(self) -> [u8; 4] {
        self.banks
    }

    /// Whether every number fits its window's bank width.
    #[must_use]
    pub const fn valid(self) -> bool {
        let mut i = 0;
        while i < 4 {
            if self.banks[i] >= 1 << BANK_BITS[i] {
                return false;
            }
            i += 1;
        }
        true
    }

    /// A read of I/O port `$08..=$0B` with the full 16-bit address selects the
    /// bank from the high address byte (quirk 1). Other ports select nothing
    /// (quirk 7). Returns whether a window changed.
    pub fn select(&mut self, port: u16) -> bool {
        let [high, low] = port.to_be_bytes();
        if !(0x08..=0x0b).contains(&low) {
            return false;
        }
        let window = usize::from(low - 8);
        let bank = high & ((1u8 << BANK_BITS[window]) - 1);
        let changed = self.banks[window] != bank;
        self.banks[window] = bank;
        changed
    }

    /// One byte of the cartridge M1 behind a Z80 address `$0000..=$F7FF`.
    /// The fixed window reads M1 from offset 0 (quirk 8: the board ROM choice
    /// is the caller's). Banked reads wrap by the M1 size as MAME does
    /// (quirk 6). An absent M1 reads zero.
    #[must_use]
    pub fn read_m1(self, m1: &[u8], address: u16) -> u8 {
        self.m1_offset(m1.len(), address).map_or(0, |i| m1[i])
    }

    /// Physical byte selected after both the ZMC mask and the ROM wrap.
    #[must_use]
    pub fn m1_offset(self, len: usize, address: u16) -> Option<usize> {
        if len == 0 {
            return None;
        }
        let offset = if address < 0x8000 {
            usize::from(address)
        } else {
            let window = if address >= 0xf000 {
                0
            } else if address >= 0xe000 {
                1
            } else if address >= 0xc000 {
                2
            } else {
                3
            };
            let size = WINDOW_SIZE[window];
            let within = usize::from(address - WINDOW_BASE[window]);
            (usize::from(self.banks[window]) * size + within) & (BANK_SPACE - 1)
        };
        Some(if len.is_power_of_two() {
            offset & (len - 1)
        } else {
            offset % len
        })
    }
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation)] // Fixture bytes are patterns, not values.
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn m1(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i >> 8) as u8 ^ (i as u8)).collect()
    }

    #[test]
    fn reset_mapping_is_linear_for_a_64_kib_program() {
        let m1 = m1(0x1_0000);
        let banks = Z80Banks::linear();
        for address in [
            0x0000u16, 0x7fff, 0x8000, 0xbfff, 0xc000, 0xdfff, 0xe000, 0xefff, 0xf000, 0xf7ff,
        ] {
            assert_eq!(
                banks.read_m1(&m1, address),
                m1[usize::from(address)],
                "{address:#x}"
            );
        }
    }

    #[test]
    fn the_high_port_byte_selects_the_bank_and_masks_by_window_width() {
        let m1 = m1(0x4_0000);
        let mut banks = Z80Banks::linear();
        // IN A,(0B) with A = 5: the 16 KiB window shows M1 at 5 * 16 KiB.
        assert!(banks.select(0x050b));
        assert_eq!(banks.read_m1(&m1, 0x8000), m1[5 * 0x4000]);
        assert_eq!(banks.read_m1(&m1, 0xbfff), m1[5 * 0x4000 + 0x3fff]);
        // Only four bits count for the 16 KiB window: 0x15 selects 5 again.
        assert!(!banks.select(0x150b));
        // Port 0A: 8 KiB, five bits.
        assert!(banks.select(0x3f0a));
        assert_eq!(banks.banks()[2], 0x1f);
        assert_eq!(banks.read_m1(&m1, 0xc000), m1[0x1f * 0x2000]);
        // Port 09: 4 KiB, six bits. Port 08: 2 KiB, seven bits.
        banks.select(0xff09);
        banks.select(0xff08);
        assert_eq!(banks.banks(), [0x7f, 0x3f, 0x1f, 5]);
        assert!(banks.valid());
        assert_eq!(banks.read_m1(&m1, 0xf000), m1[0x7f * 0x800]);
        assert_eq!(banks.read_m1(&m1, 0xe000), m1[0x3f * 0x1000]);
    }

    #[test]
    fn only_the_four_select_ports_change_a_bank() {
        let mut banks = Z80Banks::linear();
        for low in [0x00u16, 0x04, 0x0c, 0x18, 0x1b, 0x28, 0x4a, 0xff] {
            assert!(!banks.select(0x0100 | low), "{low:#x}");
        }
        assert_eq!(banks, Z80Banks::linear());
    }

    #[test]
    fn bank_addresses_wrap_by_the_m1_size() {
        let m1 = m1(0x2_0000);
        let mut banks = Z80Banks::linear();
        banks.select(0x0f0b); // bank 15 of 16 KiB = 0x3c000, wraps to 0x1c000.
        assert_eq!(banks.read_m1(&m1, 0x8000), m1[0x1_c000]);
        let odd = m1_len_not_power_of_two();
        banks.select(0x0f0b);
        assert_eq!(banks.read_m1(&odd, 0x8000), odd[0x3c000 % odd.len()]);
        assert_eq!(banks.read_m1(&[], 0x8000), 0);
    }

    fn m1_len_not_power_of_two() -> Vec<u8> {
        m1(0x3_0000)
    }

    #[test]
    fn a_restored_bank_wider_than_its_window_is_invalid() {
        let mut banks = Z80Banks::linear();
        banks.banks[3] = 16;
        assert!(!banks.valid());
    }
}
