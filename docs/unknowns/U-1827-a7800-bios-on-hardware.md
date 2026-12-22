---
system: a7800
component: "BIOS behaviour"
question: "Do consoles match the emulated BIOS timing, hand-off state and rejection rules?"
impact: medium
impact_note: "start-up beam phase"
filed_from: "[Atari 7800 board specification](../../crates/top-core/src/a7800/board.rs) (S-A78-BUS #577) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1827 — BIOS timing, hand-off state and rejection rules on hardware

- **Question** — Do real consoles match the BIOS behaviour observed under emulation: elapsed time, register and MARIA state at hand-off, behaviour with an empty slot, and any cartridge rejection beyond the footer and signature?
- **Why it matters** — Start-up timing fixes the beam position a game starts with, and test images must not be rejected on hardware.
- **What the references say** — The observations come from the two BIOS images run under MAME 0.289, which does not model slow cycles; an empty slot was stood in for by an all-`$FF` image. The MiSTer core records an NTSC display list list pointer of `$1F84` at hand-off, matching the observation, and marks its PAL value unmeasured. No rejection for mirrored or identical cartridge pages was observed. Pinned citations are in the [board spec](../../crates/top-core/src/a7800/board.rs).
- **How it could be settled** — Logic-analyser captures of cold boot on NTSC and PAL consoles with signed, unsigned and no cartridge.
- **Current implementation choice** — Emulate the board and let the user-supplied BIOS run; nothing about its timing or hand-off state is hard-coded.
