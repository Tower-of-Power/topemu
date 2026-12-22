---
system: a5200 / a7800
component: "POKEY Key sampling"
question: "Which state is sampled on a coincident key-sense or debounce change?"
impact: medium
impact_note: duplicate codes and trigger timing
---
# U-1941 — POKEY keypad scan boundaries and simultaneous inputs

**Question** — How are KR1/KR2 changes at the active scan edge sampled,
particularly with a change of SKCTL debounce or external selection?

**Why it matters** — 5200 software can read two codes per scan or
temporarily enable debounce after the first acceptance to wait for release.

**What the references say** — The 2026-01-02 Altirra Hardware Reference Manual
pp.126–128, 411–412 gives the four-state scanner and the 5200 duplicate
and KR2 behavior. Altirra 4.40 `src/ATAudio/source/pokey.cpp:1423–1549`
samples KR2 before the regular key at each relevant code. Atari800
c85992c7 `src/input.c:469–535` approximates events on frames, and MAME
83e7f7b5 `src/mame/atari/atari400_m.cpp:113–152` has an incomplete KR2
mapping for the secondary trigger (single-source model details).

**How it could be settled** — Drive KR1 and KR2 around each scan boundary
using a synthetic fixture. Test simultaneous keys at consecutive codes,
a KR2 edge on a key-accept cycle, and debounce changes before release.

**Current implementation choice** — Use Altirra's pin-level scanner and
sample modifiers first. Let the board supply the duplicate-code KR1 input
and the selected trigger's KR2. Keep the scanner independent of host frames.
