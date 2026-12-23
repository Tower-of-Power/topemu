---
system: a8
component: "Drive timing on a PAL computer"
question: "Are drive delays fixed in time rather than in computer cycles?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit SIO, disk drive and cassette specification (issue #1811) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3320 — Drive mechanics measured on the computer's clock

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — Do drive delays and rotation stay the same in absolute time on NTSC and PAL computers, and what are they on each drive's own clock?

**Why it matters** — Real drives run from their own oscillator and spindle. A PAL computer's machine cycle is about 0.9% longer, so one cycle table makes a PAL drive that much slower, which shifts phantom sector selection in tight protections.

**What the references say** — References are numbered in the SIO specification. Altirra 4.40 keeps one table of machine cycle counts derived from the NTSC clock and states that this is close enough for PAL (single-source, `disk.cpp:49-53`, `diskprofile.cpp:23-27`).

**How it could be settled** — Time command phases and the index pulse of one 810 and one 1050 with a logic analyser, independent of the attached computer.

**Current implementation choice** — Use the reference cycle counts unchanged in both standards.
