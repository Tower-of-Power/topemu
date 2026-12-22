---
system: gb
component: "Boot ROM overlay"
question: "What are the absolute monochrome cut times and colour overlay write strobes?"
impact: medium
impact_note: affects timing and mapper visibility
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2046 — Monochrome boot cut and colour overlay write strobes

- System — `gb`
- Impact — medium
- Source keys and contract — [R-BOOT #766](https://github.com/Tower-of-Power/topemu/issues/766) and [boot module](../../crates/top-core/src/gb/boot.rs)

## Question

What are the absolute reset-release-to-BANK and first-cartridge-fetch times
on DMG0, DMG and MGB, and does colour silicon suppress cartridge write strobes
in both overlay ranges before BANK?

## Why it matters

The open firmware needs an elapsed-cycle, divider and raster target at its
handover. Whether a write reaches the cartridge can affect mapper state even
when a read at the same address sees firmware.

## What the references say

Whichboot (nitro2k01, `137c95da`, `README.md:64–72,114–156`) reports
hardware DIV fingerprints `18.0D` on DMG0 and `AB.34` on DMG/MGB.
These are modulo the divider period. The published DMG scroll trace
documents two/three-frame steps, and the official program annotations
document the number of steps. GB-CTR (`8a7a0128`,
`chapter/peripherals/boot-rom.typ:3–38`) reports the idle external bus for
monochrome. SameBoy (`ea667ad7`, `Core/memory.c:271–285,1629–1637`)
defines both colour read windows and the sticky latch.

## How it could be settled

Capture a cold reset with a passive bus trace on named boards, recording
clock origin, VBlank and the first cartridge fetch. Use the same probe
header on every run. On colour silicon observe external write strobes for
controlled boot-time accesses to both overlay ranges and the header gap.

## Current implementation choice

Use the reported phase fingerprints and IRQ/LCD register expectations.
Execute each resolved firmware under the board clock and log actual elapsed
time. Use R-SYS write suppression in the colour overlay ranges as the board
contract until a silicon trace resolves write ownership.
