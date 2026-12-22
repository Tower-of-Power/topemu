---
system: neogeo
component: "Slot switch side effects"
question: "When the BIOS writes 380021, which data bits select the slot, what happens for an absent slot, do the P bank latch and the Z80 bank registers (both on the cartr..."
impact: medium
impact_note: "multi-slot boards (MV-2F, MV-4F, MV-6F) and their BIOS slot menu"
filed_from: "Neo Geo MVS specification ([`mvs.rs`](../../crates/top-neogeo/src/mvs.rs), [`rtc.rs`](../../crates/top-neogeo/src/rtc.rs), [`card.rs`](../../crates/top-neogeo/src/card.rs), [`slots.rs`](../../crates/top-neogeo/src/slots.rs); issue #845) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2455 — Slot switch side effects

- System — `neogeo`
- Impact — medium
- Source keys and contract — S-NG-MVS `crates/top-neogeo/src/slots.rs` slot-switch contract and quirks 1–6, issue #845, M-NG plan

## Question

When the BIOS writes 380021, which data bits select the slot, what happens for an absent slot, do the P bank latch and the Z80 bank registers (both on the cartridge) keep their values, are the Z80 and the YM2610 reset, and does the Z80 low ROM follow latch Q5?

## Why it matters

A multi-slot cabinet switches cartridges at every slot change in the BIOS menu; a wrong reset or ROM source breaks sound or banking in the newly selected game.

## What the references say

- MAME selects only fitted slots, resets the P bank and the Z80 banks (its comment calls the Z80 start banks a hack), resets the Z80 (with a question in its comment) and the YM2610, and re-selects the cartridge M1 for the Z80 whatever Q5 says (`mame@7713cf71:src/mame/snk/neogeo.cpp:976-984,1300-1352,1392-1422`).
- FBNeo maps values at or above its slot count to slot 0, resets the P and Z80 banks, keeps the Q5 selection, resets neither the Z80 nor the YM2610, holds the Z80 on an empty slot and clears part of its VRAM copy (`FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:1159-1286,2130-2138`).
- Geolith emulates one slot only. S-NG-CART places the P bank latch on the PROG board and the NEO-ZMC on the CHA board, which suggests per-cartridge state on hardware.

## How it could be settled

On an MV-2F or MV-4F with two banked cartridges: switch slots under BIOS control and with a test program, observing P window contents, Z80 activity and the YM2610 state across each switch.

## Current implementation choice

MAME: a value below the slot count selects that slot, others are ignored; same-slot writes do nothing; P bank and Z80 banks reset; Z80 and YM2610 reset; Z80 low ROM switched to the cartridge M1; empty slot reads all ones.
