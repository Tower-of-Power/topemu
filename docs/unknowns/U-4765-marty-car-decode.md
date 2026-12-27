---
system: marty
component: "System"
question: "Which addresses and identification bits distinguish Car Marty from the home console?"
impact: medium
impact_note: "firmware probes, expansion detection and drive commands"
filed_from: "[Board specification, quirk 98](../../crates/top-marty/src/lib.rs) (#3206)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4765 — Car Marty address decoding and identification

**Question** — Does the car unit move or bank any of its ROMs? What do the
machine ID and floppy ports return? Can an expansion or an external drive
answer there? [U-4714](U-4714-marty-car-marty-hardware.md) tracks the wider
question of which peripherals exist.

**Why it matters** — Firmware can probe the drive before issuing a command,
or branch on an ID byte before reading its navigation extensions.

**What the references say** — The [research note](../research/marty/README.md)
§§1 and 11 lists no internal drive and a distinct firmware set. The catalogue
at MAME `938df4c2`, `src/mame/fujitsu/fmtowns.cpp:63,2986-2998`, gives 2 MiB
and identifies the split parts (`single-source`). Its common board selection
and memory windows (`:2030-2052,3012`) are only a lead. There is no hardware
trace of the ID bits, controller selects, ROM banking, navigation, TV or audio
routing.

**How it could be settled** — Record the board revision and trace chip
selects at reset and across the four extension boundaries. Sample ports
`0030h`–`0032h` before and after 300 µs, probe `05E8h` and `0200h`–`020Eh`
and monitor IRQ 6 and DMA channel 0. Check connector wiring against a service
manual before mapping navigation controls or changing the mixer.

**Current implementation choice** — Fit only the documented 2 MiB. Use the
Marty windows with the car parts in catalogue order, the shared processor
and model bytes and the optional serial chip (otherwise the family blank).
Leave the floppy interface open with inactive lines. No additional navigation
or TV registers or car-specific audio paths are assigned.
