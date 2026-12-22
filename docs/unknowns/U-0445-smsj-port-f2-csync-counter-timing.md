---
system: sms
component: "C-Sync counter"
question: "Which C-Sync edge advances the 12-bit counter on a Japanese SMS?"
impact: low
impact_note: "FM counter phase"
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0445 — Japanese SMS C-Sync counter timing

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Which C-Sync edge advances the 12-bit counter on a Japanese SMS? Does it count vertical serrations and when is its phase reset?

## Why it matters

An $F2 read can distinguish pulse division from an approximation based on scanlines.

## What the references say

The [audio control description](https://www.smspower.org/Development/AudioControlPort) attributes bits 7/6/5 to counter bits 11/7/3 (single-source). MAME and ares expose those bits and set bits 4–2 low. GPGX supplies only the two routing bits. MiSTer's FM read supplies fixed high upper bits. `ref: mame@14a711c:src/mame/sega/sms_m.cpp:383-409`, `ref: ares@99a40a4:ares/ms/cpu/memory.cpp:134-145`, `ref: Genesis-Plus-GX@2499cd3:core/memz80.c:589-597`, `ref: mister-sms@bb77fbd:rtl/system.vhd:1391-1392` (single-source each).

## How it could be settled

Trace composite sync and $F2 for more than 4096 lines including vertical sync, warm reset and power-up.

## Current implementation choice

For the built-in Japanese FM profile expose the routing latch in bits 1–0, zero in 4–2 and the three selected counter bits. Use one increment per line provisionally.
