// SPDX-License-Identifier: MPL-2.0
//! MVS cartridge slots: the slot-switch contract of the multi-slot boards
//! (MV-2F, MV-4F, MV-6F and their first-generation siblings), the two LED
//! displays and the EL marquee.
//!
//! This is the slot part of the S-NG-MVS specification (issue #845, plan M-NG
//! phase 1), together with the display and slot-selector state model added by
//! I-NG-SLOTS1 (#927). What a cartridge region is and how each
//! one is addressed is S-NG-CART (`top-cart::neogeo`, quirk 9 there defers
//! "what resets on a slot change" to this header). The slot-count sense bits
//! and the empty-slot open bus are S-NG-SYS ([`super::board`], quirks 9 and
//! 19, U-2408 and U-2401).
//!
//! # Used in
//!
//! Slot select: the MVS boards with two (MV-2B, MV-2F), four (MV-4, MV-4F) and
//! six (MV-6, MV-6F) slots. The single-slot boards decode the same register
//! but have only slot 0. The AES has no slot select: MAME leaves the address
//! unmapped there and Geolith treats it as a mirror of the controller-select
//! register. \[1]\[6]
//!
//! LED displays (two 2-digit seven-segment displays): MV-1, MV-1F, MV-2B,
//! MV-2F, MV-4, MV-4F and MV-6. EL marquee (one lamp per slot): the
//! multi-slot boards only. MV-1FZ and later single-slot boards have neither
//! (MAME board table and its three MVS machine classes). \[1]
//!
//! # Overview
//!
//! Each slot holds a whole cartridge (its CHA and PROG boards). One slot is
//! **active**: the 68000 sees that cartridge's P ROM and devices, the LSPC
//! fetches its C and S, the YM2610 reads its V, and the Z80 runs its M1. The
//! board-side parts (BIOS, SM1, SFIX, L0, work RAM, backup RAM, palette, VRAM,
//! the system latch) are shared by all slots. The BIOS selects the active
//! slot by writing its index to `380021`; it runs from the BIOS ROM while it
//! does, so the change does not pull code from under it. On the multi-slot
//! boards the two "select" bits of status B (bit 1 and bit 3) are the
//! operator's next-game and previous-game buttons (MAME's multi-slot input
//! port; Geolith's comment that select picks the slot on MVS; the MVS edge
//! connector's "sel up" and "sel down" pins), consensus. \[1]\[6]\[7]
//!
//! # Register / port map
//!
//! ```text
//! Address   Dir    Function                                                          Source
//! 380021    write  active slot: data = slot index (0 = first slot)                   consensus on address; data rule quirk 1
//! 380031    write  display strobes: a 1→0 change of bit 3 loads the EL marquee,      MAME (quirk 8)
//!                  of bit 4 LED display 1, of bit 5 LED display 2
//! 380041    write  display data latch                                                MAME, `FBNeo` (quirk 8)
//! 380000    read   status B bit 1 / bit 3: next game / previous game (active low)     consensus (multi-slot boards)
//! ```
//!
//! # Slot-switch contract
//!
//! Effective at the instant of the write to `380021` (MAME switches inside
//! the write; `FBNeo` first brings the Z80 up to that instant). The order of a
//! switch against other events in the same time unit is the M-NG family ADR's
//! (the plan lists slot switch in its tie set). \[1]\[8]\[10]
//!
//! ```text
//! Part                          After the switch                                          Confidence
//! Vector overlay (000000-7F)    latch Q1 unchanged; with Q1 = cartridge, the new slot's     consensus (MAME, FBNeo)
//!                               first 128 bytes
//! P fixed and banked windows    new slot's P                                               consensus
//! P bank latch                  reset to the default window (second MiB when P > 1 MiB,    consensus of the references (MAME, FBNeo); see quirk 3
//!                               else the first)
//! Cartridge devices             new slot's protection chips, cartridge RAM and ports;      consensus (MAME, FBNeo)
//!                               the old slot's devices keep their state
//! C and S (LSPC fetch)          new slot's C and S; board SFIX unchanged                   consensus
//! Fix and Z80 ROM source (Q5)   latch Q5 unchanged (FBNeo); MAME switches the Z80 low      divergence, quirk 4
//!                               32 KiB to the cartridge M1 whatever Q5 says
//! M1 and Z80 banks              new slot's M1; the four bank windows back to the linear     consensus (MAME, FBNeo)
//!                               start (S-NG-CART U-2416)
//! Z80 CPU                       reset (MAME); not reset, bus request released (FBNeo)       divergence, quirk 5
//! YM2610                        reset (MAME); not reset (FBNeo); V buses read the new V     divergence, quirk 5
//! Board RAM, palette, VRAM,     unchanged                                                  consensus
//!   latch, LSPC registers
//! ```
//!
//! \[1]\[8]\[9]
//!
//! # Behaviour and quirks
//!
//! 1. **Slot index decode.** MAME selects slot `data` when that slot is
//!    fitted to the board (its slot array has six entries, so values 6 and
//!    above are outside what it guards) and ignores the write otherwise.
//!    `FBNeo` selects slot 0 for any value at or above its slot count. Neither
//!    masks the data to three bits. Adopted: MAME (board reference): a value
//!    below the board's slot count selects that slot; any other value is
//!    ignored. Which data bits the hardware decodes is not known. [U-2455]
//!    \[1]\[8]
//! 2. **Same slot.** A write naming the active slot changes nothing (MAME
//!    returns early; `FBNeo` re-maps the same cartridge, which also resets the
//!    bank and Z80 windows). Adopted: MAME. [U-2455] \[1]\[8]
//! 3. **Per-cartridge latches.** The P bank latch is on the PROG board and the
//!    Z80 bank registers on the CHA board (S-NG-CART), so on the hardware each
//!    cartridge would keep its own values across a switch. MAME and `FBNeo`
//!    instead reset both to the start state on every switch, and MAME calls
//!    its Z80 start banks "a hack". Adopted: the reset (references), recorded
//!    with the physical argument as the research lead. [U-2455] \[1]\[8]\[9]
//! 4. **Z80 ROM source after a switch.** MAME's audio set-up re-selects the
//!    cartridge M1 for the Z80's low 32 KiB on every switch without changing
//!    latch Q5, so the Z80 and the fix layer can disagree until the BIOS next
//!    writes Q5. `FBNeo` keeps the Q5 selection. Adopted: MAME (board
//!    reference), `single-source (MAME)`. The BIOS normally writes Q5 after a
//!    switch (oracle task). [U-2455] [U-2414] \[1]\[8]
//! 5. **Z80 and YM2610 reset.** MAME resets the Z80 and the YM2610 on every
//!    switch (its comment asks whether one game needs the Z80 reset). `FBNeo`
//!    resets neither; it holds the Z80 with bus request while an empty slot is
//!    active. Adopted: MAME. A Z80 reset here follows the same rules as a
//!    board reset of the Z80 (S-NG-SYS quirk 10: NMI disabled, latches
//!    cleared). [U-2455] \[1]\[8]
//! 6. **Empty slot.** MAME maps an all-ones image for P (the BIOS then finds
//!    no header) and its empty sprite and fix regions; `FBNeo` keeps only the
//!    vector table and holds the Z80. Adopted: all ones for every cartridge
//!    region of an empty slot (MAME; S-NG-SYS quirk 19). [U-2455] [U-2401]
//!    \[1]\[8]
//! 7. **Emulator-only side effects.** `FBNeo` clears VRAM words `7500`–`75FF`
//!    on a switch to keep its fix renderer consistent; that is a host-side
//!    workaround, not hardware behaviour, and is not adopted. MAME decrypts a
//!    fixed (non-loadable) cartridge on first selection; decryption is a
//!    load-time transform in `TopEmu` (plan D6). \[1]\[8]
//! 8. **LED displays and EL marquee.** `380041` latches a data byte. Writing
//!    `380031` acts on bits that go from 1 to 0 relative to the previous
//!    write (MAME): bit 4 loads display 1 and bit 5 display 2 with the
//!    complement of the data byte, high nibble on the left digit and low
//!    nibble on the right; bit 3 loads the marquee with the complement of
//!    data bits 2..0, lighting the lamp of that slot (values 6 and 7 light
//!    none). The digit decoder shows 0–9 for nibble values 0–9, five
//!    decoder-specific shapes for 10–14 and blank for 15 (MAME's segment
//!    table; `single-source`). `FBNeo` stores the complemented data and leaves
//!    its strobe handling commented out; Geolith ignores both registers.
//!    Adopted: MAME. Displays and lamps are outputs only: they never feed
//!    back into the machine, and their state is observable, savestated
//!    mutable state. Which display the BIOS uses for which credit count is
//!    BIOS behaviour. [U-2456] \[1]\[8]
//! 9. **Power-on of the displays.** MAME starts the strobe and data latches at
//!    zero and the display values at zero (so the digits show 0 until the
//!    BIOS loads them); the hardware's power-on state is not known. [U-2456]
//!    \[1]
//! 10. **State contracts (plan D8).** The ordered slot manifest (which
//!     cartridge is in which slot, empty slots included) is immutable
//!     compatibility state. The active slot, every cartridge's own device
//!     state, the display latches and the lamp state are mutable state. A
//!     savestate taken between the `380021` write and the BIOS's next latch
//!     writes restores the same mixed state (quirk 4), never a re-derived
//!     one. \[4]
//!
//! # Known unknowns
//!
//! - [U-2455] — Slot switch side effects
//! - [U-2456] — LED displays and EL marquee
//!
//! # References
//!
//! Pinned revisions are those in `docs/process/CLEAN-ROOM.md` (Neo Geo AES /
//! MVS cartridge row). Citations name behaviour; nothing is copied.
//!
//! 1. MAME `src/mame/snk/neogeo.cpp` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.cpp`:
//!    board tables 63–87 and 150–170, edge pinout 457–493, AES output decode
//!    929–946, slot, strobe and data registers 976–999, bank select 1141–1160,
//!    display decode 1169–1216, per-slot set-up 1300–1390, slot switch
//!    1392–1546, machine start 1607–1634, state reload 1642–1650, multi-slot
//!    input port 1862–1876, board machines 2013–2108.
//! 2. MAME `src/mame/snk/neogeo.h` — `ref: mame@7713cf7196a5f412c206117ce2c0d01320e5379f:src/mame/snk/neogeo.h:75,179`
//!    (six-entry slot array).
//! 3. S-NG-SYS, [`super::board`]: quirks 9, 10, 12, 19; U-2401, U-2408, U-2414.
//! 4. M-NG plan r2, decision D8 and the I-NG-SLOTS1 gate:
//!    <https://plans.paulo.dev/p/m-ng-neo-geo-aes-mvs-b5b38b21>.
//! 5. `docs/process/CLEAN-ROOM.md`, "Existing emulators are the baseline".
//! 6. Geolith `src/geo_m68k.c` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:src/geo_m68k.c:1007-1026`
//!    (controller select, slot register as an AES mirror, display registers
//!    ignored).
//! 7. Geolith `libretro/libretro.c` — `ref: Geolith@b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43:libretro/libretro.c:340-349`
//!    (select buttons pick the slot on MVS).
//! 8. `FBNeo` `src/burn/drv/neogeo/neo_run.cpp` — `ref: FBNeo@c6e0c6995e71524e90757740645c857257cefd44:src/burn/drv/neogeo/neo_run.cpp`:
//!    slot switch 1159–1286, slot and display writes 2130–2165.
//! 9. S-NG-CART, `crates/top-cart/src/neogeo/mod.rs` (overview and quirk 9)
//!    and `crates/top-cart/src/neogeo/z80_banking.rs` (NEO-ZMC on the CHA
//!    board; U-2416).
//! 10. Plan M-NG phase 2 (family ADR): tie order inside one time unit.
//!
//! Provenance. Written 2026-12-17 by a research agent that read the references
//! above only as evidence. No reference-source file was copied. Scratch clones
//! were fetched at the pinned revisions and removed afterwards. No hardware
//! was measured; `hw-measured` appears nowhere.

/// 68000 byte address of the active-slot register (odd byte). Consensus \[1]\[8].
pub const SLOT_SELECT_PORT: u32 = 0x38_0021;
/// Most slots on any MVS board. Consensus (MAME's slot array, `FBNeo`) \[1]\[2]\[8].
pub const MAX_SLOTS: u8 = 6;
/// Slot counts of the MVS board families. MAME board table \[1].
pub const BOARD_SLOT_COUNTS: [u8; 4] = [1, 2, 4, 6];

/// 68000 byte address of the display strobe register (odd byte). MAME \[1].
pub const DISPLAY_STROBE_PORT: u32 = 0x38_0031;
/// 68000 byte address of the display data latch (odd byte). MAME, `FBNeo` \[1]\[8].
pub const DISPLAY_DATA_PORT: u32 = 0x38_0041;
/// Strobe bit that loads the EL marquee (acts on a 1→0 change). MAME \[1].
pub const STROBE_EL_MARQUEE: u8 = 0x08;
/// Strobe bit that loads LED display 1 (acts on a 1→0 change). MAME \[1].
pub const STROBE_LED_1: u8 = 0x10;
/// Strobe bit that loads LED display 2 (acts on a 1→0 change). MAME \[1].
pub const STROBE_LED_2: u8 = 0x20;
/// Data bits that name the lit marquee lamp (after complementing). MAME \[1].
pub const EL_LAMP_MASK: u8 = 0x07;

/// Status B bit of the next-game button on multi-slot boards (active low). MAME \[1].
pub const NEXT_GAME_BUTTON: u8 = 0x02;
/// Status B bit of the previous-game button on multi-slot boards (active low). MAME \[1].
pub const PREVIOUS_GAME_BUTTON: u8 = 0x08;

use top_state::pod_struct;

const _: () = {
    assert!(BOARD_SLOT_COUNTS[BOARD_SLOT_COUNTS.len() - 1] == MAX_SLOTS);
    // Every slot index fits the three lamp bits.
    assert!(MAX_SLOTS as u16 <= (EL_LAMP_MASK as u16 + 1));
    assert!(STROBE_EL_MARQUEE & STROBE_LED_1 == 0);
    assert!(STROBE_EL_MARQUEE & STROBE_LED_2 == 0);
    assert!(STROBE_LED_1 & STROBE_LED_2 == 0);
};

/// Active slot, display data and strobe latches, two 2-digit LED displays and
/// the EL marquee lamp state (S-NG-MVS slots quirks 1, 2, 8 and 9).
///
/// Outputs only: displays and marquee lamps never feed back into the machine.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SlotDisplays {
    active_slot: u8,
    data_latch: u8,
    strobe_latch: u8,
    led1: u8,
    led2: u8,
    el_marquee: u8,
}

pod_struct!(SlotDisplays {
    1 => active_slot: u8 => 0..6,
    2 => data_latch: u8,
    3 => strobe_latch: u8,
    4 => led1: u8,
    5 => led2: u8,
    6 => el_marquee: u8 => 0..8,
});

impl SlotDisplays {
    /// Power-on state: slot 0 active, latches and displays zero (quirk 9, U-2456).
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            active_slot: 0,
            data_latch: 0,
            strobe_latch: 0,
            led1: 0,
            led2: 0,
            el_marquee: 0,
        }
    }

    /// Currently active cartridge slot index (`0..slot_count`).
    #[must_use]
    pub const fn active_slot(self) -> u8 {
        self.active_slot
    }

    /// Raw byte last written to `380041` (`DISPLAY_DATA_PORT`).
    #[must_use]
    pub const fn data_latch(self) -> u8 {
        self.data_latch
    }

    /// Raw byte last written to `380031` (`DISPLAY_STROBE_PORT`).
    #[must_use]
    pub const fn strobe_latch(self) -> u8 {
        self.strobe_latch
    }

    /// Complemented byte latched into LED display 1 (high nibble left, low right).
    #[must_use]
    pub const fn led1(self) -> u8 {
        self.led1
    }

    /// Complemented byte latched into LED display 2 (high nibble left, low right).
    #[must_use]
    pub const fn led2(self) -> u8 {
        self.led2
    }

    /// Complemented 3-bit EL marquee value (`0..=7`; `6` and `7` light no lamp).
    #[must_use]
    pub const fn el_marquee(self) -> u8 {
        self.el_marquee
    }

    /// Currently lit marquee slot index, or `None` for values `6`, `7` or past `slot_count`.
    #[must_use]
    pub const fn marquee_lamp(self, slot_count: u8) -> Option<u8> {
        if self.el_marquee < slot_count && self.el_marquee < MAX_SLOTS {
            Some(self.el_marquee)
        } else {
            None
        }
    }

    /// High and low digit nibbles of one 2-digit LED display byte (quirk 8, U-2456).
    /// Values `0..=9` are decimal digits, `10..=14` are decoder-specific glyphs,
    /// and `15` is blank.
    #[must_use]
    pub const fn led_nibbles(value: u8) -> [u8; 2] {
        [value >> 4, value & 0x0f]
    }

    /// Handle a byte write to `380021` (`SLOT_SELECT_PORT`, quirks 1 and 2).
    ///
    /// Returns `true` only when `data < slot_count` and `data != active_slot`,
    /// signalling that the composition must perform the slot-switch sequence
    /// (resetting P/Z80 banks, Z80, YM2610 and link, and forcing Z80 M1 override).
    pub fn select_slot(&mut self, slot_count: u8, data: u8) -> bool {
        if data >= slot_count || data == self.active_slot || data >= MAX_SLOTS {
            return false;
        }
        self.active_slot = data;
        true
    }

    /// Handle a byte write to `380041` (`DISPLAY_DATA_PORT`, quirk 8).
    pub fn write_data(&mut self, data: u8) {
        self.data_latch = data;
    }

    /// Handle a byte write to `380031` (`DISPLAY_STROBE_PORT`, quirk 8).
    ///
    /// Only 1→0 transitions relative to the previous strobe write act.
    /// Boards without LED displays or an EL marquee ignore those outputs.
    pub fn write_strobe(&mut self, value: u8, has_leds: bool, has_marquee: bool) {
        let falling = self.strobe_latch & !value;
        self.strobe_latch = value;
        if has_leds && (falling & STROBE_LED_1 != 0) {
            self.led1 = !self.data_latch;
        }
        if has_leds && (falling & STROBE_LED_2 != 0) {
            self.led2 = !self.data_latch;
        }
        if has_marquee && (falling & STROBE_EL_MARQUEE != 0) {
            self.el_marquee = (!self.data_latch) & EL_LAMP_MASK;
        }
    }

    /// Validate against the board's slot count and fitted outputs.
    #[must_use]
    pub const fn valid(self, slot_count: u8, has_leds: bool, has_marquee: bool) -> bool {
        let count = if slot_count == 0 { 1 } else { slot_count };
        self.active_slot < count
            && self.active_slot < MAX_SLOTS
            && self.el_marquee <= EL_LAMP_MASK
            && (has_leds || (self.led1 == 0 && self.led2 == 0))
            && (has_marquee || self.el_marquee == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_select_accepts_only_fitted_different_slots() {
        let mut displays = SlotDisplays::power_on();
        assert_eq!(displays.active_slot(), 0);
        // Same slot changes nothing (quirk 2).
        assert!(!displays.select_slot(4, 0));
        assert_eq!(displays.active_slot(), 0);
        // Valid slot switch (quirk 1).
        assert!(displays.select_slot(4, 3));
        assert_eq!(displays.active_slot(), 3);
        // Out-of-range indices are ignored (quirk 1).
        assert!(!displays.select_slot(4, 4));
        assert!(!displays.select_slot(4, 255));
        assert_eq!(displays.active_slot(), 3);
        // Single-slot boards always stay on slot 0.
        let mut single = SlotDisplays::power_on();
        assert!(!single.select_slot(1, 0));
        assert!(!single.select_slot(1, 1));
        assert_eq!(single.active_slot(), 0);
    }

    #[test]
    fn displays_and_marquee_latch_complemented_data_on_falling_strobe() {
        let mut d = SlotDisplays::power_on();
        d.write_data(!0x24);
        // Rising edge (0 -> 1) does not latch.
        d.write_strobe(STROBE_LED_1 | STROBE_LED_2 | STROBE_EL_MARQUEE, true, true);
        assert_eq!((d.led1(), d.led2(), d.el_marquee()), (0, 0, 0));
        // Falling edge of LED 1 latches !data_latch = 0x24.
        d.write_strobe(STROBE_LED_2 | STROBE_EL_MARQUEE, true, true);
        assert_eq!(d.led1(), 0x24);
        assert_eq!(SlotDisplays::led_nibbles(d.led1()), [2, 4]);
        assert_eq!(d.led2(), 0);
        // Change data and drop LED 2 and EL marquee together.
        d.write_data(!0x53);
        d.write_strobe(0, true, true);
        assert_eq!(d.led1(), 0x24);
        assert_eq!(d.led2(), 0x53);
        assert_eq!(d.el_marquee(), 3);
        assert_eq!(d.marquee_lamp(4), Some(3));
        // Values 6 and 7 light no lamp.
        d.write_data(!0x06);
        d.write_strobe(STROBE_EL_MARQUEE, true, true);
        d.write_strobe(0, true, true);
        assert_eq!(d.el_marquee(), 6);
        assert_eq!(d.marquee_lamp(6), None);
        // Boards without LEDs or marquee ignore those strobes.
        let mut bare = SlotDisplays::power_on();
        bare.write_data(!0x12);
        bare.write_strobe(STROBE_LED_1 | STROBE_EL_MARQUEE, false, false);
        bare.write_strobe(0, false, false);
        assert_eq!((bare.led1(), bare.led2(), bare.el_marquee()), (0, 0, 0));
        assert!(bare.valid(1, false, false));
        assert!(d.select_slot(4, 3));
        assert!(d.valid(4, true, true));
        assert!(!d.valid(3, true, true));
        assert!(!d.valid(4, false, true));
        assert!(!d.valid(4, true, false));
    }
}
