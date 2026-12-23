---
system: a8
component: "SIO drives"
question: "Where do sectors of an image without timing sit when its geometry has no interleave table?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "Atari 8-bit disk drive specification (issue #1825) on 2026-12-22"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3333 — Sector positions of untimed geometries without a table

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

**Question** — Which interleave do 8-inch, high-density and single-track layouts of ATR and XFD images use?

**Why it matters** — Only the rotational wait, and so load times, of unusual images.

**What the references say** — The drive specification has tables for 18 and 26 sectors of 128 bytes and 18 of 256. Rule 9 of the media specification says high density below 512 bytes uses 8-inch 26-slot tables that neither specification lists.

**How it could be settled** — Extend the specification with the remaining tables.

**Current implementation choice** — Sector `i` of a track with `s` sectors sits at `i / s` of a revolution for every layout without a table.
