---
system: wswan
component: "Video"
question: "What happens to timing and interrupts after a write to the line counter port 0x18 or with non-default values in ports 0x16 and 0x17, and what do those ports hold at power-on?"
impact: low
impact_note: "answered by the reference emulator except the line counter write; only programs that reprogram the frame length"
filed_from: "[top-wswan](../../crates/top-wswan/src/video/regs.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4364 — Line counter write and frame length registers

**Question** — What happens to timing and interrupts after a write to the line counter port 0x18 or with non-default values in ports 0x16 and 0x17, and what do those ports hold at power-on?

**Why it matters** — The frame length sets the frame rate and the vertical timer rate; a wrong model changes game speed for a program that reprograms it.

**What the references say** — The WSdev wiki ("Display/IO Ports", https://ws.nesdev.org/wiki/Display/IO_Ports, single-source) gives 158 as the default of port 0x16 and says no commercial program is expected to change it; port 0x17 (SPHINX only) defaults to 155 with an unknown mechanism; a write to port 0x18 sets the next line, and out-of-range values leave the panel undriven while the counter wraps. It does not describe the effect on interrupts. The "Boot ROM" page (https://ws.nesdev.org/wiki/Boot_ROM) lists power-on values of 0x9E (SPHINX) and 0x9C (ASWAN) for port 0x16, which differ from the default of 158 for ASWAN.

**What the reference emulator does** — `single-source (Mesen2)`. Port `0x16` starts at 158 on every model and port `0x17` at 155 except on SwanCrystal `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:22-30`. The line counter returns to zero when, after its increment, it is greater than the last line; vertical blank, the vertical timer and the key interrupt happen on reaching line 144, so a shorter frame has none of them. The line match has no such limit `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:84-104`. A last line of 255 blanks the picture, and one below 144 blanks the lines after it `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:481-487`. A write to port `0x18` is not modelled.

**How it could be settled** — A test program that reads port 0x02 and counts interrupts per second for several values of the three ports on each chip.

**Current implementation choice** — `Registers::lines_per_frame` returns the programmed last line plus one and the board still runs 159 lines. Applying the register as the reference does belongs to the beam ticket. Port `0x18` is not modelled.
