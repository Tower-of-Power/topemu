---
system: gb
component: "DMG OAM corruption"
question: "Which address does the SM83 drive in the internal cycle of JR and JR cc, which combined events do reads and writes with an incrementing or decrementing address, POP,..."
impact: high
impact_note: "The OAM corruption bug changes sprite data in DMG games that execute INC/DEC rr or push and pop with a..."
filed_from: "[SM83 CPU spec](../../crates/top-sm83/src/lib.rs) (issue #753) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2003 — OAM corruption bus-event details

- System — `gb`
- Impact — high
- Source keys and contract — SM83 CPU specification (`crates/top-sm83/src/lib.rs`), R-SM83 #753, M-GB epic #742

## Question

Which address does the SM83 drive in the internal cycle of JR and JR cc, which combined events do reads and writes with an incrementing or decrementing address, POP, RET and instruction fetches from OAM raise, in which T-cycle of the M-cycle does each event land, where does the stack-pointer event of interrupt dispatch fall, and which models (MGB, SGB, SGB2, CGB, AGB) have the bug?

## Why it matters

The OAM corruption bug changes sprite data in DMG games that execute INC/DEC rr or push and pop with a pointer in $FE00–$FEFF during mode 2, and in Blargg `oam_bug`. The CPU spec fixes the event shape; the PPU spec (R-PPU) turns events into patterns.

## What the references say

SameBoy raises a write-type event for the idle cycles of INC rr, DEC rr, PUSH, CALL, RST, LD SP,HL and dispatch, uses the incremented PC for JR e and the target for JR cc, treats reads and writes in the window as read-type and write-type, and ignores events on CGB and AGB (`Core/sm83_cpu.c:326–334,1671–1700`, `Core/memory.c:93–233`). It leaves T-cycle placement as an untested item. Pan Docs lists extra corruptions for HL+/HL-, POP, RET and fetch from OAM (`src/OAM_Corruption_Bug.md`). gb-ctr shows the JR internal-cycle address as derived from PCH and the bus at $0000 for ADD HL,rr, ADD SP,e and the internal cycles of JP and RET (`chapter/cpu/instruction-set.typ`). Blargg `oam_bug` covers DMG only (readme).

## How it could be settled

Run `oam_bug` subtests and mealybug-tearoom style probes on DMG, MGB and CGB hardware with each instruction class and every PPU row; capture the address bus during JR and during dispatch.

## Current implementation choice

SameBoy's event set (the SM83 spec §10) with the bus-event shape carrying the IDU operation so R-PPU can add the Pan Docs combinations.
