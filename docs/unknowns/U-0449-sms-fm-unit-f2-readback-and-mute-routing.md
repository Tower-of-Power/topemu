---
system: sms
component: "FM unit"
question: "On export SMS without FM, does $F2 return pad/open-bus data or fixed low bits?"
impact: medium
impact_note: audio detection
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0449 — FM presence, $F2 readback and mute routing

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

On export SMS without FM, does $F2 return pad/open-bus data or fixed low bits? On Mark III with an FM unit, what can be read back and are both audio sources ever audible together?

## Why it matters

Changing only a pad button or the controller I/O gate can change an FM detection result.

## What the references say

MacDonald's SMS2 decode makes $F2 an even pad-port mirror, with $FF when I/O is disabled. His SMS1 unclaimed read follows the last fetch. [Hardware notes §§3–4, 7](https://www.smspower.org/uploads/Development/smstech-20021112.txt) (single-source). [Audio Control Port](https://www.smspower.org/Development/AudioControlPort) reports low bits 10 on a non-Japanese SMS lacking FM, and only mutually exclusive outputs on the Mark III unit (single-source). GPGX gives $FF on the export path with FM and I/O disabled, including SMS1. `ref: Genesis-Plus-GX@2499cd3:core/memz80.c:610-626` (single-source).

## How it could be settled

On stock export SMS1 and SMS2 vary pad bits 1–0 and $3E bit 2 independently while reading $F2 with immediate and register-indirect instructions. Record board identity. Repeat the mode/mix sweep on a genuine Japanese SMS and Mark III add-on.

## Current implementation choice

SMS2 demo chooses the documented broad pad decode when enabled and $FF otherwise. Follow the separate SMS1, GG/PBC, built-in FM and external FM rows in §6.2. No audio-control latch exists on the FM-absent demos.

The Japanese SMS board mix provisionally uses one milli-level of digital mix per YM2413 output code after removing the shared sign contribution. Relative PSG and FM gain on the analogue board needs measurement.
