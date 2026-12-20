// SPDX-License-Identifier: MPL-2.0
//! Game Boy boot ROM overlay — Sharp DMG/MGB/SGB/SGB2 and CGB, AGB in GB mode.
//!
//! ## Used in
//!
//! DMG0, DMG, MGB, SGB, SGB2, CGB0, CGB and the later AGB GB-mode boot
//! profile. Firmware revision and CPU revision are separate identities.
//! The SNES-side firmware on SGB/SGB2 has its own identity. \[1]\[2]
//!
//! ## Overview
//!
//! Reset starts the SM83 at $0000 with the internal ROM visible. Firmware
//! initializes the board, can draw a splash and play an APU chime, and
//! hands control to the cartridge with a one-way overlay latch. The DMG,
//! SGB and colour families have different startup sequences. Count time in
//! normal-speed SM83 T-cycles, four per M-cycle, and count LCD VBlank edges
//! separately. The [firmware contract](https://github.com/Tower-of-Power/topemu/tree/main/firmware/gb-boot)
//! gives per-role timing, handover values, official SHA-1s and the full
//! compatibility palette fact tables. R-SYS (#761) owns the board reset and
//! handover state. \[1]\[2]\[5]\[6]
//!
//! ## Register / port map
//!
//! ```text
//! Address     | Access | Boot role
//! ------------+--------+--------------------------------------------------
//! $0000-$00FF | R      | Overlay on all profiles until BANK bit 0 is set
//! $0100-$01FF | cart   | Cartridge window, including header, at all times
//! $0200-$08FF | R      | Second overlay range on colour profiles until BANK
//! $FF00       | R/W    | JOYP, palette buttons or SGB header packet output
//! $FF4C       | W boot | KEY0/SYS, colour CPU compatibility mode selection
//! $FF50       | R/W    | BANK, bit 0 sticky BOOT_OFF, bits 7-1 read as ones
//! $FF68-$FF6B | R/W    | BG/OBJ colour palette index and data ports
//! $FF6C       | R/W    | OPRI bit 0, 0 = OAM order, 1 = DMG X order
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Firmware identity.** Select the SHA-1 for the requested role:
//!    `gb-dmg0`, `gb-dmg`, `gb-mgb`, `gb-sgb`, `gb-sgb2`, `gb-cgb0`,
//!    `gb-cgb` or `gb-agb`. Validate official, user-supplied media before
//!    mapping. Open firmware is project-authored per role with a distinct
//!    SHA-1. The conventional colour dump has offsets through $08FF but
//!    only 2,048 mapped bytes. The monochrome file maps all 256 bytes.
//!    The overlay is board state, independent of which class of firmware
//!    is loaded. Cold reset remaps it. \[1]\[2]\[3]\[4]
//! 2. **Disable and handover.** Set BANK only with a write carrying bit 0
//!    high. Later writes cannot clear it. On DMG, active overlay accesses
//!    leave the external cartridge bus idle (hw-measured, GB-CTR).
//!    The final instruction starts at $00FE and finishes with PC=$0100,
//!    before the first cartridge fetch. A and the write value are $01 for
//!    DMG0/DMG/SGB, $FF for MGB/SGB2 and $11 on colour. Compare SP=$FFFE,
//!    CPU flags and register pairs, full DIV phase, LCD dot/mode, APU state,
//!    RAM masks, palettes, KEY0 and OPRI at that cut. \[1]\[2]\[3]\[5]
//! 3. **DMG family.** Clear VRAM, expand the 48-byte header logo, build its
//!    tilemap and scroll 100 steps followed by a 32-step hold. CH1 triggers
//!    twice near the scroll end. DMG0 checks the full logo, then the
//!    header checksum before displaying the logo, omits the mark tile
//!    and blinks on failure. DMG/MGB check after animation and leave the
//!    splash displayed on failure. The checksum is the low byte of
//!    $19 + sum($0134–$014C) + [$014D], which must be zero. DMG/MGB leave
//!    F=$80 for checksum byte zero and F=$B0 otherwise on success.
//!    (Public analysis and hardware register probes.) \[1]\[2]\[5]\[6]
//! 4. **SGB family.** Clear VRAM and set up a static cartridge logo. Send
//!    $0104–$014F via six JOYP packets with four VBlank waits after each.
//!    Zero bits take one extra M-cycle, so elapsed time depends on the
//!    header. The hardware bootstrap sets the sound period without
//!    triggering the channel. The SNES host checks the logo and checksum
//!    and can reset the GB CPU on failure. The GB-side boot ROM hands over
//!    without either check. (Single-source analysis with Pan Docs.) \[1]\[6]
//! 5. **Colour family.** Clear both VRAM banks, WRAM bank 2 and OAM, expand
//!    the logo and retain the header copy in HRAM. CGB0/CGB reread the
//!    cartridge for the small splash logo, while the scoped AGB revision
//!    draws it from the copy. Animate for 68 two-VBlank iterations before
//!    any input extension and play the two-note CH1 chime. Before fading,
//!    compare only $0104–$011B from the HRAM copy, then check the header
//!    checksum. Failure leaves BANK clear. Success progresses through a
//!    38-step fade, GDMA cleanup and one last wait for VBlank before mode
//!    selection. CGB0 leaves wave RAM as powered on and writes extra
//!    WRAM workspace. CGB and AGB write alternating $00/$FF wave RAM.
//!    (Independent official ROM analysis.) \[1]\[6]
//! 6. **Compatibility.** Late in boot, write raw $0143 to KEY0 when bit 7
//!    is set. Otherwise write KEY0=$04, then OPRI=$01, then BG0/OBJ0/OBJ1.
//!    KEY0 is write-locked at BANK. Use SameBoy's boot-time availability
//!    of palette ports even after switching KEY0 (single-source SameBoy).
//!    AGB leaves B=$01 in native mode and the gated title sum plus one in
//!    DMG mode. The corresponding increment determines flags. \[1]\[3]\[6]
//! 7. **DMG colourisation.** For old licensee $01 or old $33 plus ASCII
//!    `"01"` at $0144–$0145, sum $0134–$0143 modulo 256. Select by sum
//!    and for collisions by the literal fourth title byte ($0137).
//!    Other carts and misses use the default. Sums $43 and $58 restore
//!    the DMG logo map. During DMG-mode animation a sampled direction
//!    alone or with A or B can override all three output palettes. The
//!    README specifies the 94 slots, twelve combinations and the
//!    resolved RGB555 data. \[1]\[6]\[7]
//! 8. **Open firmware.** Draw from cartridge logo reads and accept malformed
//!    logos and checksums. Target official per-role successful handover
//!    through executed firmware, including the register and timing cut,
//!    and record all measured differences when #793 and #804 land.
//!    The author of this research may not implement #793 or #804.
//!    Claims require the gate to qualify the open SHA-1 and policy.
//!    Fast boot is separate and refused under claims. \[8]
//!
//! ## Known unknowns
//!
//! - U-2046 — DMG0/DMG/MGB absolute cut and colour overlay write strobes.
//! - U-2047 — SGB/SGB2 header-dependent cut and SNES host timing.
//! - U-2048 — Colour cut, late palette input timing and native AGB flags.
//! - U-2049 — Internal APU/PPU phase and exact written-memory footprint.
//!
//! ## References
//!
//! 1. [Pan Docs, Power-Up Sequence and CGB Registers](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b/src),
//!    `Power_Up_Sequence.md:3–145,209–345`, `CGB_Registers.md:138–182`.
//! 2. [Gekkio, GB: Complete Technical Reference](https://github.com/Gekkio/gb-ctr/blob/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21/chapter/peripherals/boot-rom.typ),
//!    `chapter/peripherals/boot-rom.typ:3–84`.
//! 3. [SameBoy v1.0.5](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/gb.c:255–274,1644–1683`, `Core/memory.c:271–285,695–720,1448–1457,1629–1637`.
//! 4. [GBDev public boot ROM hash catalogue](https://gbdev.gg8.se/files/roms/bootroms/?S=A),
//!    SHA-1 catalogue entries.
//! 5. [nitro2k01, Whichboot hardware results](https://github.com/nitro2k01/whichboot.gb/blob/137c95da733c68f3aa4f835446f5ef658fe6117c/README.md#reference-values-for-hardware),
//!    `README.md:64–72,114–256`, `src/whichboot.asm:644–655`.
//! 6. [ISSOtm, annotated official boot behaviour](https://codeberg.org/ISSOtm/gb-bootroms/src/commit/e10154ee7962873d9fa7ec02be6a6d4299bad208/src),
//!    `dmg.asm:34–192,220–230,263–301`, `sgb.asm:34–172,211–217`,
//!    `cgb.asm:73–171,205–239,289–453,610–646,726–819,960–1072,1097–1278`.
//! 7. [File Formats, palette observations](https://fileformats.org/code/firmware/gb/palettes/)
//!    and [The Cutting Room Floor, palette configurations](https://tcrf.net/Notes:Game_Boy_Color_Bootstrap_ROM),
//!    colour triplets and manual selection.
//! 8. [TopEmu ADR-0005, integrity gate](https://github.com/Tower-of-Power/topemu/blob/main/docs/adr/0005-presentation-enhancement-integrity.md#10-integrity),
//!    sections 10.2–10.3, and [issue #766](https://github.com/Tower-of-Power/topemu/issues/766).
