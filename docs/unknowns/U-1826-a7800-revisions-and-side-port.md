<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1826 — 2600 mode across revisions, and the side port

- **Question** — Do board revisions differ in 2600 mode (clock generation, decode, controller lines), and what are the pins of the side expansion port?
- **Why it matters** — Some 2600 titles may depend on a console revision; a future peripheral would need the pinout.
- **What the references say** — No revision rule for 2600 mode was established from the sources read. Stella models one 7800 difference, the momentary pause button. AllPinouts lists an 18-pin side port carrying video, audio, clock and control signals, populated on early NTSC units; it has no address or data bus there. No emulator read models it. Pinned citations are in the [board spec](../../crates/top-core/src/a7800/board.rs).
- **How it could be settled** — Run a 2600 test cartridge on several board revisions; continuity-test the port on an early unit.
- **Current implementation choice** — One 2600-mode behaviour for every revision; the side port is not connected.
