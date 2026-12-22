---
system: snes
component: "Epson RTC-4513"
question: "What are the exact `$4842.7` serial busy window, `$4840` readback, `RATE=3` hourly period, `30ADJ` 125 µs window, `TEST` behaviour, and live `24/12` switching effects?"
impact: medium
impact_note: "Far East of Eden Zero polls `$4842.7`; Mesen2 omits most RTC-4513 control bits"
filed_from: "[SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs) (S-SNES-MISC #915: S-DD1, SPC7110 + RTC-4513, OBC1, S-RTC) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3040 — Epson RTC-4513 serial busy latency, `$4840` readback, `RATE=3` period, `30ADJ`, `TEST`, and `24/12` switching

- System — `snes`
- Impact — medium
- Source keys and contract — [SNES miscellaneous chips specification](../../crates/top-core/src/snes/chips/misc.rs), S-SNES-MISC #915, M-SNES epic #651

## Question

What is the exact serial transfer busy duration observed on `$4842.7` behind SPC7110, which bits read back on `$4840`, how does `30ADJ` behave within its 125 µs window, what does the factory `TEST` bit (`$F.3`) do, and what happens to hour/meridian registers when toggling `24/12` (`$F.2`) on a running RTC-4513?

## Why it matters

*Far East of Eden Zero* polls `$4842.7` during RTC transactions and runs clock configuration routines; Mesen2 explicitly notes that its RTC-4513 support is partial while ares/bsnes model full control bits (with a 1440 s typo for `RATE = 3` instead of the datasheet's 3600 s).

## What the references say

- Mesen2 (`Core/SNES/Coprocessors/SPC7110/Rtc4513.cpp:11-12,135-190`, pin `20ba206`) returns `$80` immediately on `$4842`, returns `$00` on `$4840` read, returns `$00` on `$4841` read outside read mode, and omits `30ADJ`, `24/12`, `CAL/HW`, `WRAP`, `LOST`, and `$E` interrupt logic (`single-source (Mesen2)`, marked incomplete).
- ares (`ares/sfc/coprocessor/epsonrtc/epsonrtc.cpp:10-194`, `memory.cpp:1-106`, `time.cpp:1-28`, pin `f14ca40`) and bsnes v115 (`bsnes/sfc/coprocessor/epsonrtc/`, pin `8e80d2f`) model a 2-bit `$4840` chip-select readback, an 8-tick busy window at `32,768 × 64 = 2,097,152 Hz` (~3.81 µs) on each `$4841` transfer, a 256-tick (125 µs) `30ADJ` completion window, `1/128 s` `DUTY` clear, `1/64 s` / `1 s` / `1 min` / `1440 s` (typo for `3600 s`) `RATE` intervals, and masking `meridian = 0` (`24h`) or `hour_hi &= 1` (`12h`) on `$F.2` writes.
- Epson RTC-4513 datasheet and Fullsnes (`fullsnes.txt:11021-11080`) specify `RATE = 3` as 1 hour (`3600 s`), `DUTY = 1` as 7.8125 ms pulse, `TEST` reserved for Epson factory use (auto-cleared on `CE = 0`), and warn that toggling `24/12` without rewriting hours can corrupt time.

## How it could be settled

Measure `$4840–$4842` on a real `SHVC-LDH3C-01` cartridge: count master clocks from `$4841` write/read until `$4842.7` rises, read `$4840` after writing `$00–$FF`, observe `IRQ-F` over 3600 s with `RATE = 3`, and test `24/12` toggling with hours `13–23` and `12 PM`.

## Current implementation choice

Adopt the full Epson datasheet + ares/bsnes internal register/control model (`30ADJ`, `HOLD`, `CAL/HW`, `IRQ-F`/`MASK`/`DUTY`/`RATE`, `WRAP`, `LOST`, `STOP`, `RESET`, `24/12`), fix the ares/bsnes `RATE = 3` typo to the official `3600 s` (1 hour) period, model the 8-tick (2.097 MHz) serial busy window and 125 µs `30ADJ` delay on the deterministic rational clock, and leave `TEST` as a latched bit cleared on `CE = 0` with no hidden fast-clock side effect.
