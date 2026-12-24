---
system: n64
component: Memory map
question: "Which addresses after 0x0408_0000 reach the program counter of the signal processor, and what does an uncached store of five to seven bytes write to a device other than main memory?"
impact: low
impact_note: "no known software does either"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5169 — Odd accesses to the companion chip

## What is known

The N64brew wiki lists the program counter at `0x0408_0000`. It does not say what the next words hold or how the area repeats. For the display processor's registers it states a repeat of 32 bytes.

n64-systemtest shows that a store of eight bytes to signal processor memory keeps the upper word and loses the lower one. The processor also sends five to seven bytes at once, with `SDL` and `SDR`. No test covers these.

## Current code path

`crates/top-n64/src/board.rs` puts the program counter at each multiple of 32 bytes. The seven words between read zero and ignore writes. A store of five to seven bytes writes the upper word, as one of eight bytes does.

## How to settle

A test ROM on a console that reads the area with the signal processor halted, and one that stores with `SDL` and `SDR` at each alignment.
