---
system: dc
component: "Board address decode"
question: "What does a read of an unmapped address return, and does the sound memory repeat in its window?"
impact: low
impact_note: "defensive behaviour of programs that probe hardware"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5283 — Board address decode: area images and unmapped reads

- **Question** — Whether the sound memory repeats up to the end of its 8 MiB window, and what value an unmapped read returns (and whether it raises an interrupt of the system chip).
- **Why it matters** — Programs that probe for expansion hardware read unmapped addresses; a wrong image can hide or invent a device.
- **What the references say** — Sega, *Dreamcast / Dev.Box System Architecture*, §2.1 (official): areas 0, 1 and 4 repeat in their second 32 MiB, and `0x02000000` to `0x023FFFFF` is unused, without an image of the boot or flash ROM. Table 2-3 of the same section still lists such images among the cacheable ranges. An access to an inhibited area raises an error interrupt of the system chip (§8.5.2). The value read is not given.
- **How it could be settled** — A probe program on a console; the reference emulator's behaviour as contract meanwhile.
- **Current implementation choice** — `top_dc::map::decode` folds the three images, without the two ROMs, and reports everything else as `Target::Unmapped`; the caller decides the value. The board (`top_dc::board`) gives 0, and all ones where a modem or an expansion device could be; both raise the documented error interrupts.
