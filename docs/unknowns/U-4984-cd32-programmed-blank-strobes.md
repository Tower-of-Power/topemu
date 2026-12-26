---
system: cd32
component: "Alice vertical blank strobes"
question: "Does VARVBEN move the register bus strobes that rearm the vertical interrupt?"
impact: low
impact_note: "Programmed vertical blank and fields shorter than the fixed blank interval"
filed_from: "[Alice beam](../../crates/top-aga/src/beam.rs) (#2967)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4984 — Register bus strobes during programmed vertical blank

The AA chipset specification describes the internal blank interval selected
by `BEAMCON0.VARVBEN`. The Amiga Hardware Reference Manual, chapter 7, places
the normal vertical interrupt at line zero. Neither establishes the register
address on the refresh cycles of a field with a shifted blank interval.
The [beam specification](../../crates/top-aga/src/beam.rs) records the
single-source evidence for fixed timing (quirk 6).

The model applies the programmed blank interval to sprites and the light pen.
The register bus retains the fixed strobe sequence. If the last line is at
or before line 25 on PAL or 20 on NTSC, there is no `STRHOR` to rearm the
edge detector, so subsequent fields do not request `VERTB`.

Trace the register address bus and IPL on a CD32 while moving `VBSTRT`
and `VBSTOP` independently of `VTOTAL`. Repeat with the last line on
either side of the fixed blank interval and clear `VERTB` after each edge.
