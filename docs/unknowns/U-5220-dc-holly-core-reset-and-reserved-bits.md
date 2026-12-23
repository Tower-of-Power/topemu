---
system: dc
component: "Holly CORE registers"
question: "Which reset values, reserved-bit read-backs and burst or SDRAM field layouts do the CORE registers have beyond the rows the skeleton asserts?"
impact: medium
impact_note: "boot ROM video set-up and register read-back tests"
filed_from: "[Holly specification](../../crates/top-holly/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5220 — CORE register reset values and reserved bits

## Question

For every CORE register: the value after power-on reset, which bits store a write, and what the reserved bits return. The skeleton asserts a reset value only for the rows marked `Some` in `core_regs::REGISTERS`, and stores every written word unchanged. The field layouts of `FB_BURSTCTRL`, `SDRAM_REFRESH`, `SDRAM_ARB_CFG` and `SDRAM_CFG`, the read-back of the three trigger registers, and the identity values of other silicon revisions are also open.

## Why it matters

The boot ROM programs the video timing from reset; a register test program reads back what it wrote. A wrong mask shows as a failed self-test, a wrong reset value as a wrong first frame.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, CORE register list: gives a reset value and a bit layout per register (official). The values in the skeleton were written from memory of that list (confidence medium) and must be re-read.
- Public hardware notes (Marcus Comstedt, *Dreamcast Programming*): list the registers a program normally sets, without reset values (single-source).

## How it could be settled

Re-read the register list and fill the table. Then a register read-back test program on hardware: write all ones and all zeros to each offset and log the result.

## Current implementation choice

`CoreRegs::power_on` uses the documented values it has and zero elsewhere; `CoreRegs::write` stores the word unchanged; unmapped offsets read zero.
