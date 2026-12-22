---
system: snes
component: "OBC1"
question: "What does `$7FF7` do, does `$7FF4` read return the unshifted SRAM byte or latch (with any RMW prefetch hazard), and do `$70–$71/$F0–$F1` mirrors exist on `SHVC-2E3M-01`?"
impact: low
impact_note: "Metal Combat writes `$00`/`$0A` to `$7FF7`; FXPAK diverges on `$7FF4` readback"
filed_from: "[SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs) (S-SNES-MISC #915: S-DD1, SPC7110 + RTC-4513, OBC1, S-RTC) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3042 — OBC1 `$7FF7` function, `$7FF4` readback and RMW hazards, and `$70–$71/$F0–$F1` mirrors

- System — `snes`
- Impact — low
- Source keys and contract — [SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs), S-SNES-MISC #915, M-SNES epic #651

## Question

Does OBC1 register `$7FF7` perform any hardware control function on `SHVC-2E3M-01`, does reading `$7FF4` return the full unshifted SRAM byte or a register latch (and are there read-modify-write timing/prefetch hazards on rapid `$7FF6`/`$7FF4` sequences), and does `SHVC-2E3M-01` decode OBC1/SRAM mirrors at `$70–$71/$F0–$F1:$6000–$7FFF,$E000–$FFFF`?

## Why it matters

*Metal Combat: Falcon's Revenge* writes `$00` and `$0A` to `$7FF7` and relies on `$7FF4` bit-packing; homebrew or hardware tests probing `$7FF4` reads, `$7FF7` side effects, or bank `$70` mirrors can observe differences across references.

## What the references say

- Mesen2 (`Core/SNES/Coprocessors/OBC1/Obc1.cpp:7-78`, pin `20ba206`) maps OBC1 only at `$00–$3F/$80–$BF:$6000–$7FFF`, treats `$7FF7` as ordinary SRAM (`$1FF7`), and returns the full unshifted SRAM byte at `base + $200 + (index >> 2)` on `$7FF4` reads (`consensus` with ares/bsnes/MAME on `$7FF4` readback and `$7FF7`).
- ares (`ares/sfc/coprocessor/obc1/obc1.cpp:8-64`, `mia/Database/Super Famicom Boards.bml:464-471`, pin `f14ca40`) and bsnes v115 (`bsnes/sfc/coprocessor/obc1/obc1.cpp:12-68`, pin `8e80d2f`) agree on `$7FF4` unshifted readback and `$7FF7` plain SRAM, and additionally decode `SHVC-2E3M-01` mirrors at `$70–$71/$F0–$F1:$6000–$7FFF,$E000–$FFFF`.
- MAME 0.289 (`src/devices/bus/snes/rom.cpp:203-286`, tag `mame0289`) agrees on `$7FF4` unshifted readback and `$7FF7` plain SRAM.
- FXPAK v1.12.0 (`verilog/sd2snes_obc1/obc1.v:87-96`, pin `d3cf84b`) returns the latched `$7FF4` register byte on `$7FF4` read rather than the SRAM byte.
- Fullsnes (`fullsnes.txt:10604-10620`) speculates `$7FF7` may select SRAM vs I/O mode and notes possible prefetch effects on `$7FF4` RMW.

## How it could be settled

Probe a physical `SHVC-2E3M-01` (*Metal Combat*) cartridge by writing arbitrary values to `$7FF7` while reading `$6000–$7FFF`, writing distinct bytes directly to `$7A00–$7A1F` and reading `$7FF4` across all 4 sub-indices without prior `$7FF4` writes, testing back-to-back `$7FF6` then `$7FF4` writes at fast speed, and probing `$70:6000`/`$70:E000`.

## Current implementation choice

Follow the Mesen2/ares/bsnes/MAME consensus: `$7FF4` reads return the full unshifted SRAM byte at `base + $200 + (index >> 2)`, `$7FF4` writes perform atomic 2-bit RMW with zero prefetch hazards, and `$7FF7` behaves as ordinary SRAM byte `$1FF7`. Map `$00–$3F/$80–$BF:$6000–$7FFF` (with `$70–$71/$F0–$F1` mirrors governed by the explicit `SHVC-2E3M-01` board profile).
