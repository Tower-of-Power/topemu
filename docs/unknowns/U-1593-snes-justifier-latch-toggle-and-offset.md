---
system: snes
component: "Konami Justifier"
question: "What exact edge toggles the active-gun selector (bit 28) on single and dual Justifiers, and what is the measured CRT H/V latch offset (absent from Mesen2)?"
impact: medium
impact_note: "*Lethal Enforcers* 1P/2P aiming and Stage 2 verification without a Mesen2 oracle."
filed_from: "[SNES system specification](../../crates/top-core/src/snes/sys.rs) (S-SNES-SYS #865) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1593 — Konami Justifier H/V calibration offset and active-gun toggle trigger

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES system specification](../../crates/top-core/src/snes/sys.rs), S-SNES-SYS #865, M-SNES epic #651, P-SNES-PERIF #941

## Question

On physical single (Blue) and dual daisy-chained (Blue + Pink) Konami Justifiers, does the active-gun selector (reported in 0-indexed bit 28 / 1-indexed 29th bit) toggle strictly on the falling edge of `$4016.0` (`OUT0`), on a `$4201.7` transition, or on a specific read count, and what is the measured CRT H/V counter latch offset relative to displayed pixel coordinates?

## Why it matters

Mesen2 (`20ba206`) does not implement the Konami Justifier at all, so Stage 2 (`#941`) cannot use Mesen2 as a differential oracle for *Lethal Enforcers* or Justifier fixtures and must rely on ares, bsnes v115, MAME, and hardware specs.

## What the references say

- ares (`ares/sfc/controller/justifier/justifier.cpp:22-108`, `ares/sfc/controller/justifiers/justifiers.cpp:34-132`, pin `f14ca40`) and bsnes v115 flip the active-gun selector on every falling edge of `$4016.0` (`OUT0` `1 → 0`), even with only one gun attached, report the post-toggle flag in bit 28 (identifying the gun latched during the preceding frame), and latch H/V counters at `V = Y, H = (X + 24) * 4` (`consensus` on protocol; `single-source (ares)` / bsnes lineage on exact dot offset and toggle edge).
- Fullsnes and MAME (`src/devices/bus/snes_ctrl/justifier`) agree on the 32-bit serial format (`0x000E` first 16 bits, `$55` third byte, triggers/starts in bits 24..27, previous-frame gun toggle in bit 28, toggling even with one gun connected) (`consensus`).
- Mesen2 (`20ba206`) has no Justifier implementation.

## How it could be settled

Capture `$4016.0` (`OUT0`), Port 2 `/CLK`, `D0`, and `IOBit` on a real Blue + Pink Konami Justifier pair aimed at distinct bright screen regions while issuing single and multiple manual latches per frame.

## Current implementation choice

Follow the ares / bsnes / MAME / Fullsnes consensus for the 32-bit report and falling-edge `OUT0` active-gun toggle (occurring even with a single gun), using ares's `dot = X + 24, line = Y` latch offset provisionally pending hardware capture.
