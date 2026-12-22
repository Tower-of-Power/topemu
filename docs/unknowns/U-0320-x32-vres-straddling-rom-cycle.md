---
system: 32x
component: "Cartridge / VRES"
question: "What happens to a granted SH-2 ROM beat spanning VRES?"
impact: medium
impact_note: hot restart during external access
---
# U-0320 — SH-2 ROM beat spanning VRES assertion

- System: `32x`
- Component: Cartridge arbitration / VRES
- Impact: **medium** — hot restart during an external SH-2 cartridge access
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When VRES arrives after the SH-side cartridge grant but before its data effect, does the beat finish, lose its response or get retried? Which beat of a multiword fill can be the first affected?

## Why it matters

The pair can have a granted external read while the MD restarts. Completing twice or discarding a completed beat changes the cache and cartridge occupancy at a reproducible hot-reset cut.

## What the references say

Sega Hardware Manual Attachment 3 p. 1 warns of undefined cartridge data in the 128 MD CPU clocks following VRES (official). The [board spec, Hot reset and Bus timing](../../crates/top-core/src/x32/mod.rs) separates that warning from the RV stall. Neither statement identifies the outcome of an already granted beat spanning the edge (unknown). U-0049 tracks ordinary contention costs and U-0205 tracks reset retention.

## How it could be settled

Run a diagnostic from SDRAM with alternating known cartridge words, cache disabled and then with controlled line fills. Sweep a reset-button pulse relative to /CS and the SH read strobe. Capture grant, reset, data and release on a named board and compare the affected beat with the value reported by the RAM handler. Repeat with each CPU and RV=0 before testing RV transitions.

## Current implementation choice

The serial composition preserves the grant and reports an SH cartridge beat overlapping the hazard interval at its data effect. Strict inspection names this file. The value in a marked beat cannot qualify hardware behaviour. Qualify hot restart first using Sega's documented software synchronization outside the hazard interval.
