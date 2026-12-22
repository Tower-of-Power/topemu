---
system: 32x
component: "SH-2 BSC / boot ROM"
question: "What values does the 32X mask boot ROM actually write into the SH-2 BSC registers (BCR/WCR/MCR)?"
impact: high
impact_note: "all 32X wait costs inherit from it"
---
# U-0038 — BCR/WCR/MCR values written by the 32X boot ROM

- System: `32x`
- Component: SH-2 BSC / boot ROM
- Impact: **high** — all 32X wait costs inherit from it
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What values does the 32X mask boot ROM actually write into the SH-2 BSC registers (BCR/WCR/MCR)?

## Why it matters

Sega's model says only the external WAIT pin inserts waits after boot. If the boot ROM leaves non-zero BSC waits, every cost in the MAR-32 wait table is understated. Emulators currently hardcode the ASIC table on Sega's sentence alone, unchecked against the mask ROM.

## What the references say

- **docs/research/sh2-deep-dive.md, §6.1 and §9 item 13** — 'What the 32X boot ROM actually writes into BCR/WCR/MCR was not extracted... (`unknown`).' with the explicit boundary: 'Do not disassemble the mask ROM to close this inside a behaviour spec; it needs a stated dump and a review.'

## How it could be settled

Document/dump route, not a console measurement: disassemble the mask boot ROM from a stated, lawfully held dump under separate review (outside a behaviour-spec pass), and record the BSC writes with addresses. No E1.7 ROM can read BSC state before the boot ROM has already run. Not a hardware-lab queue item.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
