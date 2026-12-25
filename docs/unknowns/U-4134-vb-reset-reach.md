---
system: vb
component: "Reset"
question: "Does the reset line of the processor also reset the VIP and the VSU?"
impact: low
impact_note: "only a reset without a power cycle"
filed_from: "[Virtual Boy research note](../research/vb/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4134 — What a reset reaches

**Question** — Which parts does a reset without a power cycle put back: the processor and the board registers only, or the video and sound chips too?

**Why it matters** — A program that starts again finds the display running and sound channels playing, or finds both off.

**What the references say** — The research note has no line on this. The reference emulator was not read for it.

**How it could be settled** — Trace the reset line on a board, or pulse it while a test program shows a picture and plays a channel.

**Current implementation choice** — `Machine::reset` resets the processor and the board registers. The VIP and the VSU go on, and memories keep their contents.
