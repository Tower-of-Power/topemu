---
system: ym2151
component: "Diagnostic readout"
question: "Which internal data and timing changes do the test bits select?"
impact: low
impact_note: "Diagnostic use."
filed_from: "[YM2151 OPM specification](../../crates/top-ym2151/src/lib.rs) (issue #598)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1855 — YM2151 diagnostics and internal data readback

**Question.** Which internal value and byte are selected by each cycle of
diagnostic readback, and how do the test bits change the envelope,
phase generator, timers and LFO when combined?

**Why it matters.** Diagnostic software and hardware probes can exercise
states that ordinary sound patches never select.

**Evidence.** Burczynski's measurements in A7800 v5.2
`src/devices/sound/ym2151.txt:49–156` identify several bit effects and
leave parts of the byte format and bits 0 and 2 uncertain (hw-measured,
with incomplete coverage). A7800 at `src/devices/sound/ym2151.cpp:654–657,
1479–1493,1676–1685` models only LFO hold. MAME at 492ba87b
`3rdparty/ymfm/src/ymfm_opm.cpp:195–207` models the same hold with a
different divider-reset treatment.

**How to settle.** Synchronize writes and reads to the DAC clock and record
test-bit combinations against a manually keyed oscillator, envelope slopes
and Timer A/B status.

**Current choice.** Implement A7800's LFO phase hold and ordinary status.
See [the OPM spec](../../crates/top-ym2151/src/lib.rs).
