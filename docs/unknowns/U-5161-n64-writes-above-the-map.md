---
system: n64
component: Memory map
question: "Does a processor write to a physical address from 0x8000_0000 on stop the processor, as a read does?"
impact: low
impact_note: "only software with a wild pointer writes there"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5161 — Writes above the memory map

## What is known

The *Memory map* page of the N64brew wiki says two things. Its table says that any access from `0x8000_0000` on stops the processor, a read or a write. Its section on the range says that writes are ignored and that reads stop the processor. For the two gaps below that address there is only the first statement.

## Current code path

`ANSWERS` in `crates/top-n64/src/map.rs` has a row of its own for the range. It follows the table, as the reference emulator ares does: a write stops the processor.

## How to settle

A test ROM on a console that writes a word there through a 64-bit address and then changes the picture.
