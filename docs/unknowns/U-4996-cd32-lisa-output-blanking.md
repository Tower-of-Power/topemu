---
system: cd32
component: "Lisa output and sync"
question: "Which crystal edges gate Lisa RGB when blanking comparators or sync positions change during scanout?"
impact: low
impact_note: "Overscan edges, unusual programmed modes and interlace diagnostics"
filed_from: "[CD32 video](../../crates/top-machine-cd32/src/video.rs) (#2967, L-15)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4996 — Lisa output blanking and field phase

The AA register specification gives the programmed blank positions and the
enable bits. It does not establish which sample first changes when software
moves a comparator past the current position. This affects the extent of
borders and whether a whole line can be suppressed by a missed comparison.

The pinned WinUAE [blanking comparators](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/drawing.cpp#L3192-L3224)
and [subpixel comparisons](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/drawing.cpp#L7070-L7126)
give the fixed thresholds and the programmed grid. Its
[blank transitions](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/drawing.cpp#L5198-L5294)
can also defer a vertical transition to horizontal blank. Its
[field detection](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/custom.cpp#L6715-L6732)
depends on the sync a monitor uses. These are single-source observations.

The output tap uses the current horizontal interval, including wrap, and
Alice's line classification for vertical blank. It does not retain a missed
horizontal comparison or move the vertical transition within a line. LACE
and the incoming LOF describe the field, including under programmed sync.
[U-4984](U-4984-cd32-programmed-blank-strobes.md) separately covers the
register bus strobes.

Drive a nonblack border on a CD32 and capture RGB and sync against the
master crystal. Sweep HBSTRT and HBSTOP through one colour clock, then
rewrite each on both sides of the comparison. Move VBSTRT, VBSTOP and
HCENTER independently on alternate fields and compare the first and last
driven samples with the field order.
