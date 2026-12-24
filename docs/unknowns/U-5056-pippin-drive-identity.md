---
system: pippin
component: "CD-ROM drive"
question: "What does the drive answer to INQUIRY and MODE SENSE, what sense data does it give without a disc, and which commands of the maker does the software use?"
impact: medium
impact_note: "boot from disc; the disc driver may refuse a drive that it does not know"
filed_from: "[Pippin disc](../../crates/top-machine-pippin/src/disc.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5056 — Pippin: identity of the CD-ROM drive

- **Question** — (a) The strings and flags of INQUIRY. (b) The mode pages, with the one that names Apple. (c) The additional sense code of a drive without a disc. (d) Which commands of the maker (`0xC0` to `0xCE`) the ROM and the disc driver send, and whether this drive has them.
- **Why it matters** — Apple's driver looks at the identity before it takes a drive. With another sense code it may take an empty drive for a damaged disc.
- **What the references say** — A photograph of an opened Atmark shows a Matsushita CR-504-L, a 4× drive (<https://retrostuff.org/2019/09/15/pippin-atmark-pa-82001-s-monitoring-unit/>, read 2026-12-24). MAME `43299ee9` runs the firmware of this drive, which Apple sold as the AppleCD 600i, so its source has no strings; the name of the firmware file ends in `4.0i` (`src/devices/bus/nscsi/cr504.cpp`). DingusPPC `82aa59be` (`devices/common/scsi/scsicdrom.cpp`) and ClassicMac `980eb68d` (`pippin/README.md`) answer as a Sony CDU-8003A, revision 1.9a, which is another drive. MAME's model of an older Apple drive (`src/devices/bus/nscsi/cd.cpp`) gives the code `0xB0` without a disc, and says that the system asks to format the disc when it reads the standard `0x3A`. The same file has a mode page `0x30` with the name of Apple; ClassicMac has a page `0x31` that starts with `.App` (`pippin/qemu-pippin-scsi-cd.patch`).
- **How it could be settled** — INQUIRY, MODE SENSE and REQUEST SENSE of a CR-504 from a Pippin or an AppleCD 600i; the firmware image, SHA-1 `ec3b3031742807924c6259af865e701827208fec`; the disc driver in the ROM.
- **Current implementation choice** — `MATSHITA`, `CD-ROM CR-504-L`, revision `4.0i`, SCSI-2, no flags. Mode page `0x30` with the name of Apple, and page `0x0E` of the audio outputs with the defaults of the standard. Sense code `0xB0` without a disc. No command of the maker: the drive refuses them.
