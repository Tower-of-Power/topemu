---
system: n64
component: PIF
question: "Which seed and checksum do the lockout chips have that are not among the six known pairs, such as those of the disk drive and of arcade boards?"
impact: low
impact_note: "no retail cartridge is affected; the disk drive's own ROM and unsigned homebrew are"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5163 — Boot codes that no known chip accepts

## What is known

The *PIF-NUS* page of the N64brew wiki lists the seed and the checksum of six pairs of chips, read 2026-12-24. The *CIC-NUS* page names more, for the disk drive's ROM (8303, 8401, 8501) and for converted disks, without either value. A console stops at a boot code whose checksum is not the one of the chip in the cartridge.

## Current code path

`Cic::recognise` in `crates/top-n64/src/cic.rs` finds the chip by computing the checksum with each seed. When none fits, `boot::direct` refuses the cartridge. It does not take a common chip instead: the seed goes into a register that the boot code uses, so a wrong one could fail much later.

## How to settle

For the disk drive, a dump of its chip or a run of its ROM on a console with the seed read from PIF RAM. Unsigned homebrew needs a decision, not a measurement: no console starts it either.
