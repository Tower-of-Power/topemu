---
system: marty
component: "Memory"
question: "How are the video, sprite, ROM and wave RAM windows mirrored inside their blocks, and what does an unmapped address read?"
impact: low
impact_note: "software that uses a mirror by mistake"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4712 — Mirrors of the 24-bit memory windows

**Question** — How are the video, sprite, ROM and wave RAM windows mirrored inside their blocks, and what does an unmapped address read?

**Why it matters** — Software that uses a mirror by mistake.

**What the references say** — MAME mirrors the two-layer video view over the single-layer one. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) gives each view its own 1 MiB block. The memory census of the public test discs would answer it, but its results are not published.

**How it could be settled** — Run the memory map test of the public discs on a console.

**Current implementation choice** — Each view repeats inside its own 1 MiB block; unmapped reads return all ones.
