---
system: nes
component: "Bandai Datach Joint ROM System (mapper 157)"
question: "Which sensor level is idle, what is the power-on state of the four clock outputs, and which signals survive console reset?"
impact: medium
impact_note: "Barcode waveforms and access to the optional subcartridge EEPROM"
filed_from: "[Datach specification](../../crates/top-cart/src/nes/tier2/datach.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3903 — Datach scanner and serial pins at startup

## Question

Which level does D3 report with no card, white paper or a dark bar? How
do the four CHR A13 sources power up, and what does a console reset do
to a scan or serial transfer? Can the battery bit alone distinguish the
two EEPROM populations in legacy images?

## Why it matters

A wrong idle level can look like a scan. A clock transition can consume
a bit during a transfer. The legacy format cannot express 128 bytes.

## What the references say

[NESdev mapper 157, revision 21310](https://www.nesdev.org/w/index.php?title=INES_Mapper_157&oldid=21310)
describes the sensor output on D3, the PPU-selected clock and the NES 2.0
memory convention (single-source). It gives no idle voltage, reset
sequence, swipe speed or iNES 1.0 convention.

## How it could be settled

Capture D3, SDA and both clocks on a Famicom during power-up, reset and
a swipe of a strip with known bar widths. Compare documented board
populations with independently identified legacy headers.

## Current implementation choice

Use raw D3 levels at host-specified M2 intervals, low outside a scan.
Start the clocks and SDA released. Preserve scan and serial state across
M2 reset, like the other Bandai latches. Infer the optional chip from the
legacy battery bit only in the absence of stronger size evidence.
