---
system: pippin
component: "Pippin SCSI"
question: "Which SCSI controller of the I/O controller has the CD-ROM drive, and is the other one fitted?"
impact: resolved
impact_note: "the drive is on MESH; only the presence of the other controller is open"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5055 — SCSI controller of the CD-ROM drive

- **Question** — Which SCSI controller of the I/O controller has the CD-ROM drive, and is the other one fitted?
- **Why it matters** — The controllers differ in registers, interrupt and DMA channel. System software that scans both finds the drive on either one; software that names one does not.
- **What the references say** — MAME `43299ee9` lists the MESH chip among those of the board and puts the drive on it as number 3, in the block at `0x18000`; nothing answers in the block at `0x10000` (`src/mame/apple/pippin.cpp:15,191-221`). DingusPPC `82aa59be` puts the drive on the 53C94 in the block at `0x10000`, also as number 3 (`machines/machinepippin.cpp`, `cdr_config`). ClassicMac `980eb68d` also puts the drive on MESH, as number 3, and answers zero in the block at `0x10000` (`pippin/hw_misc_macio_grandcentral.c`). This departs from DingusPPC, on which it is otherwise based. It states no source, and it is later than MAME. The Open Firmware of two consoles lists one SCSI controller, MESH at `0x18000`, with a disc and a tape node under it, and its short name for the internal SCSI bus points there (<https://blitter.net/blog/2018/09/24/exploring-the-pippin-roms-part-5-open-firmware/>, read 2026-12-24). It has no entry for a controller at `0x10000`. So the drive is on MESH.
- **How it could be settled** — For the other controller: board photographs.
- **Current implementation choice** — `map::DISC_SCSI` is the second controller, as in MAME.
