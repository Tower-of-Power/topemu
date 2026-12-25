---
system: n64
component: Serial interface
question: "What do the 4-byte transfer registers of the serial interface do, and what do the memory address and the transfer registers read after a transfer?"
impact: low
impact_note: "no known software uses the 4-byte transfers or reads these registers"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5158 — Serial interface 4-byte transfers and readback

## What is known

The *Serial Interface* page of the N64brew wiki (revision 5663) lists two registers for 4-byte transfers next to the two for 64 bytes. It states neither which PIF RAM word they move nor what any of the four registers reads. Of the memory address it says that it is updated during a transfer from the PIF and points to the last word written at the end. It does not say so for the other direction, and no test confirms it.

## Current code path

`crates/top-n64/src/si.rs` ignores writes to the 4-byte registers, reads all four as zero and keeps the memory address.

## How to settle

A test ROM on a console that starts each transfer and reads every register afterwards.
