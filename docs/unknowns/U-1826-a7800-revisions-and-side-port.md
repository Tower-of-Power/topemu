---
system: a7800
component: board revisions
question: "Do revisions differ in 2600 mode, and what is the side-port pinout?"
impact: low
impact_note: single titles
filed_from: "[Atari 7800 board specification](../../crates/top-core/src/a7800/board.rs) (S-A78-BUS #577) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1826 — 2600 mode across revisions, and the side port

- **Question** — Do board revisions differ in 2600 mode (clock generation, decode, controller lines), and what are the pins of the side expansion port?
- **Why it matters** — Some 2600 titles may depend on a console revision; a future peripheral would need the pinout.
- **What the references say** — No revision rule for 2600 mode was established from the sources read. Stella models one 7800 difference, the momentary pause button. AllPinouts lists an 18-pin side port carrying video, audio, clock and control signals, populated on early NTSC units; it has no address or data bus there. No emulator read models it. Pinned citations are in the [board spec](../../crates/top-core/src/a7800/board.rs).
- **How it could be settled** — Run a 2600 test cartridge on several board revisions; continuity-test the port on an early unit.
- **Current implementation choice** — One 2600-mode behaviour for every revision; the side port is not connected.


## Title comparisons on the 2600 and the 7800

The BIOS leaves its work bytes in RIOT RAM and the 7800 substitutes its momentary
Pause input for the 2600's latched Color/B&W switch. The [I/O specification](../../crates/top-core/src/a7800/io.rs)
lists Sentinel as a 2600 gun title as well as a 7800 title. The merged specs
supply no controlled comparison of individual 2600 releases on the two machines.
Record the payload hash, console and cartridge revisions, standard, controller
and first differing observation when comparing a title on both machines.
