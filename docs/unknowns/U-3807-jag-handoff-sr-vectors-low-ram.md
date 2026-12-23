---
system: jag
component: "Firmware handoff"
question: "On a console, what do low DRAM and the vectors that no stock ROM writes hold at handoff, and does any cartridge need `$000804` to be non-zero?"
impact: medium
impact_note: "cartridges that rely on them would fail only under an open ROM"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3807 — Status register, vectors and low RAM at handoff

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

On a console, what do low DRAM and the vectors that no stock ROM writes hold at handoff, and does any cartridge need `$000804` to be non-zero?

## Why it matters

Software that enables interrupts or takes an exception before installing vectors behaves according to what the ROM left there.

## What the references say

The [hand-over specification](../specs/jag/cartridge-handoff.md) records what both retail ROMs do. SR is `$2004` on the normal path (interrupt mask 0) and `$2704` on the path that skips the animation. SSP is `$4000` and USP is not written. On the normal path each ROM installs one interrupt vector, `$100`. Series K also writes the longs at `$0` and `$4`. These were observed in an emulator.

Virtual Jaguar's source says a cartridge waits until firmware has set the long at `$000804` (`src/core/jaguar.c:168-184`, single-source). The long read 0 after both stock ROMs in the same emulator, so the two statements conflict. The emulator clears DRAM, so it cannot show what a console holds in memory that no ROM writes.

## How it could be settled

Dump `$000000–$003FFF` at cartridge entry on a console, for each retail ROM, after a cold start. Publish only the values software can depend on. Watch reads of `$000804` in the cartridge that is said to poll it.

## Current implementation choice

None. Stock firmware decides. The open ROM fills low DRAM with fixed values and points every vector at a handler in DRAM.
