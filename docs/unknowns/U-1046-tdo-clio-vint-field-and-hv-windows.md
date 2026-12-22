---
system: tdo
component: "CLIO video sync / VINT"
question: "Are `VINT0`/`VINT1` field-gated by `F0` or fired every field, what is their exact `HCNT` phase, and do `VCNT` values 0..3 exist across NTSC/PAL sync windows?"
impact: high
impact_note: "frame pacing, tearing and VDLP alignment"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) and [DSPP](../../crates/top-dspp/src/lib.rs) specifications (issue #442) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1046 — CLIO VINT0/VINT1 field gating, HCNT trigger phase, and H/V wrap windows

- System — `tdo`
- Impact — high
- Source keys and contract — CLIO specification (`crates/top-clio/src/lib.rs` §3), S-CLIO-DSPP #442, M-3DO epic #422

## Question

Do `VINT0` (`0x0008`) and `VINT1` (`0x000C`) fire on every field or are they gated by `F0` (even vs odd field), what is the exact `HCNT` trigger phase and scanline numbering (`0..262` vs `4..266`), and how do `HCNT`/`VCNT` behave across NTSC/PAL sync windows and `HDELAY` changes?

## Why it matters

Every 3DO game synchronizes frame swaps, CEL lists, and VDLP updates to `VINT0`/`VINT1` and `VCNT`. Field-gating errors halve frame rates or cause tearing and VDLP misalignment.

## What the references say

The 1993 Opera Hardware Specification (§2.5 p. 29, §3.11.1 p. 71, `official`) states that `VINT0`/`VINT1` trigger at `HCOUNT(4..6)` on the programmed scanline (waiting for the next field if already passed), that `HCNT` restarts at `0` (window `1400..1800`, self-restart `1800`), and that `VCNT` restarts at `4` (counts `0..3` do not exist; window `260..2047`, self-restart `2047`, toggling `F0`). Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_3do.c:197-203`, `libopera/opera_clio.c:735-752`, `single-source (Opera)`) counts `VCNT` from `0..262` (NTSC) / `0..311` (PAL) and fires both `VINT0` and `VINT1` on every field. MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do_clio.cpp:837-840`, `single-source (MAME)`) fires only `VINT1` on every field. 3DOessence notes (archived on 3dodev.com `memory_mappings`) claim `VINT0` is even-field only and `VINT1` is odd-field only, while noting that enforcing this halves game speed in emulators.

## How it could be settled

Run a 3DO probe on NTSC and PAL consoles that logs `(VCNT, HCNT, F0)` inside `VINT0` and `VINT1` FIQ handlers across consecutive fields, polls `VCNT` through vertical blank to observe the minimum and maximum values (confirming whether `0..3` appear), and sweeps `VINT0`/`VINT1` writes just before and after `HCNT = 4..6`.

## Current implementation choice

Fire both `VINT0` and `VINT1` on every field on scanline match as Opera libretro does, using the official 11-bit mask (`0x7FF`) and `VCNT` bit 11 `F0` parity, until hardware captures confirm the exact `HCNT` phase and `VCNT` minimum.
