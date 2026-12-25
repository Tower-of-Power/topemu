---
system: gba
component: "DOL-011 cable circuit and GameCube SI response timeout"
question: "What is the exact internal discrete circuit, propagation delay, and SC/SD termination of the retail DOL-011 cable, and what maximum reply latency does the GameCube SI controller accept for GBA JOY Bus commands?"
impact: medium
impact_note: "needed to validate the GBA-to-GameCube cable model once a GameCube core exists (#1199)"
filed_from: "[cross-system-link research](../research/cross-system-link.md) (issue #1199)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3401 — DOL-011 cable circuit and GameCube SI response timeout

## Question

Two hardware details of the GameCube-to-GBA link cable (`DOL-011`) are not settled by the sources read:

1. **Cable housing circuit:** the exact schematic, component values (transistors, resistors, diodes, capacitors), signal propagation delay, and how `SC` and `SD` are terminated inside the retail `DOL-011` connector box that bridges the GameCube's single bidirectional `DATA` line (5 V / 3.3 V controller port) to the GBA's separate 3.3 V `SI` and `SO` pins.
2. **SI response timeout:** the maximum turnaround delay between the end of a GameCube host stop bit (`0xFF`, `0x00`, `0x14`, or `0x15` commands) and the start of the GBA's reply frame that the GameCube SI hardware accepts before signalling a no-response error, plus any tolerance for bit-cell skew.

## Why it matters

Once a GameCube core exists, the bench cable adapter for `DOL-011` must choose a causal latency `L` and verify that byte/command-level turnaround timing matches what real GameCube software tolerates without spurious timeouts or dropped frames. Neighbouring GBA-side pin, pulse, and IRQ timing questions live in [U-2679](U-2679-gba-sio-uart-joybus.md).

## What the references say

- **Nintendo official documentation** (`AGB-06-0001-002B6` pp. 137–154, referenced in [`crates/top-gba/src/sio.rs`](../../crates/top-gba/src/sio.rs)) defines the GBA JOY Bus commands (`0xFF`, `0x00`, `0x14`, `0x15`), byte order, and pin roles (`SC` and `SD` low, `SI` input, `SO` output), and notes the cable supplies no power to the handheld (`official`). It does not publish the `DOL-011` internal schematic or SI timeout window.
- **GBATEK** (`gbatek.htm#gbacommunicationports`) confirms GBA slave role and pin directions (`consensus` with Nintendo docs on pin roles), without publishing the cable schematic or host timeout.
- **Public Joybus protocol docs** (N64brew / community GameCube docs) give the nominal 4 µs bit cell (250 kbit/s), ~3 µs / ~1 µs bit encoding, 3 µs host stop bit, and 4 µs device stop bit (`consensus`).
- **Community `DOL-011` and clone teardowns** report discrete transistors, resistors, diodes, and capacitors with no microcontroller (`single-source`), and community oscilloscope traces report slight pulse-width variance (~3.75/1.25 µs, `single-source`). No verified retail schematic with propagation delay or SI timeout margin was located.

## How it could be settled

1. Reverse-trace a retail `DOL-011` PCB and measure end-to-end propagation delay and `SC`/`SD` levels with an oscilloscope or logic analyser on a connected console pair.
2. Sweep host-side command-to-reply delay using a custom GameCube SI test program and a microcontroller or FPGA responder emulating the four GBA JOY Bus commands (`0xFF`, `0x00`, `0x14`, `0x15`), recording the exact turnaround threshold where SI reports no-response.

## Current implementation choice

None. There is no GameCube core or `DOL-011` bench cable in the repository today. The GBA side keeps its register and byte-level JOY Bus specification in [`crates/top-gba/src/sio.rs`](../../crates/top-gba/src/sio.rs) and [U-2679](U-2679-gba-sio-uart-joybus.md).
