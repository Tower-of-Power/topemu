---
system: sms / gg
component: "PSG startup"
question: "Which PSG register, attenuation, noise seed and oscillator phase are present before the first PSG write on SMS1, SMS2 and twin-ASIC GG?"
impact: low
impact_note: first sound phase
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0458 — SMS and Game Gear PSG power-on state

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Which PSG register, attenuation, noise seed and oscillator phase are present before the first PSG write on SMS1, SMS2 and twin-ASIC GG?

## Why it matters

A data byte written without a preceding latch write affects the initially selected register. Audible silence alone cannot establish that register.

## What the references say

Sega specifies GG power-on silence. [GG PSG manual](https://www.smspower.org/Development/GGOfficialDocs) (official). GPGX's latch-3 report concerns 315-5313A on MD. MAME assigns register 3 and muted levels to its Sega variant. The die-derived MD model clears then seeds its shift register. [MD PSG reset](../../crates/top-psg/src/lib.rs), `ref: Genesis-Plus-GX@2499cd3:core/sound/psg.c:119-140`, `ref: mame@14a711c:src/devices/sound/sn76496.cpp:238-258` (single-source per model).

## How it could be settled

Apply a data byte before a latch byte at cold boot on each board, then unmute selected channels and record relative phase. Repeat across cold starts.

## Current implementation choice

Use the exact §3.2 demo seed, including attenuation 15, noise shift register $8000 and selected register zero.
