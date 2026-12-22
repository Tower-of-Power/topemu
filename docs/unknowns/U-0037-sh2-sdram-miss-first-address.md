---
system: 32x
component: "SH-2 cache / 32X SDRAM"
question: "On a cache miss not at a line start, which address does the 32X SDRAM controller see first: the Hitachi rotated fill order (A+4, A+8, A+12, A) or '..."
impact: high
impact_note: bus observers and timing both see the order
---
# U-0037 — First bus address of an SH-2 cache miss vs the 32X SDRAM burst

- System: `32x`
- Component: SH-2 cache / 32X SDRAM
- Impact: **high** — bus observers and timing both see the order
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On a cache miss not at a line start, which address does the 32X SDRAM controller see first: the Hitachi rotated fill order (A+4, A+8, A+12, A) or 'the first address specified' as a linear burst?

## Why it matters

The Hitachi fill order and the 32X 12-clock/8-word burst sentence are both official; they conflict under a linear-fill assumption. Emulators currently fill linearly (ares) and charge the burst to the wrong bus, so both visible bus order and timing are wrong in the same place.

## What the references say

- **docs/research/sh2-deep-dive.md, §5.1, §7.2 and §9 item 12** — fill rotation `official` (figure 8.4); SDRAM burst 'from the first address specified' `official` (MAR-32); 'Which address is on the bus for a miss that is not line-aligned is `unknown`.'
- **docs/research/sh2-deep-dive.md, §5.6/§7.5** — ares fills linearly +0/+4/+8/+12 and charges 12 cycles inside the generic CPU (also on cartridge misses); jgenesis charges fixed SDRAM read 10 / write 1 against manual fixed 12 / 2 (`single-source` per core).
- **docs/research/emulator-census.md, §3.1 (SH-2 row)** — Mednafen Saturn + MiSTer SH7604 + Ymir are the cache references; the 32X burst has no Saturn analogue.

## How it could be settled

Hardware-lab: logic-analyser capture of SH-2-to-SDRAM cycles during forced misses at each line offset on a real 32X, decoded against figure 8.4. An E1.7 ROM can force the misses deterministically but cannot observe its own bus order; the analyser is the settling evidence. Interim spec keeps both official sentences and flags the composition `unknown`.

## Current implementation choice

The 4d pair profile holds the pair bus through four longword results in the
chip's Hitachi-rotated order. The controller budget is the documented 12 S
clocks. The profile places each result at a three-clock interval, retaining
ownership at the three intermediate edges. This is an integration timing
choice with unknown per-beat silicon timing, not a physical bus trace.

## Epoch 26 development profile

A miss samples the whole line in its issuing turn and pays one 12-clock fill. The sampling order on physical SDRAM remains a lab question. See the peer contract.
