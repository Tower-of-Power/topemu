---
system: 3do
component: "ARM60 abort wiring"
question: "Do non-Panasonic boards strap `LATEABT = 1` like FZ-1/FZ-10, and does MADAM assert `BITE` abort on byte writes to hardware?"
impact: medium
impact_note: "Data Abort base-register unwind and illegal MMIO writes"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1019 — LATEABT strapping on non-Panasonic boards and MADAM BITE abort

- System — `3do`
- Impact — medium
- Source keys and contract — ARM60 specification (`crates/top-arm/src/armv3.rs` notes 9, 10, 13), M-3DO epic #422, issue #436

## Question

1. Do GoldStar (GDO-101M / GDO-202M), Sanyo (TRY IMP-21J), and Creative 3DO Blaster boards strap ARM60 pin 16 (`LATEABT`) HIGH (`+5V`) identically to Panasonic FZ-1 and FZ-10?
2. Does MADAM/ANVIL silicon assert `ABORT` (`AbortBits` bit 9 `BITE`) on CPU byte writes (`STRB`) to MADAM/CLIO register space, and do any Portfolio kernel paths rely on `LATEABT = 1` base-register unwind?

## Why it matters

With `LATEABT = 1`, an aborted `LDR`/`STR` commits its modified base register and the Portfolio Data Abort handler must unwind it; with `LATEABT = 0` (which MAME currently uses), base writeback is suppressed, causing double-unwind or corrupted pointers if a handler expects Late Abort.

## What the references say

- Panasonic FZ-1 Main Logic Board schematic (p.9, `IC100`) and Panasonic FZ-10 EU Service Manual schematic (p.24, `IC100`): both strap pin 16 `LATEABT` directly to `+5V`. Confidence: `official`.
- Opera Hardware Specification (18 Aug 1993, §2.4.1 p.26–27) and Hardware Addresses (20 Oct 1993, `AbortBits` bit 9 `BITE`): specify `ABORT` on byte writes to MADAM or CLIO hardware registers. Confidence: `official`.
- MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do.cpp:569, 593`): sets `PROG32` and `DATA32` high via `set_config_pins(true, true)` but leaves `COPRO_CTRL_LATE_ABORT` clear (Early Abort). Opera (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_arm.c:1851-1895, 2173-2198`) suppresses base writeback on abort and silently ignores byte writes to MADAM/CLIO. Confidence: `single-source` each.

## How it could be settled

Inspect continuity of ARM60 pin 16 (`LATEABT`) to `+5V` on GoldStar/Sanyo/Blaster PCBs (or run a test CD-R executing post-indexed `LDR`/`STR` against a fenced or invalid address and logging `Rn` inside the Data Abort handler, plus a `STRB` to MADAM/CLIO checking `AbortBits`).

## Current implementation choice

Not yet implemented (spec only; I-ARM60 #582). The specification sets `LATEABT = 1` (Late Abort) as the 3DO hardware contract based on the official FZ-1 and FZ-10 schematics.
