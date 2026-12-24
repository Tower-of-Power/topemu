---
system: cd32
component: "Paula disk controller"
question: "What does the disk controller of the CD32 read with no drive connected?"
impact: low
impact_note: "only software that starts disk DMA on the console"
filed_from: "[Paula disk controller](../../crates/top-paula/src/disk.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4992 — The read line of the disk controller without a drive

- **Question** — Is the read line of the disk controller low, high or noisy on the board of the console, and at which rate does the controller take bits when no drive gives it a clock? And which of its three slots does a disk write use when fewer than three words are wanted?
- **Why it matters** — A disk read without the sync word ends after a time that depends on the rate, and `DSKSYN` depends on the level.
- **What the references say** — WinUAE, at the revision of the [reference note](../research/cd32/references.md), has the level as a property of the board. Its default is low, and its preset for the console does not change it. vAmiga reads zeros without a drive. Neither cites a measurement of this console. A published capture of an A500 shows that a read uses the last slots of the three; it does not show a write.
- **How it could be settled** — The service manual schematics show a pull-up on the line, if there is one. A test program can time a read of known length.
- **Current implementation choice** — `Disk` reads zeros, at 7 or 14 colour clocks per bit. A write wants the same slots as a read.
