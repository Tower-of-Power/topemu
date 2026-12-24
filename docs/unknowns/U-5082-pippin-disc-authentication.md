---
system: pippin
component: "Pippin ROM"
question: "Which ROM images check the disc at startup, and how does the dongle turn the check off?"
impact: low
impact_note: "explaining a refused disc"
filed_from: "[Pippin research note](../research/pippin/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5082 — Disc authentication

- **Question** — (a) Does the ROM 1.2 of American consoles check the disc? (b) How does the ROM see the dongle that turns the check off? (c) Which fields of the master directory block count as zeros in the digest?
- **Why it matters** — The emulator should be able to say why a disc does not start. The check itself is code in the ROM and needs nothing from the emulator.
- **What the references say** — The algorithm, the place of the signed file and what it covers are known: section 2.9.1 of the [research note](../research/pippin/README.md). (a) An analysis of the images 1.0 and 1.2 finds the check in both (<https://blitter.net/blog/2019/02/17/exploring-the-pippin-roms-part-6-back-in-the-rvpr/>, read 2026-12-24). The community wiki says that only the 1.2 of Japanese consoles has it. The same analysis was made with the ROM of an American console, and only one 1.2 image is known, so the wiki is probably wrong. (b) Only the wiki mentions the dongle. (c) The analysis says "most of" the block.
- **How it could be settled** — A start of each image with an unsigned disc; the code of the check in the ROM.
- **Current implementation choice** — None is needed. The ROM runs its own check on the data of the disc, and the emulator does not change the result. No dongle is present.
