---
system: a5200 / a7800
component: "POKEY Cold state"
question: "Which latches bias to a repeatable value on cold power-up?"
impact: medium
impact_note: "reads before the first SKCTL write"
---
# U-1935 — POKEY cold latches

**Question** — Which latches reliably bias to particular values on first
power-up, and how do a warm restart and a short power interruption differ?

**Why it matters** — Software can read RANDOM, POT, KBCODE, SERIN and IRQST
before initialization, or get an unexpected interrupt when it clears CPU I.

**What the references say** — The 2026-01-02 Altirra Hardware Reference Manual
p.103 describes indeterminate startup without a reset pin (single-source).
Altirra 4.40 `src/ATAudio/source/pokey.cpp:175–265` starts with IRQST
`$F7`, KBCODE `$00`, zero pot latches and SKSTAT `$7F` for inactive
keys and high SID. This leaves the framing-error bit asserted at cold
start until SKRES. The source also notes `$E4` on some XL/XE starts.
Atari800 c85992c7 `src/pokey.c:450–473` initializes
KBCODE and IRQST to `$FF` (single-source for each model).

**How it could be settled** — Sample the readable registers and IRQ pin
before any POKEY write over repeated cold and warm starts on identified
chip revisions. Capture external pin levels along with each sample.

**Current implementation choice** — Use the deterministic Altirra 4.40
cold profile in the POKEY header. Model later INIT through SKCTL, with
power/reset policy decided by the machine.
