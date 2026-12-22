---
system: a7800
component: "MARIA DMA address carry"
question: "Does a double-wide character at low byte `$FF` cross into the next page, and which check applies to its second byte?"
impact: low
impact_note: "Wide character edges can cross a hole or mapper bank boundary."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1813 — MARIA DMA address carry

**Question** — Does a double-wide character at low byte `$FF` cross into the next page, and which check applies to its second byte?

**Why it matters** — Wide character edges can cross a hole or mapper bank boundary.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). A7800 uses the consecutive address and checks the first address only (single-source \[3]). js7800 rechecks holes byte by byte \[5]. The guide supports normal page crossing and the 1984 schematic interpretation uses a consecutive wide fetch \[2], \[11].

**How it could be settled** — Place `$FF` in the map and distinctive graphics on the two sides of page, hole and address-space boundaries. Observe the actual read addresses with both character widths.

**Current implementation choice** — Use modulo-65536 consecutive addresses and the A7800 first-address hole check.
