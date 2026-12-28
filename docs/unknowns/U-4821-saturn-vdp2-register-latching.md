---
system: saturn
component: "VDP2 registers"
question: "At which dots does VDP2 sample line and field state, and what happens on mid-line or forbidden TV mode changes?"
impact: high
impact_note: "raster effects, mid-frame mode changes"
filed_from: "[VDP2](../../crates/top-vdp2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4821 — VDP2 register latch points

- **Question** — Which writes can affect a line in progress? When are
  display enable, window edges and table pointers sampled on hardware?
  What timings do forbidden LSMD and VRESO values produce?
- **Why it matters** — Moving a sample across an H-blank interrupt can
  move a raster effect by a line or miss a window edge.
- **What the references say** — [R-06, register sampling](../research/saturn/vdp2.md#u-4821--register-sampling)
  assigns every register a class. Sega specifies safe write intervals for
  DISP, scroll and zoom and one-shot rotation reloads (official pp. 16,
  125, 128, 157–158). Both references start rendering at active line entry.
  Mednafen loads selected table bases on line zero and compares window Y
  at H-sync. Ymir samples DISP at the top border. Exact dots remain unknown.
- **How it could be settled** — Sweep timed writes across active display,
  H-sync and dot 0. Record the first affected pixel, line and field. Change
  a table base separately from its contents and mode bit. Repeat DISP
  transitions around the top border and log sync periods for reserved modes.
- **Current implementation choice** — The [classifier](../../crates/top-vdp2/src/latch.rs)
  groups LSTA, LCTA, BKTA and LWTA by their field-latched addresses. SCYN2/3
  writes reload row counters. DISP clears immediately and re-enables on
  field entry. [Line drawing](../../crates/top-vdp2/src/mix.rs) reads the
  current registers, so the classifier alone does not freeze a line.
  With rotation enabled, both parameter sets advance at active dot zero,
  even without capture. Line zero or an individual RPRCTL request reloads
  the corresponding origin. Other lines use the increment in VRAM at that
  line's start. The precise read slot and behaviour on late enable need a
  timed test. Pre-v3 SAV2 files start with zero origins until reload.
  BKTA loads at the first active line. Subsequent lines advance the
  running address according to BKCLMD at line entry. Pre-v4 SAV2 files
  reconstruct the address as if the saved base and mode held for the
  whole field. A mid-field change can therefore affect the first restored
  field. A timed mode change would establish which line takes the step.
