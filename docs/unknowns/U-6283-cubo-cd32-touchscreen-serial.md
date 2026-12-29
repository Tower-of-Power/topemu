---
system: arcade
component: "Cubo CD32 MicroTouch serial touchscreen"
question: "Which UART connects the MicroTouch touchscreen on Cubo CD32, and what baud rate, framing, commands, and calibration are expected?"
impact: medium
impact_note: "blocks touchscreen titles such as Eldorado (P4)"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6283 — Cubo CD32 MicroTouch serial touchscreen

## Question

On touchscreen-enabled Cubo CD32 titles (such as *Eldorado*), is the
MicroTouch controller wired to Paula's internal UART (`SERDAT`/`SERPER`/
`SERDATR`) on the AUX port or to a separate UART on the 182-pin expansion
board? What baud rate, framing (8N1 etc.), MicroTouch command/report subset,
coordinate scaling, and calibration storage are used?

## Why it matters

`crates/top-paula/src/serial.rs` already implements Paula's UART (with
inherited open timing question `U-4991`). If MicroTouch uses Paula's UART, no
new UART chip crate is needed; if it uses an external UART, the expansion
board needs a dedicated chip/device model.

## What the references say

- **C5, C7, C8** (`single-source`): WinUAE 3.6.0 release notes, EAB threads
  (specifically naming *Eldorado*), and MAME `cubo.cpp` summaries confirm
  MicroTouch touchscreen support. EAB notes WinUAE maps host mouse/lightpen
  input to the emulated touchscreen. Exact UART routing, baud rate, and
  protocol subset were not confirmed in this session.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Trace the touchscreen serial connector on a Cubo CD32 cabinet PCB (AUX port
vs expansion board IC), and check the pinned MAME `cubo.cpp` (`microtouch`)
and WinUAE Cubo serial hookup.

## Current implementation choice

No driver yet. Plan keeps touchscreen support isolated in P4 and expects to
model the framed serial byte stream rather than writing coordinates into RAM.
