---
system: snes
component: "Cx4 board latches, reset and IRQ acknowledgement"
question: "Does the dual-ROM board switch mask-ROM selects, and what are the reset and IRQ acknowledgement edges?"
impact: medium
impact_note: "affects X2 bank reads and IRQ delivery."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3034 — Cx4 board latches, reset and IRQ acknowledgement

- System — `snes`
- Impact — medium
- Source keys and contract — [Cx4 specification](../../crates/top-core/src/snes/chips/cx4.rs), behaviour 8, S-SNES-CX4 #913, M-SNES epic #651

## Question

Does the dual-ROM board expose a software-controlled second mask-ROM select, how does it mirror the second mask ROM, and which state and IRQ transitions occur on reset, halt and acknowledgement?

## Why it matters

Second-ROM selection would affect the upper part of X2's PRG. Reset, IRQ masking and acknowledgement can change when a host interrupt handler runs or re-enters.

## What the references say

Mesen2 initializes the waits to 3 and single-ROM readback to 1, stores $7F52 bit 0 without using it for mapping, and separates the IRQ latch from the S-CPU level (`Cx4.cpp:54–61,398–423`, `Cx4.Instructions.cpp:637–644`). Its padding repeats the first 4 KiB of X2's second mask ROM in the last 512 KiB of the 2 MiB aperture (`Core/SNES/BaseCartridge.cpp:418–439`). ares and bsnes v115 mirror the whole tail and read back $7F52 with the second-ROM read gate inactive (`memory.cpp:42–51` in each SNES Hitachi DSP wrapper). Fullsnes lines 4646–4647 reports a tentative $7F48 second-ROM enable and notes that it is inconsistent with observed usage.

## How it could be settled

Probe the two ROM chip selects and address lines on SHVC-2DC0N-01 while reading through the upper 512 KiB before and after $7F48 and $7F52 writes. Capture the IRQ pin and status reads across cold boot, warm reset, suspend, halt and both IRQ acknowledgement writes on each board.

## Current implementation choice

Keep board PRG decoding fixed across latch writes and use the Mesen2 padding and reset/control models from notes 7 and 8. Track the device IRQ latch and host line independently.
