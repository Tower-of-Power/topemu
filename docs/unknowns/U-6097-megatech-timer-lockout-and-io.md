---
system: arcade
component: "Mega-Tech CXD1095 I/O, timer outputs, and BIOS ports"
question: "What is the complete wiring of both CXD1095 expanders, ports $3F/$7F, coin lockout/meters, and unknown DIP/jumper bits on Mega-Tech?"
impact: medium
impact_note: "test mode controls, secondary PSG audio, coin lockouts, and door alarms"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6097 — Mega-Tech dual CXD1095 wiring, $3F/$7F ports, coin lockout, and jumpers

## Question

What signals connect to the unmapped pins of `CXD1095` #1 (`$6400`) and `CXD1095` #2 (`$6800`) on Mega-Tech (including `io2` Port C, Port D bits other than 7 and 2, Port E bits other than 1, `BIOS_IN0` unknown bits, and `BIOS_J1`), how are coin lockout coils and coin counters driven, how does BIOS I/O port `$3F` (`0x55` test-mode read) select buttons on hardware, and does port `$7F` write the secondary SMS VDP's PSG?

## Why it matters

Accurate service/test menu behavior, input inhibit when the timer expires, door-switch alarms, coin lockouts, and menu audio cues depend on knowing the real `CXD1095` and BIOS I/O port wiring.

## What the references say

MAME `megatech.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 169–299, 476–503, 558–596, 704–705, `single-source`) returns `0` for `io2` Ports C and E reads, maps `io2` Port D bit 7 to alarm sound and bit 2 to MD/SMS input inhibit, Port E bit 1 to screen flash, stubs port `$7F` writes in `bios_port_7f_w` while routing `m_vdp1` audio to speakers, and leaves several `BIOS_IN0` and `BIOS_J1` bits marked `Unknown`.

## How it could be settled

Cross-reference the Sega Mega-Tech service manual schematics against continuity tests on a Mega-Tech PCB from both `CXD1095` ICs to the cabinet harness, coin door, and secondary VDP.

## Current implementation choice

No driver yet. Implement both `CXD1095` expanders with full latch/direction state, route port `$7F` to the secondary SMS VDP's PSG (verifying against BIOS sound cues), and log accesses to unmapped pins.
