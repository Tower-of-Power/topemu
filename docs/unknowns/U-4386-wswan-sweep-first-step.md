---
system: wswan
component: "Channel 3 sweep"
question: "How long after writing a nonzero sweep period does the first pitch step occur?"
impact: low
impact_note: "pitch onset after a sweep period write"
filed_from: "[top-wswan](../../crates/top-wswan/src/sound/unit.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4386 — First pitch step after a sweep period write

**Question** — Does writing N to port `0x8D` start a full interval of
N + 1 ticks before the first pitch change on all three chips?

**Why it matters** — A program that rewrites the period during a note can
change the onset of a slide.

**What the references say** — [WSdev, Sound](https://ws.nesdev.org/w/index.php?title=Sound&oldid=751)
describes a counter reset on write and an interval of N + 1 ticks at
375 Hz. [WSHWTest v0.2.3](https://github.com/FluBBaOfWard/WSHWTest/blob/41f94fdab20d706b4ed17d3677e84862d45a6b6e/WSHWTest.asm#L1914-L1941)
checks that frequent writes of zero prevent the pitch from changing
(`consensus` for reset). Its interval checks time successive changes
after the first (`WSHWTest.asm:1753-1864,2014-2037`). They leave the first
interval with a nonzero period open.

**What the reference emulator does** — The period write leaves the counter
running (`single-source (Mesen2)`, `ref: Mesen2@b9fa69dd:Core/WS/APU/WsApu.cpp:295-296`).
The same applies in `ref: ares@620acad1:ares/ws/apu/io.cpp:248-254`.
That would allow a step during the repeated writes of zero.

**How it could be settled** — Write periods 1 and 3 midway through a sweep,
then poll the pitch ports. Record the line of the write and of the first
two changes. Repeat with the CPU clock selected at port `0x95` bit 1.

**Current implementation choice** — Restart both the divider and the
period countdown on each write. The first interval is a full period
(`inferred`).
