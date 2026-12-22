---
system: ngp
component: "Chip selects"
question: "How are CS2/CS3, CSX and WAIT wired, and what happens on overlaps or non-default profiles?"
impact: medium
impact_note: "direct bus-controller programming"
---
# U-1326 — Chip selects

## Question

How are CS2/CS3, CSX and WAIT wired, and what happens on overlaps or non-default profiles?

## Why it matters

Cartridge or peripheral selection and wait state extensions may change when software reprograms the CS controller.

## What the references say

Toshiba TMP95C061 §3.6 specifies programmable waits and generic CS2 fallback. ares `cpu/memory.cpp:28–46,242–323` guesses the NGP CS2 lower bound, swaps fixed wait codes 0 and 1 relative to Toshiba, omits external WAIT and assumes CS2/CS3/CSX have no devices. The inspected SNK firmware enables CS0/CS1 in wait code 3, which agrees in both sources. The [system spec](../../crates/top-core/src/ngp/mod.rs) pins the reference revisions.

## How it could be settled

Probe chip-select and WAIT pins on a retail board while cycling each wait code and deliberately overlapping select regions. Record bus cycles before the first firmware configuration write.

## Current implementation choice

Apply Toshiba wait-code definitions and use the ares board decode where no NGP-specific data is available.

The debugger's Code/Data Logger and physical memory views (`crates/top-session/src/debug/ngp_cdl.rs`) place cartridge flash by the boot mapping, CS0 at `$200000` and CS1 at `$800000`. They ignore a firmware that moves or disables a window, so a byte reached through a moved window gets no flag.
