---
system: sms / gg
component: "Pause and Start"
question: "Is physical Pause immediate or sampled at VBlank end on each SMS revision?"
impact: medium
impact_note: "NMI timing"
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0455 — Pause NMI sampling

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Is physical Pause immediate or sampled at VBlank end on each SMS revision? Does GG SMS-mode Start have the same timing?

## Why it matters

A short pulse entirely between VBlanks distinguishes the two models.

## What the references say

Sega specifies normal Z80 NMI entry and a single request while Pause is held, without specifying the sampling tick. [SMS manual, NMI](https://www.smspower.org/Development/SMSOfficialDocs) (official). MAME samples SMS Pause and GG SMS-mode Start at VBlank end. `ref: mame@14a711c:src/devices/video/315_5124.cpp:538-564`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:148-178` (single-source).

## How it could be settled

Drive a short press at known raster positions, scope the switch and CPU NMI, and record the time to the next accepted interrupt. Repeat in GG native and SMS modes.

## Current implementation choice

SMS2 chooses the timestamped input press edge before CPU interrupt acceptance at that tick (§4). Release re-arms, and leaves pending service intact. Native GG Start never requests NMI. GG SMS-mode Start provisionally uses a VBlank-end sample.
