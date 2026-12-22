---
system: ym2151
component: "Timers and CSM"
question: "Which slot sees overflow, clear, reset and CSM edges?"
impact: medium
impact_note: "Rapid CSM and cycle-exact status depend on ordering."
filed_from: "[YM2151 OPM specification](../../crates/top-ym2151/src/lib.rs) (issue #598)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1857 — YM2151 timer phase, IRQ and CSM ordering

**Question.** Which chip slots observe timer overflow, flag clears and
CSM edges at equal timestamps? What are the Timer B prescaler phase and
external bus address latch immediately following hardware reset?

**Why it matters.** Single-clock status polls, IRQ rearming, and fast CSM
patches can distinguish a frame-level model from slot timing.

**Evidence.** A7800 v5.2 `src/devices/sound/ym2151.cpp:395–407,680–726,
1618–1653,1724–1771,1815–1864` uses master-clock periods and handles CSM
after phase generation (single-source, with measured CSM observations).
MAME at 492ba87b `3rdparty/ymfm/src/ymfm_fm.ipp:1473–1593` models timer expiry
and accounts for Timer B's free-running divide-by-16 stage when loading
it (single-source MAME).

**How to settle.** Align timer loads and flag clears to /IRQ and serial
sample boundaries, then sweep the write by one master clock at a time.
Compare CSM output around simultaneous manual-key writes and observe
the accepted register after a reset pulse and data-only write.

**Current choice.** Use A7800 periods with a deterministic timer-before-frame
tie order and complete the CSM pulse at frame boundaries. Clear IRQ state
on reset and retain the prior register address on live reset. See
[the OPM spec](../../crates/top-ym2151/src/lib.rs).
