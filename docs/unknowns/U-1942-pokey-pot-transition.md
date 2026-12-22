---
system: a5200 / a7800
component: "POKEY Pot transitions"
question: "Which count latches on a comparator crossing during an increment?"
impact: medium
impact_note: analog control and fast scans
---
# U-1942 — POKEY pot count edges and charge history

**Question** — Which value latches when the comparator crosses during a
counter transition, and how do fast/slow changes affect timeout and discharge?

**Why it matters** — Analog control calibration, repeated POTGO writes and
fast digital probing can distinguish counts that differ by one.

**What the references say** — The 2026-01-02 Altirra Hardware Reference Manual
pp.129–132 describes 228 slow and 229 fast, transient AND reads and residual
charge. Altirra 4.40 `src/ATAudio/source/pokey.cpp:1248–1284,2424–2455,3838–4007`
uses linear charge and discharge and a two-clock fast-path offset. MAME
83e7f7b5 `src/devices/sound/pokey.cpp:597–613,1280–1309` caps both
modes at 228 (single-source model details; consensus normal timeout).

**How it could be settled** — Drive the comparator over threshold at
controlled offsets from counter edges. Compare live and latched reads
while changing mode and re-strobing POTGO at several charge levels.

**Current implementation choice** — Use the Altirra live-read AND and
stable crossing latch with separate slow/fast terminal counts and the
reference integer charge approximation.
