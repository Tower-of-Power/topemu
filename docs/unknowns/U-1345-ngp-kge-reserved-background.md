---
system: ngp
component: "Reserved decode and background control"
question: "How do reserved addresses and undocumented background control modes behave?"
impact: medium
impact_note: background output and probes
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1345 · Reserved decode and background control

**Question.** Which values are returned by register holes, unused lanes and K2GE-only ranges on
K1GE? What does K2GE output for background control values 01 and 11, and does K1GE
decode `$8118` readback?

**Why it matters.** Software probes can observe reserved reads, while Ogre Battle exercises a
background value outside SNK's documented enable setting.

**Evidence.** Reference numbers refer to the [K1GE/K2GE
spec](../../crates/top-k2ge/src/lib.rs#L1).
SNK's register sheet gives a `$07` background reset value, while K2GE prose says its index
starts at zero and enables it only for bits 7:6 = 10 (official [2], [4]). ares renders for both
00 and 10, masks palette high bits, aliases sprite palette writes through `$8CFF` by the low six address bits, returns zero
on reads in `$8C40–$8CFF` and returns
`$3F` from the reserved input port ([7], `kge/dac.cpp:13–19`,
`kge/memory.cpp:1–9,74–100,232–269`). MAME's backing store retains many otherwise unused bytes
and its K2GE background fallback uses palette entry zero ([8], `k1ge.cpp:45–60,64–149`).

**Current choice.** Follow ares. Binary 00 and 10 enable the background color, while 01 and 11
fall back to shade 0 or RGB zero pending hardware measurements. Sprite palette selector writes
repeat through `$8CFF`; reads in `$8C40–$8CFF` return zero. Use zero for holes and `$3F` at `$87FE`.

**Implemented (#333).** Shade LUT bytes read back as written, including bits 7:3. Pixel-zero slots
read zero and ignore writes. Holes read zero. `$87F0` retains its last write and has no effect.
On K1GE the colour apertures (`$8200–$83FF`, `$8C00–$8CFF`) and MODE read zero and ignore writes.

**Experiment.** On both chips, sweep background mode bits using a different color in every entry
and sample the free area inside the window. Probe reserved addresses with different preceding
bus data and test writes in `$8C40–$8CFF` for aliasing.
