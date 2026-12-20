// SPDX-License-Identifier: MPL-2.0
//! Game Boy joypad — SM83 P1 active-low input matrix.
//!
//! # Used in
//!
//! DMG 0/A/B/C, MGB, CGB 0–E, the AGB compatibility host and the Game Boy
//! side of SGB/SGB2. The SGB host supplies its controller lines separately. \[1]\[2]
//!
//! # Overview
//!
//! Two select outputs share four sensed lines. Deliver input changes at
//! emulated timestamps. The board derives an IF bit 4 event and the STOP
//! wake level from the same sensed nibble. \[1]\[2]\[3]
//!
//! # Register / port map
//!
//! ```text
//! Address  Register  Bits    Read / write
//! FF00     P1/JOYP   7:6     $C0 forced ones
//!                   5       R/W, 0 selects A/B/Select/Start
//!                   4       R/W, 0 selects Right/Left/Up/Down
//!                   3:0     Read only, 0 means pulled low
//!
//! Bit               3       2         1       0
//! Direction         Down    Up        Left    Right
//! Action            Start   Select    B       A
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Steady state** (consensus \[1]\[2]\[3]). Select bits $30 yield nibble $F
//!    on the handheld input. $20 exposes directions and $10 exposes actions.
//!    With $00, each line goes low if either of its two keys is pressed
//!    (AND of the active-low row values). Thus changing select lines can
//!    expose a held key just as pressing a selected key would. SGB multiplayer
//!    can place the controller ID on the unselected nibble through its host
//!    interface. See the SGB cut for that protocol. \[1]\[2]
//!
//! 2. **Interrupt** (consensus \[2]\[3]). Request IF bit 4 when any old sensed
//!    bit was 1 and its new value is 0. One request covers simultaneous
//!    falls. A rise and a stable held key produce no new request, including
//!    after software clears IF. The request is latched even if IE or IME
//!    blocks dispatch. Forward the select and input events through the same
//!    transition detector.
//!
//! 3. **Settling** (single-source (SameBoy) \[2]). Use the following select
//!    transition delays in nominal 4.194304 MHz T-cycles (half the reference's
//!    peripheral time units). Unlisted transitions settle immediately.
//!    During a delayed change, read back the new select bits and sense the
//!    union of the old and new selected rows. At expiry sense only the new
//!    selection and apply the same edge detector. CGB/AGB and SGB use the
//!    immediate path in this baseline. Mechanical bounce is outside the
//!    stable digital input contract. U-2044.
//!
//!    ```text
//!    Old -> new   DMG   MGB
//!    $10 -> $00    24    16
//!    $10 -> $20    24    20
//!    $20 -> $00    12     4
//!    $20 -> $10    12     4
//!    $30 -> $00    24    16
//!    $30 -> $10    12     4
//!    $30 -> $20    24    16
//!    ```
//!
//! 4. **STOP wake** (single-source (SameBoy) \[2]\[4]). W is the level
//!    `P1 & $0F != $0F` at the CPU's STOP sample, including after entry.
//!    This signal bypasses the IE/IME dispatch masks. With both rows
//!    deselected, a handheld key cannot pull W active. Keep servicing
//!    timestamped input while CPU clocks are stopped. The CPU takes two
//!    wake M-cycles and applies the STOP/KEY1 decisions in `top-sm83` §§8–9.
//!
//! # Known unknowns
//!
//! - U-2044 — Electrical settling, bounce filtering and select-change races.
//! - U-2000 — STOP wake timing with IME set and related stopped-state effects.
//!
//! # References
//!
//! 1. gbdev, [Pan Docs](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b)
//!    at `728441ad545534989550d3f6c39782af43800b3b`,
//!    `src/Joypad_Input.md:3–35`, `src/Interrupt_Sources.md:66–81`.
//! 2. Lior Halphon, [SameBoy](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d)
//!    at `ea667ad79aa28409f034b1fd6da7304e1844750d`, `Core/joypad.c:67–159,220–251`,
//!    `Core/memory.c:647–653,1592–1627`, `Core/timing.c:518–553`,
//!    `Core/sm83_cpu.c:385–453,1606–1627`.
//! 3. mGBA authors, [mGBA](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195)
//!    at `568c431e0dbd32c1a1ef24230a423d6414178195`, `src/gb/io.c:385–391,514–533`.
//! 4. TopEmu, `crates/top-sm83/src/lib.rs:455–514` and
//!    `docs/unknowns/U-2000-sm83-stop-modes.md:7–23` at `c6937599426ce93e17dc3c64116220601f5ec503`.
