---
system: a8
component: "PAL GTIA colour"
question: "How does a PAL receiver mix the XEGS chroma of neighbouring lines, including beside blank lines?"
impact: low
impact_note: "vertical colour edges in the PAL picture"
filed_from: "[PAL picture](../../crates/top-session/src/a8/present.rs) (issue #1823)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3366 — PAL line mixing

**Question** — Which two lines contribute to a displayed pixel's chroma, with
what weights, and what does the first coloured line after a blank one look like?

**Why it matters** — Software can place different colours on alternate lines and
expect a PAL set to blend them.

**What the references say** — The GTIA specification
([`top-gtia`](../../crates/top-gtia/src/lib.rs), note 31) says only that PAL
composite alternates the chroma phase by line. It describes no receiver.

**How it could be settled** — Photograph a PAL set showing alternating hues,
hue bars beside grey bars and a colour area that starts below vertical blank.

**Current implementation choice** — A pixel keeps its own luminance and takes
the equal-weight mean of its chroma and that of the same position on the
previous raster line. A blank or missing previous pixel leaves its chroma
unchanged, so the first visible line is not desaturated. A real delay line can
differ there.
