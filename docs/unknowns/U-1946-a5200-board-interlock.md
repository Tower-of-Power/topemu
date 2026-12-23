---
system: a5200
component: "5200 insertion and power-interlock timing"
question: "How do the interlock, system reset and supply rails sequence on insertion, removal and short contact interruptions for each board?"
impact: low
impact_note: "hot insertion only"
filed_from: "[5200 board](../../crates/top-core/src/a5200/mod.rs) and [cartridge](../../crates/top-cart/src/a5200/mod.rs) specifications (#466)"
---
# U-1946 — 5200 insertion and power-interlock timing

## Question

How do the interlock, system reset and supply rails sequence on insertion, removal and
short contact interruptions for each board?

## Why it matters

A hot-swap or debugger reset can look like a different event to the cartridge and BIOS
if volatile state is retained.

## What the references say

The Altirra Hardware Reference Manual, 2026-01-02, §13.2 and Claus Buchholz,
A.N.A.L.O.G. #15, January 1984, identify the interlock. Atari FD100127, June 1983 ECN
#0036, §2 gives board circuitry. Altirra 4.40
(`src/Altirra/source/simulator.cpp:3170-3176,3225-3230`) uses a synthetic cartridge when
empty.

## How it could be settled

Instrument the interlock, cartridge supply and CPU RESET on each revision during
controlled insertion and removal.

## Current implementation choice

Stop execution when there is no cartridge and perform a cold start when power returns.
Keep rainbows, diagnostics and other monitor behaviour under the chosen BIOS.
