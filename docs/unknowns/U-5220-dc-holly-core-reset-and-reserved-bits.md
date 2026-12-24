---
system: dc
component: "Holly CORE registers"
question: "What do the reserved bits and the trigger registers of the CORE return, and which reset values does the manual not print?"
impact: medium
impact_note: "boot ROM video set-up and register read-back tests"
filed_from: "[Holly specification](../../crates/top-holly/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5220 — CORE register reset values and reserved bits

## Question

Which bits of a CORE register store a write, and what do the reserved bits return? What do `STARTRENDER`, `TA_LIST_INIT`'s other bits and `TA_LIST_CONT`'s other bits read as? What are the reset values of the rows marked `None` in `core_regs::REGISTERS` (`TEST_SELECT`, `SPG_TRIGGER_POS`, `TA_NEXT_OPB`)? Which identity values and reset values do other silicon revisions have?

## Why it matters

The boot ROM programs the video timing from reset; a register test program reads back what it wrote. A wrong mask shows as a failed self-test, a wrong reset value as a wrong first frame.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, §8.4.2 and §8.4.3: a reset value and a bit layout per register (official). They are in `core_regs.rs`. §8.4 says that unused bits must be written as 0 and read as an undefined value. §9 lists the revision numbers `01`, `10` and `11` of `REVISION` with `02`, `08`, `09`, `0A` and `0B` of `SB_SBREV`.
- Public hardware notes (Marcus Comstedt, *Dreamcast Programming*): list the registers a program normally sets, without reset values (single-source).

## How it could be settled

A register read-back test program on hardware: write all ones and all zeros to each offset and log the result.

## Current implementation choice

`CoreRegs::power_on` uses the documented values and zero for the three rows without one; `CoreRegs::write` stores the word unchanged; unmapped offsets read zero.
