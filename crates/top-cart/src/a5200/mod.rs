// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 cartridge boards and media identification.
//!
//! ## Used in
//!
//! Atari 5200 cartridge slot on the original and universal four-port and
//! universal two-port consoles. The motherboard provides two 16 KiB cartridge
//! selects for the read/write aperture at `$4000–$BFFF`. The cart decides
//! which addresses drive ROM and which accesses switch banks. (Official board
//! schematics and period board analysis \[1\].)
//!
//! ## Overview
//!
//! The supported PCB families are unbanked ROM, Bounty Bob and SuperCart.
//! CART type IDs describe PCB wiring and, for Bounty Bob, the file layout.
//! The CPU reads the BIOS boot trailer through the mapper. There is no separate
//! 400/800-style control page. `fact_table.tsv` beside this header records
//! locally measured SHA-1 and independently attributed media facts, in the
//! original payload order. (Consensus \[1\]\[2\]\[3\]\[4\].)
//!
//! ## Register / port map
//!
//! Sizes are payload sizes. Offsets refer to those payload bytes, after removing
//! a recognized transport wrapper. Unmapped portions of the cartridge window
//! leave the board's data bus undriven. See quirk 1 for the lower fixed-ROM
//! window. (Consensus for type IDs and the upper mappings \[2\]\[3\].)
//!
//! ```text
//! Type  Size     Mapping in the 5200 cartridge aperture
//!  20     4 KiB  4 KiB ROM repeated at 8000, 9000, A000, B000
//!  19     8 KiB  8 KiB ROM at 8000 and A000
//!  16    16 KiB  one chip, contiguous 16 KiB ROM at 8000–BFFF
//!   6    16 KiB  two chips, first 8 KiB repeated at 4000 and 6000,
//!                second 8 KiB repeated at 8000 and A000
//!   4    32 KiB  one contiguous 32 KiB ROM at 4000–BFFF
//!   7    40 KiB  4000–4FFF bank 0–3 from offsets 0000–3FFF,
//!                5000–5FFF bank 0–3 from offsets 4000–7FFF,
//!                8000–BFFF repeats the 8 KiB at offset 8000
//! 159    40 KiB  same wiring as 7, fixed 8 KiB begins at offset 0000,
//!                first bank group at 2000, second bank group at 6000
//!  71    64 KiB  SuperCart, 2 × 32 KiB, bank selected for 4000–BFFF
//!  72   128 KiB  SuperCart, 4 × 32 KiB
//!  73   256 KiB  SuperCart, 8 × 32 KiB
//!  74   512 KiB  SuperCart, 16 × 32 KiB
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Fixed ROM selects.** For types 16, 19 and 20, the upper 16 KiB is the
//!    canonical ROM placement. Altirra and MAME mirror that placement at
//!    `$4000–$7FFF`, while Atari800's documented fixed map populates only
//!    `$8000–$BFFF`. Use the Altirra/MAME mirror pending physical board
//!    verification. Type 6 differs at `$6000–$9FFF` from the one-chip map.
//!    Fixed carts ignore writes. (Consensus Altirra/MAME \[2\]\[3\]\[4\],
//!    U-1952.)
//! 2. **Bounty Bob.** The two 4 KiB bank windows begin at `$4000` and
//!    `$5000`. Accesses at `$4FF6–$4FF9` select bank 0–3 in the first
//!    window, and `$5FF6–$5FF9` select bank 0–3 in the second. Real reads
//!    and writes switch banks, independent of write data. Both groups
//!    start at local bank 0 on cold reset. The fixed 8 KiB is mirrored over
//!    `$8000–$BFFF`. The range `$6000–$7FFF` is undriven. A hotspot read returns
//!    the byte from the old bank, and the next access observes the new one.
//!    Atari800 returns the post-switch byte and MAME returns `$FF`.
//!    Altirra's type 159 window mapping accounts for the moved fixed 8 KiB,
//!    while its hotspot read handler uses type 7 offsets. Treat both orders
//!    as the same board. Type 159 is Atari800's assigned ID. Altirra 4.40
//!    leaves its alternate header ID configurable. Take the pre-switch byte
//!    from the active logical bank in either order. Debug peeks leave bank
//!    state alone. (Consensus
//!    on windows and switching, single-source Altirra on the read ordering
//!    \[2\]\[3\]\[4\], U-1953.)
//! 3. **SuperCart.** One bank supplies the whole cartridge window. A read
//!    at `$BFC0–$BFCF` replaces bank bits 3:2 with address bits 3:2.
//!    A read at `$BFD0–$BFDF` replaces bank bits 1:0 with address bits
//!    3:2. A read at `$BFE0–$BFFF` sets every implemented bank bit and
//!    selects the last bank. Ignore select bits beyond the installed bank
//!    count. A read at a hotspot returns the byte in the newly selected bank.
//!    Altirra and Atari800 switch on writes as well, while MAME limits
//!    switching to reads. Follow Altirra for CPU writes and leave bank state
//!    untouched on a debug peek. Altirra initializes to bank 0 and MAME
//!    initializes to the last bank. Use bank 0 before the first access.
//!    Boot reads in the final 32 bytes select the last bank automatically,
//!    including the very first such read. The board designer describes
//!    this boot selection for the 32 KiB bank mode. (Consensus for read
//!    hotspots \[2\]\[3\]\[4\]\[8\], single-source Altirra for bank-0
//!    power-on \[3\], U-1953.)
//! 4. **Transport and precedence.** The resolver receives one selected,
//!    uncompressed input member in the Atari 5200 family. A recognizable
//!    CART envelope begins with ASCII `CART`, has 16 bytes of header, and
//!    presents the remaining bytes as payload. Compute the SHA-1 over that
//!    payload or over the whole raw input. Preserve Bounty Bob file order
//!    during hashing, and keep each dump order's hash and type distinct.
//!    A raw image receives no byte-swapping, mirroring, padding or truncation.
//!    Select a size-compatible explicit type override first, then a size-
//!    compatible concrete scheme from the exact payload SHA-1, then a
//!    validated CART header, then the heuristic below. A lookup row with
//!    unresolved wiring contributes metadata only. An invalid override is
//!    an error. When multiple candidates remain, report typed ambiguity
//!    with their IDs and payload size. A length outside supported shapes
//!    yields an unsupported-size error. (TopEmu policy from issue #466,
//!    container layout consensus \[2\]\[3\].)
//! 5. **Validate CART independently of payload identity.** Offsets 4–7 contain
//!    a big-endian unsigned type ID and 8–11 a big-endian unsigned checksum.
//!    The checksum is the sum of all unsigned payload bytes reduced to 32
//!    bits. Bytes 12–15 are reserved and should be zero. A header can supply
//!    its scheme only with valid magic, a complete header, zero reserved
//!    bytes, a supported 5200 ID, exact payload length and matching checksum.
//!    A rejected header contributes no mapper evidence. Report the reason
//!    if an override, exact match or heuristic accepts the payload anyway.
//!    A recognizable but truncated envelope is a format error. File
//!    extension alone never establishes the scheme. (Consensus \[2\]\[3\]
//!    for layout and checksum, strict validation is TopEmu policy.)
//! 6. **Raw-image heuristic.** Within the 5200 family, the available size
//!    identifies one candidate for 4, 8 and 32 KiB or 64, 128, 256 and
//!    512 KiB. At 16 KiB, read the boot vector from the last two payload
//!    bytes. Compare the candidate maps using up to 256 sequential bytes at
//!    the entry, decoded on NMOS 6502 instruction boundaries. Look for
//!    absolute and absolute-indexed stores into canonical GTIA
//!    `$C000–$C01F`, POKEY `$E800–$E80F`, ANTIC `$D400–$D40F`, or
//!    BIOS RAM vectors `$0200–$020D`. Favor one candidate only when it has
//!    more than four matches and more than twice the other's count.
//!    Without that evidence, inspect candidate address use. Count apparent
//!    absolute JMP and JSR operands in the four successive 8 KiB windows
//!    of cartridge space, excluding the boot trailer. A 2:1 imbalance in
//!    both window pairs that would alias supports one-chip for pairs
//!    (0, 2) and (1, 3), or two-chip for pairs (0, 1) and (2, 3).
//!    If the evidence supports both or neither, report both candidates.
//!    At 40 KiB, inspect the boot trailer at the end of the fixed extent
//!    for each layout (payload offsets `$9FE8` or `$1FE8`). Require a
//!    plausible screen-code title/year or diagnostic marker and an entry
//!    vector to a mapped ROM byte. Select a layout only if exactly one
//!    passes, otherwise report types 7 and 159. These tests are evidence
//!    for layout, never proof of a dump's hardware compatibility.
//!    (Single-source Altirra for the 16 KiB signals \[5\], TopEmu
//!    ambiguity policy and size shortlist \[2\]\[3\]\[5\]\[6\], U-1954.)
//! 7. **Facts and user input.** The digest is the lookup key. Mapper value,
//!    documented controller options, compatibility restrictions and keypad
//!    text each have their own provenance in the table. General title
//!    evidence is kept distinct from a measured SHA-1. BIOS restrictions
//!    name the firmware revision so replacing the board profile cannot
//!    mask incompatibility. Controls and labels are optional metadata.
//!    Preserve user input choices and use neutral keypad labels for unknown
//!    overlays. (TopEmu policy, with evidence in the table \[6\]\[7\],
//!    U-1954.)
//!
//! ## Board-facing interface
//!
//! [`resolve`] (feature `identify`) turns one input member into a scheme and
//! its payload. [`Cartridge::new`] mounts them. From then on the board sees
//! only [`Cartridge`] and never branches on [`Scheme`]:
//!
//! - [`Cartridge::read`]: a real CPU or ANTIC bus read of `$4000–$BFFF`,
//!   including hotspot side effects. `None` means the cart drives nothing.
//! - [`Cartridge::peek`]: the same byte without side effects, for debuggers.
//! - [`Cartridge::write`]: a real CPU write into the window.
//! - [`Cartridge::power_on`]: cold bank state.
//! - [`Cartridge::state`] and [`Cartridge::restore`]: the mapper state as one
//!   fixed-layout [`CartState`], embedded by the board in its savestate
//!   chunk. New schemes reuse its two bank registers, so neither the board
//!   nor its chunk layout changes when a scheme is added.
//! - [`Introspect`]: the bank behind an address and the hotspot list.
//!
//! A scheme known to the resolver and not yet mounted is refused by
//! [`Cartridge::new`] with [`CartridgeError::UnsupportedScheme`].
//!
//! ## Heuristic definitions
//!
//! Quirk 6 leaves three terms to the implementation. The stores counted are
//! `STA`, `STX` and `STY` absolute and `STA` absolute indexed. The boot
//! trailer is the last 24 bytes of the fixed extent. At 40 KiB a title and
//! year are plausible when all 20 mode 7 glyphs (the low six bits) are at
//! most `$3A`, at least four are letters or digits and both year glyphs are
//! digits. The diagnostic marker is `$FF` at `$BFFD`.
//!
//! ## Known unknowns
//!
//! - U-1952 — lower mirrors on physical fixed-cart variants.
//! - U-1953 — electrical hot-spot ordering and SuperCart cold state.
//! - U-1954 — per-dump mapper, controller and compatibility evidence gaps.
//!
//! ## References
//!
//! 1. Atari, *CX5200 Field Service Manual*, FD100127, June 1983 ECN #0036,
//!    board schematics in §2. Claus Buchholz, *Transporting Atari Computer
//!    Programs to the Atari 5200*, A.N.A.L.O.G. #15, January 1984, cartridge
//!    connector and monitor sections.
//!    <https://www.atarimania.com/documents/Atari_5200_Field_Service_Manual.pdf>
//!    <https://atarimuseum.ctrl-alt-rees.com/videogames/consoles/5200/conv_to_5200.html>
//! 2. Atari800 at `c85992c782f0ba04133e437e7d676b9f409c9936`,
//!    `DOC/cart.txt:15-26,38-54,105-108,147-148,206-242,347-351,385-398,1141-1226,1897-1908`,
//!    `src/cartridge.c:492-565,1329-1428,1772-1813`, and
//!    `src/cartridge_info.c:197-205`.
//!    <https://github.com/atari800/atari800/tree/c85992c782f0ba04133e437e7d676b9f409c9936>
//! 3. Altirra 4.40 source release, `src/ATIO/source/cartridgetypes.cpp:21-52,103-106`,
//!    `src/ATIO/source/cartridgeimage.cpp:267-315`, and `src/Altirra/source/`
//!    `cartridge.cpp:224-252,446-453,594-618,992-1035,2170-2199,2705-2751,3254-3266,3867-3875,4018-4024`.
//!    <https://www.virtualdub.org/altirra.html>
//! 4. MAME at `83e7f7b5b91124bb5ce351468b944e8415277726`,
//!    `src/devices/bus/a800/cart/rom.cpp:154-209`,
//!    `bbsb.cpp:80-136`, `a5200_supercart.cpp:29-74` and
//!    `hash/a5200.xml:338-351` (CC0 software list).
//!    <https://github.com/mamedev/mame/tree/83e7f7b5b91124bb5ce351468b944e8415277726>
//! 5. Altirra 4.40, `src/Altirra/source/cartdetect.cpp:152-153,209-220,659-775`.
//! 6. *1Retro Docs*, Atari 5200 media specification, *Keys* and *Board*.
//!    <https://docs.1retro.com/specifications/media/atari-5200/>
//! 7. No-Intro Atari 5200 payload inventory, the pinned MAME software list
//!    and original publisher manuals identified by their source keys in
//!    `fact_table.tsv`.
//! 8. Bryan Edewaard, SuperCart 32 KiB bank mode, May 2005, designer account.
//!    <https://atariage.com/forums/topic/69649-5200-game-announcement-now-shipping/?do=findComment&comment=856153>

mod cart;
#[cfg(feature = "identify")]
mod facts;
#[cfg(feature = "identify")]
mod resolve;

pub use cart::{CartState, Cartridge, CartridgeError, Hotspot, Introspect, Window};
#[cfg(feature = "identify")]
pub use facts::{CATALOGUE_SCHEMA, Fact, facts, lookup_sha1};
#[cfg(feature = "identify")]
pub use resolve::{
    HeaderEvidence, HeaderRejection, Provenance, Resolution, ResolveError, needs_full_digest,
    resolve,
};

/// Atari 5200 cartridge wiring and, for Bounty Bob, the payload order.
/// Discriminants are the published CART type IDs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Scheme {
    Linear32 = 4,
    Linear16TwoChip = 6,
    BountyBob = 7,
    Linear16OneChip = 16,
    Linear8 = 19,
    Linear4 = 20,
    SuperCart64 = 71,
    SuperCart128 = 72,
    SuperCart256 = 73,
    SuperCart512 = 74,
    BountyBobFixedFirst = 159,
}

impl Scheme {
    #[must_use]
    pub const fn from_cart_type(id: u32) -> Option<Self> {
        Some(match id {
            4 => Self::Linear32,
            6 => Self::Linear16TwoChip,
            7 => Self::BountyBob,
            16 => Self::Linear16OneChip,
            19 => Self::Linear8,
            20 => Self::Linear4,
            71 => Self::SuperCart64,
            72 => Self::SuperCart128,
            73 => Self::SuperCart256,
            74 => Self::SuperCart512,
            159 => Self::BountyBobFixedFirst,
            _ => return None,
        })
    }

    #[must_use]
    pub const fn cart_type(self) -> u32 {
        self as u32
    }

    #[must_use]
    pub const fn payload_len(self) -> usize {
        1024 * match self {
            Self::Linear4 => 4,
            Self::Linear8 => 8,
            Self::Linear16OneChip | Self::Linear16TwoChip => 16,
            Self::Linear32 => 32,
            Self::BountyBob | Self::BountyBobFixedFirst => 40,
            Self::SuperCart64 => 64,
            Self::SuperCart128 => 128,
            Self::SuperCart256 => 256,
            Self::SuperCart512 => 512,
        }
    }

    /// The byte driven by a fixed ROM at this CPU address, expressed as
    /// a payload offset. Banked schemes require mapper state. Boards use
    /// [`Cartridge`] instead.
    #[must_use]
    pub(crate) const fn linear_offset(self, address: u16) -> Option<usize> {
        if address < 0x4000 || address >= 0xc000 {
            return None;
        }
        let offset = match self {
            Self::Linear4 => address & 0x0fff,
            Self::Linear8 => address & 0x1fff,
            Self::Linear16OneChip => address & 0x3fff,
            Self::Linear16TwoChip => (address & 0x1fff) | ((address & 0x8000) >> 2),
            Self::Linear32 => address - 0x4000,
            _ => return None,
        };
        Some(offset as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::Scheme;

    #[test]
    fn linear_windows_and_boot_vector_offsets() {
        for (scheme, windows) in [
            (Scheme::Linear4, [0, 0, 0, 0]),
            (Scheme::Linear8, [0, 0, 0, 0]),
            (Scheme::Linear16OneChip, [0, 0x2000, 0, 0x2000]),
            (Scheme::Linear16TwoChip, [0, 0, 0x2000, 0x2000]),
            (Scheme::Linear32, [0, 0x2000, 0x4000, 0x6000]),
        ] {
            assert_eq!(Scheme::from_cart_type(scheme.cart_type()), Some(scheme));
            assert_eq!(scheme.linear_offset(0x3fff), None);
            assert_eq!(scheme.linear_offset(0xc000), None);
            for (base, offset) in [0x4000, 0x6000, 0x8000, 0xa000].into_iter().zip(windows) {
                assert_eq!(scheme.linear_offset(base), Some(offset));
            }
            assert_eq!(scheme.linear_offset(0xbffe), Some(scheme.payload_len() - 2));
            assert_eq!(scheme.linear_offset(0xbfff), Some(scheme.payload_len() - 1));
        }
        assert_eq!(Scheme::Linear4.linear_offset(0x5000), Some(0));
        assert_eq!(Scheme::BountyBob.linear_offset(0x4000), None);
    }
}
