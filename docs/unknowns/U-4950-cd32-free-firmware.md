---
system: cd32
component: "Free replacement firmware"
question: "Does the AROS ROM boot CD32 discs, and how many titles work with it?"
impact: low
impact_note: "whether the console can start without the original firmware"
filed_from: "[CD32 research note](../research/cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4950 — AROS as CD32 firmware

- **Question** — The original firmware is copyrighted. The source of AROS has the parts a free replacement needs: a driver for the CD32 drive, one for the save memory behind Akiko, and the pad code of `lowlevel.library`. It is not known whether a ROM image built from it starts a CD32 disc, with or without the trademark file, and how many titles run.
- **Why it matters** — It decides whether the desktop may offer a free alternative.
- **What the references say** — Read at the revision of the [reference note](../research/cd32/references.md), under `arch/m68k-amiga`: `devs/cd/cd32.c`, `nvdisk/akiko.c` and `lowlevel/readjoyport.c`. Its licence, the AROS Public License 1.1, is based on the MPL and allows redistribution. Emulator documentation calls the compatibility of AROS low to fair and does not mention the CD32 (secondary).
- **How it could be settled** — Try a dated build when the machine boots original firmware.
- **Current implementation choice** — Plan decision D7: the original firmware is required.
