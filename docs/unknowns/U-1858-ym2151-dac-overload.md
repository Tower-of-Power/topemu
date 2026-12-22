---
system: ym2151
component: "Serial DAC and XM mix"
question: "What are the exact serial overload codes and XM analog headroom?"
impact: medium
impact_note: "Peak levels and physical captures can differ."
filed_from: "[YM2151 OPM specification](../../crates/top-ym2151/src/lib.rs) (issue #598)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1858 — YM2151 serial overload and XM analog mix

**Question.** Which exact stereo mantissa/exponent words are emitted at
overload and on reset? What DAC gain, bias and output headroom does the XM
board use for each side before its mono mix?

**Why it matters.** Large patches can differ in PCM peak values even when
their envelope and phase traces agree. Physical output comparisons also
depend on the analog path.

**Evidence.** Yamaha's YM3012 catalog, LSI-2130123, pp. 3–5, specifies the
DAC interface (official). Burczynski's A7800 v5.2 measurement notes,
`src/devices/sound/ym2151.txt:6–45`, provide the serial ordering.
A7800 `src/devices/sound/ym2151.cpp:1779–1811` clips stereo PCM and its
XM `src/devices/bus/a7800/xm.cpp:102–112` routes both outputs to mono.
MAME at 492ba87b `3rdparty/ymfm/src/ymfm.h:150–249` models the
exponent/mantissa conversion with specific saturation behavior (single-source).

**How to settle.** Capture SO, SH1, SH2 and the board output from quiet,
full-scale and overloaded sine patches with one or both pan bits set.
Capture startup and reset through the same fixture.

**Current choice.** The XM profile produces independent signed and clipped
PCM samples as in A7800. Board analog behavior is open. See
[the OPM spec](../../crates/top-ym2151/src/lib.rs).
