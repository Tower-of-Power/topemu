// SPDX-License-Identifier: MPL-2.0
//! Mega Drive two-game cartridge that changes ROM on reset — Codemasters `SR16V7-2`.
//!
//! # Used in
//!
//! The one cartridge known on this board: the two `Codemasters2In1` rows of
//! `docs/specs/md/board-profiles.csv`.
//!
//! # Overview
//!
//! Two complete game ROMs share the cartridge edge. A flip-flop enables one of
//! them, and the console's reset line toggles it. The player changes game with
//! the reset button. The board has no register and no save.
//!
//! # Register / port map
//!
//! ```text
//! CPU address     | Access | Chip
//! $000000-$3FFFFF | R      | the enabled ROM, from its first byte
//! $000000-$3FFFFF | W      | no effect
//! ```
//!
//! The image is the two chips one after the other, in the order 512 KiB, 1 MiB.
//! `Mapper::Codemasters2In1::split` is the size of the first.
//!
//! # Behaviour and quirks
//!
//! 1. **Parts.** The physical inspection lists a 512 KiB ROM, a 1 MiB ROM, a 7400
//!    and a 7474, and describes a reset-triggered toggle of the ROM enables \[1]
//!    (`hw-measured`).
//! 2. **Reset.** Every console reset enables the other chip (from item 1). A
//!    program cannot see or change the selection.
//! 3. **Power-on.** The model starts with the first chip. The 7474 has no
//!    documented power-on state, so this is a project choice ([U-3631]).
//! 4. **Past the end of a chip** nothing answers in the model. The real chips
//!    may repeat ([U-3631]).
//!
//! The board is chosen only by explicit board data. One chip on its own is an
//! ordinary linear cartridge, and the profile table never selects this board.
//!
//! # Known unknowns
//!
//! - [U-3631] — power-on selection and address decode.
//!
//! # References
//!
//! 1. `RetroShock`, *Mega Drive / Genesis PCB Preservation Project*, entry `2in1fdcs` | <http://retroshock.bplaced.net/downloads/megadriv.xml> | `hw-measured`
//!
//! [U-3631]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3631-md-codemasters-pair-power-on.md

/// Offset in the image for a CPU address, or `None` past the first chip's end.
/// The caller bounds the second chip by the length of the image.
pub(crate) fn rom_index(split: u32, second: bool, addr: u32) -> Option<u32> {
    if second {
        split.checked_add(addr)
    } else {
        (addr < split).then_some(addr)
    }
}

/// The first chip is a whole ROM part that fits the cartridge window.
pub(crate) fn valid_split(split: u32) -> bool {
    split.is_power_of_two() && (0x200..=0x20_0000).contains(&split)
}
