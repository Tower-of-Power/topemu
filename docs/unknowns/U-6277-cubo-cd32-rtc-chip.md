---
system: arcade
component: "Cubo CD32 real-time clock (RTC)"
question: "Which RTC chip is fitted on later Cubo CD32 expansion boards, and how is it wired to the CPU or I²C bus?"
impact: medium
impact_note: "required for timekeeping, bookkeeping timestamps, and deterministic seed"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6277 — Cubo CD32 real-time clock (RTC)

## Question

Which real-time clock IC is fitted on later Cubo CD32 expansion revisions, is
it shared on an I²C bus (e.g. PCF8583-class) or mapped directly on the CPU
bus, what slave address/registers does it expose, and what clock/backup
circuit drives it?

## Why it matters

Determinism in `top-core` prohibits reading the host wall clock. An RTC must
be modelled on the `DomainId::Arcade` tick grid with an explicit initial seed
and persisted offset/state.

## What the references say

- **Retail CD32** (`R6`, `consensus`): Has no battery-backed RTC.
- **C5, C6, C8** (`single-source`): WinUAE 3.6.0 release notes and MAME
  `cubo.cpp` summaries report an RTC (MAME summary mentions an I²C RTC line)
  on Cubo CD32 hardware. The exact chip identity and register layout were not
  confirmed in this session.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Identify the RTC IC and 32.768 kHz crystal on expanded Cubo CD32 PCB photos
and check the device hookup in pinned `cubo.cpp` and WinUAE.

## Current implementation choice

No driver yet. Do not guess an RTC chip or wire it to host wall-clock time.
