---
system: n64
component: PIF
question: "Which values do the processor registers have at the end of the PIF boot ROM, other than the documented ones, and which of these does software read?"
impact: low
impact_note: "direct boot only; the boot ROM itself sets them"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5164 — Registers after the boot ROM

## What is known

libdragon documents registers 9, 10, 11 and 31 at the end of the boot ROM, and what registers 19 to 23 hold. The stack pointer, two system control registers and the device registers are in the first stage that the N64brew wiki describes. The other general registers hold what the checksum of the boot code left, so they differ by cartridge. No source says which `Count` value the cartridge sees.

PIF RAM is known: the PIF takes the word about the cartridge back and clears the upper half of the command byte before the cartridge's code runs (disassembly of the PIF firmware, `boot` in `cmodel.c`; `doc-verified`).

## Current code path

`crates/top-n64/src/boot.rs` sets the documented registers and leaves the others at their reset value, zero. PIF RAM is zero.

## How to settle

A run of the boot ROM in Exact, once an image is available, stopped at the entry of the cartridge's boot code.
