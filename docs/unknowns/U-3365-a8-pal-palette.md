---
system: a8
component: "PAL GTIA colour"
question: "Which hue angles, saturation and luminance levels does the PAL XEGS give each GTIA colour code?"
impact: medium
impact_note: "PAL colours on screen; no effect on emulation"
filed_from: "[PAL palette](../../crates/top-session/src/a8/palette.rs) (issue #1823)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3365 — PAL XEGS palette

**Question** — What colour does a PAL XEGS show for each of the 256 GTIA codes,
including any difference between odd and even lines before the decoder averages
them?

**Why it matters** — Every PAL picture takes its colours from this table. It
has no effect on machine state.

**What the references say** — The GTIA specification
([`top-gtia`](../../crates/top-gtia/src/lib.rs), notes 29–31) says that hue 0 is
grey, that the digital codes are the same in both standards and that PAL
composite alternates the chroma phase by line (single-source for the encoding).
It gives hue angles, saturation, a luminance ladder and a colour correction for
NTSC only (note 30, U-1928). It gives no PAL values.

**How it could be settled** — A specification pass over the PAL encoding
description in the sources of note 31. Then capture a test screen of all codes
from a PAL console and measure luminance and chroma phase on alternate lines.

**Current implementation choice** — The luminance and colour difference of note
30, decoded with no display correction. This equals the Atari 5200
presentation's `Reference` palette.
