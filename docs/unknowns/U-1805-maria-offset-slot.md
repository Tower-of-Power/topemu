---
system: a7800
component: "MARIA former OFFSET slot"
question: "Does CPU address `$38` have any effect on a retail or earlier MARIA revision?"
impact: low
impact_note: "A live zone-offset write would change both pattern addresses and zone transition timing."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1805 — MARIA former OFFSET slot

**Question** — Does CPU address `$38` have any effect on a retail or earlier MARIA revision?

**Why it matters** — A live zone-offset write would change both pattern addresses and zone transition timing.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). The period guide identifies an abandoned CPU address for OFFSET \[1]. A7800 and MAME ignore it and the reconstructed decode has no term \[3], \[4], \[11]. js7800 writes its live counter \[5].

**How it could be settled** — On identified chips, write all 16 low-nibble values to `$38` between passes. Use each zone row to select a distinct marker and capture DMA addresses and DLI timing.

**Current implementation choice** — Keep the address unused. The DLL byte-0 low nibble is the only initial source for the live zone offset.
