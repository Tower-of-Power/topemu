---
system: a5200 / a7800
component: "POKEY Serial timing"
question: "What are the shift and IRQ phases across clock and reset changes?"
impact: medium
impact_note: "expansion pins and two-tone resync"
---
# U-1943 — POKEY serial phase at clock/reset boundaries

**Question** — What are the exact pin/IRQ phases at an external-clock
start, or when serial mode, INIT or two-tone changes partway through a frame?

**Why it matters** — Serial test programs and internal two-tone
resynchronization can see these edges even if no peripheral is attached.

**What the references say** — The 2026-01-02 Altirra Hardware Reference Manual
pp.112–124 describes framing, clock modes and timer resync. Altirra 4.40
`src/ATAudio/source/pokey.cpp:355–539,967–1118,1553–1657,2889–2926`
models the program-visible flags and internal timer schedule, with
receive via its device byte path and incomplete mixed async transmit
handling. MAME 83e7f7b5 `src/devices/sound/pokey.cpp:624–825` has a
separate serial-clock model (single-source details).

**How it could be settled** — Capture SID, SOD, serial clocks, audio and
IRQST on a synthetic fixture with isolated start/stop edges, wrong stop
bits, clock source changes and coincident timer 1/2 pulses.

**Current implementation choice** — Use the documented bit cells and
Altirra's CPU-visible handshake, preserving the asynchronous hold and
the two-tone resync path independently of external attachment.
