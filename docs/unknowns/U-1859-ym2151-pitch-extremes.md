---
system: ym2151
component: "Pitch extremes"
question: "How do unused KC values, detune and PM interact at range limits?"
impact: low
impact_note: "Extreme register sweeps."
filed_from: "[YM2151 OPM specification](../../crates/top-ym2151/src/lib.rs) (issue #598)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1859 — YM2151 extreme key codes and detune

**Question.** How does the phase generator handle the four unused note
codes, PM crossing either end of the keyboard range, and DT1 applied
alongside DT2 or extreme vibrato?

**Why it matters.** Sound effects driven by register sweeps can expose
pitch discontinuities and differences in high and low octave saturation.

**Evidence.** A7800 v5.2 `src/devices/sound/ym2151.cpp:163–237,338–382,
766–819,1576–1615` maps the gaps arithmetically, uses the raw KC for DT1
and clamps octaves at both ends (single-source A7800). Nuked-OPM at
f209e6ed `opm.c:282–470` derives a modulated encoded KC through discrete
carry logic and uses that code for DT1 (single-source Nuked-OPM).
These differences concern surrounding arithmetic. Its piecewise hardware
interpolation generates all 768 of A7800's measured reference-octave entries.

**How to settle.** Measure phase increments from diagnostic readback for
KC/KF on each side of the gaps with both DT1 signs, all DT2 settings and
fixed positive and negative PM at the range ends.

**Current choice.** Use the A7800 arithmetic and reproduce the measured
reference octave with the integer interpolation in
[the OPM spec](../../crates/top-ym2151/src/lib.rs).
