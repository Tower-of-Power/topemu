// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES / MVS cartridge: how the console sees the regions (S-NG-CART, part 4).
//!
//! This is a specification module. It holds no code yet. I-NG-CART1 implements
//! it in `top-cart::neogeo`. The regions and load operations are in
//! `top-content::neogeo::layout`. The Z80 side is in [`z80_banking`] and the
//! sample buses are in [`pcm_buses`]. Protection and encryption recipes
//! (S-NG-PROT) are in [`protection`].
//!
//! # Used in
//!
//! The Neo Geo AES console and the MVS boards of one, two, four and six slots.
//! A cartridge is the same on both. What differs per console is which slot is
//! active and the BIOS side of the vector overlay (S-NG-SYS, S-NG-MVS).
//!
//! # Overview
//!
//! The 68000 sees the P region through two windows, a fixed one and a banked
//! one. The Z80 sees M1 through four banked windows. The YM2610 sees V through
//! two 24-bit buses. The LSPC2 reads C and S directly. A plain cartridge has no
//! logic of its own for P. The bank latch is a few gates on the PROG board. The
//! Z80 banking is the NEO-ZMC logic on the CHA board \[1]\[2].
//!
//! # Register / port map (68000 side)
//!
//! ```text
//! Address                Access   Function
//! $000000..$0FFFFF       read     fixed P window (first 1 MiB of P). The first $80 bytes
//!                                 can show the BIOS vectors (S-NG-SYS)
//! $200000..$2FFFFF       read     banked P window (1 MiB, bank chosen below)
//! $2FFFF0..$2FFFFF       write    P bank register (any address in these 16 bytes)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Windows.** The fixed window maps P offset 0 to `$0FFFFF`. The banked
//!    window shows 1 MiB of P starting at `$100000 + 1 MiB * bank`. P offset
//!    `$100000` is therefore bank 0 and the banked window never shows the
//!    first MiB at a non-zero bank. With bank latch values `0..=7`, P is at
//!    most 9 MiB, which matches the largest catalogue entry (`$900000`) \[3]\[4]\[5].
//!    Confidence `consensus` (MAME, Geolith, `FBNeo`).
//! 2. **Which register bits.** The bank number is the low three bits of the
//!    written value. The register decodes the whole 16-byte range
//!    `$2FFFF0..$2FFFFF` with no sub-decode. Confidence `consensus` for the
//!    range and the three bits \[3]\[4]\[5].
//! 3. **Reset and power-on.** With a P larger than 1 MiB, the banked window shows
//!    bank 0 (offset `$100000`). With a P of 1 MiB or less, the banked window
//!    shows P offset 0 (a second view of the fixed window). Confidence
//!    `consensus` (MAME and Geolith and `FBNeo` set the same initial base)
//!    \[3]\[4]\[5]. Whether a reset clears the latch is observed divergence: MAME
//!    has no reset hook for it and keeps the value, Geolith's reset path
//!    clears it and `FBNeo`'s reset zeroes its bank variable \[3]\[4]\[5].
//!    `single-source` for each; the hardware answer is U-2419.
//! 4. **Bank beyond the P data.** A bank is mapped only when `(bank + 1) MiB`
//!    is below the P size; otherwise the window falls back to bank 0. MAME
//!    tests exactly this, so for P of exactly 3 MiB banks 0 and 1 are valid
//!    and 2 to 7 give bank 0 (a partly-present bank, such as bank 1 of a
//!    2.5 MiB P, is still mapped). `FBNeo` does the same \[3]\[5]. Geolith masks the
//!    value with a mask from the bank count and therefore maps some invalid
//!    values to valid banks (3 MiB P: value 3 gives bank 1) \[4]. Contract:
//!    MAME (the cartridge reference), `consensus (MAME, FBNeo)`; the Geolith
//!    difference is recorded. Boards with a larger or different latch (PVC,
//!    SMA, KOF98 overlay, the P transform sets) are S-NG-PROT.
//! 5. **P of 1 MiB or less ignores the register.** MAME leaves the window at
//!    offset 0 and does not accept a non-zero bank when P is at most 1 MiB \[3].
//!    `FBNeo` maps the window to the P data directly and has no latch for these
//!    sizes \[5]. Geolith's mask is zero and it computes `$100000` for any value,
//!    which is outside a 1 MiB P \[4]. Contract: MAME, `single-source (MAME)`,
//!    with U-2418 for what a real board reads there.
//! 6. **Byte and word writes.** MAME's handler takes the full 16-bit data with no
//!    byte-lane information and uses `value & 7`. Geolith and `FBNeo` accept a
//!    byte write to any address in the range and use the byte value, whatever
//!    the address parity \[3]\[4]\[5]. Contract: a write of any width latches
//!    `value & 7`, where `value` is the 16-bit word for a word write and the
//!    written byte for a byte write at either address parity. Confidence
//!    `consensus (Geolith, FBNeo)` for the byte path and `single-source (MAME)`
//!    for the word path. Whether the hardware latch sees D0..D2 of the low lane
//!    only, so that even-address byte writes would not latch, is U-2419.
//! 7. **P region size and wrap in the fixed window.** The fixed window reads the
//!    zero fill beyond the loaded P data (layout quirk 3). `FBNeo` mirrors the
//!    data. Contract: MAME. U-2418.
//! 8. **Cartridge RAM windows.** Some titles have cartridge RAM or I/O in the
//!    banked window (for example `$200000..$201FFF` or `$2FE000..$2FFFFF`).
//!    That is device behaviour for S-NG-PROT and S-NG-MVS, not this spec. The
//!    bank latch rule above applies only where no device claims the address.
//! 9. **Slot change.** Switching the active MVS slot replaces P, C, S, M1 and
//!    V together and resets the bank state and the Z80 banks (S-NG-MVS settles
//!    what resets). This spec states only that every region is per slot.
//! 10. **C and S are not windowed.** They are read by the LSPC2 through its own
//!     address latches, so the 68000 has no view of C or S through this
//!     interface. S-NG-AV settles the fetch timing.
//!
//! # Region to bus map
//!
//! ```text
//! Region  Reader         Address space seen by the reader
//! P       68000          24-bit, two windows (above)
//! S       LSPC2          tile code * 32 (12 bits, plus fix-bank bits on some boards)
//! M1      Z80            16-bit, 32 KiB fixed + four banked windows (z80_banking)
//! VA      YM2610 ADPCM-A 24-bit logical byte address (pcm_buses)
//! VB      YM2610 ADPCM-B 24-bit logical byte address (pcm_buses)
//! C       LSPC2          tile code * 128 (20 bits)
//! ```
//!
//! # Known unknowns
//!
//! - U-2418: reads past the loaded P data, and for P at most 1 MiB.
//! - U-2419: bank latch reset value, byte-lane and width of the latch write.
//!
//! # References
//!
//! 1. MAME board notes: CHA and PROG split and chip functions (`ref:
//!    MAME@7713cf7:src/mame/snk/neogeo.cpp:185-212`). `single-source (MAME)`
//!    quoting the community wiki (not re-read).
//! 2. Board list (MVS CHA and PROG names, `neogeo.cpp:214-262`), used only for
//!    the region-to-board split.
//! 3. MAME banked window (`ref: MAME@7713cf7:src/mame/snk/neogeo.cpp:1141-1160`
//!    register, `:1300-1311` initial base, `:1392-1420` slot setup, `:1412-1413`
//!    window and register range).
//! 4. Geolith banked window (`ref: Geolith@b165a0d:src/geo_m68k.c:196-215`
//!    default board, `:1280-1296` reset, `:1471-1479` mask).
//! 5. `FBNeo` banked window (`ref:
//!    FBNeo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:982-999` register,
//!    `:1032-1052` handlers, `:1205-1241` mapping).
//!
//! Provenance. The three emulators were read at the pinned revisions of
//! `docs/process/CLEAN-ROOM.md`. No code is copied. The 3-bit latch width and
//! the 9 MiB maximum agree with the catalogue facts of the layout module.

pub mod pcm_buses;
pub mod protection;
pub mod z80_banking;
