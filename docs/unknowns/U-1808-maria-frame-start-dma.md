---
system: a7800
component: "MARIA frame-start DMA"
question: "Which clocks belong to the first DLL fetch and does that fetch include a DL pass or a repeated first OFFSET?"
impact: medium
impact_note: "The top row, first DLI and CPU budget at the VBLANK-to-display transition depend on the exact sequence."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1808 — MARIA frame-start DMA

**Question** — Which clocks belong to the first DLL fetch and does that fetch include a DL pass or a repeated first OFFSET?

**Why it matters** — The top row, first DLI and CPU budget at the VBLANK-to-display transition depend on the exact sequence.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). The period guide and gate model describe a frame-initial DLL fetch \[1], \[11]. A7800 performs a DL pass on line 16 without decrementing OFFSET. ProSystem decrements on that pass. The updated guide reports an extra eight clocks per enabled frame, with placement still open, and js7800 charges them on the first pass \[2]–\[5].

**How it could be settled** — Use a first zone of height 1 and then a first zone of height 2 with distinct row bytes and DLL markers. Record the DLL and DL fetches, HALT and NMI during the first three eligible lines.

**Current implementation choice** — Load the first entry and build once on line 16, retaining the just-loaded OFFSET. Use regular accounting without a separate eight-clock frame charge.
