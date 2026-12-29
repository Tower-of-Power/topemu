---
system: arcade
component: "Cubo CD32 PIC security microcontroller"
question: "Which Microchip PIC part sits on each Cubo CD32 revision, how is it wired, and what is the observable handshake protocol?"
impact: high
impact_note: "blocks booting PIC-protected titles without bypass hacks (P3)"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6285 — Cubo CD32 PIC security microcontroller

## Question

Which exact Microchip PIC microcontroller part(s) (e.g. PIC12C508 vs PIC16
family) are fitted on Cubo CD32 expansion boards, which bus registers or port
pins carry their clock/data/power/reset lines, what clock frequency drives the
PIC, and what is the observable challenge/response handshake and timeout?

## Why it matters

Protected Cubo titles fail startup with a security error or timeout reset if
the PIC is missing or answers incorrectly. Under CLEAN-ROOM.md and VISION.md,
TopEmu models the hardware interface faithfully and never patches out security
checks or ships dumped keys/firmware.

## What the references say

- **C5, C6** (`single-source`): WinUAE 3.6.0 release notes and summaries cite
  PIC copy protection covering game ID and language/region checks.
- **C7** (`single-source`): An EAB thread specifically names `PIC12C508` and
  notes timeout/reset and `"Security checking failed"` behaviour.
- **C8** (`single-source`): MAME `cubo.cpp` summaries confirm PIC security
  integration, but the driver was not read line-by-line in this session.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Inspect silkscreen markings and pin traces on Cubo CD32 expansion boards and
document the observable bus protocol from pinned MAME/WinUAE references in our
own words (never copying code, firmware, or key tables).

## Current implementation choice

No driver yet. Plan keeps PIC-protected sets strictly unimplemented until the
observable protocol and authorized device-input boundary are specified.
