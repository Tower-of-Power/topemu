---
system: 32x
component: "Cartridge save via 32X"
question: "Can either SH-2 reach an MD cartridge save device, in each RV/bank state?"
impact: medium
impact_note: "32X titles with MD-side saves"
---
# U-0262 — Cartridge save access from the 32X side

- System: `32x`
- Component: Cartridge save via 32X
- Impact: **medium** — 32X titles with MD-side saves depend on which master may reach the device in each adapter state
- Source keys: known-bugs 32X-022, an SH-2 cartridge save-write probe whose upstream removed the direct SH-2 path (`single-source`).

## Question

With a 32X attached, in each `RV` and bank state, can either SH-2 read or write an MD cartridge save device, or is save access exclusive to the 68000 path?

## Why it matters

The cartridge spec requires save accesses to follow the MD bus-owner rules, but no source read for R131 states the SH-2 side directly. An emulator that silently allows SH-2 save writes — as an older core did before upstream removed the path — passes software that real hardware rejects.

## What the references say

- **known-bugs 32X-022** — an older emulator allowed writes directly from SH-2 to cartridge save; upstream removed that path. Recorded as unverified (`single-source`).
- **This spec** — save windows are specified only on the 68000 and banked-Z80 paths; the 32X spec owns the adapter windows (`single-source` by construction).

## How it could be settled

Run a self-measuring probe on a 32X with a save-carrying cartridge: attempt SH-2 reads and writes of the save window in each `RV` state, log what the 68000 observes, and repeat across a reset.

## Current implementation choice

The 4e-2a arbiter keeps persistence on the MD side. A selected save lane
on a direct SH read is treated as unsupported and returned as open bus.
The SH path performs no cartridge writes.
