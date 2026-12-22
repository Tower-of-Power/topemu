---
system: a5200
component: 5200 physical cold state
question: "What initial DRAM distributions, register or latch values and bus retention patterns recur on each board before the BIOS executes?"
impact: low
impact_note: "one prototype hangs on some RAM contents; the default pattern avoids it"
filed_from: "[5200 board](../../crates/top-core/src/a5200/mod.rs) and [cartridge](../../crates/top-cart/src/a5200/mod.rs) specifications (#466)"
---
# U-1951 — 5200 physical cold state

## Question

What initial DRAM distributions, register or latch values and bus retention patterns
recur on each board before the BIOS executes?

## Why it matters

The monitor clears only page zero and `$3000-$3CFF`, so a game sees the rest of the
cold DRAM. The *Final Legacy* prototype reads `$0249` before it writes it: with `$3E`
there, its next indexed fill wraps over page zero and the picture stays black. MAME does
the same when that one byte is set before reset. Diagnostic cartridges can also skip the
monitor.

## What the references say

Atari FD100127, June 1983 ECN #0036, §§1–2 describes the chips, DRAM and reset circuit.
Altirra 4.40 exposes selectable memory fill patterns, including a 5200 wiring pattern
(`src/Altirra/source/simulator.cpp:169-174,2174-2235,5975-5998`). Atari800 clears RAM in
`src/memory.c:197-220` at c85992c. These emulator defaults do not prove a silicon start
value.

## How it could be settled

Capture initial RAM and register reads from a minimal diagnostic cart across complete
cold starts and short interrupted power cycles, with board and DRAM markings recorded.

## Current implementation choice

Use the chip-defined reset contract. DRAM starts in stripes of four `$FF` bytes and four
`$00` bytes, as Altirra's 5200 pattern does. Other undefined board state takes
deterministic seed-derived values. Start the selected BIOS at the CPU reset vector.
