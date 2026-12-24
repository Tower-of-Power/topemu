---
system: pippin
component: "Pippin SCSI"
question: "Which SCSI controller of the I/O controller has the CD-ROM drive, and is the other one fitted?"
impact: medium
impact_note: "boot from disc"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5055 — SCSI controller of the CD-ROM drive

- **Question** — Which SCSI controller of the I/O controller has the CD-ROM drive, and is the other one fitted?
- **Why it matters** — The controllers differ in registers, interrupt and DMA channel. System software that scans both finds the drive on either one; software that names one does not.
- **What the references say** — MAME `43299ee9` lists the MESH chip among those of the board and puts the drive on it as number 3, in the block at `0x18000`; nothing answers in the block at `0x10000` (`src/mame/apple/pippin.cpp:15,191-221`). DingusPPC `82aa59be` puts the drive on the 53C94 in the block at `0x10000`, also as number 3 (`machines/machinepippin.cpp`, `cdr_config`).
- **How it could be settled** — Board photographs; the driver descriptors in the ROM.
- **Current implementation choice** — `map::DISC_SCSI` is the second controller, as in MAME.
