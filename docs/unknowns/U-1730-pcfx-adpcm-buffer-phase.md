---
system: pcfx
component: "KING SoundBox transfer"
question: "Does the half interrupt occur before or after its addressed word, and what happens when half and end coincide?"
impact: medium
impact_note: "Producers use these events to refill ring buffers without corrupting the decoded stream."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1730 — KING SoundBox transfer

**Question**

Does the half interrupt occur before or after its addressed word, and what happens when half and end coincide?

**Why it matters**

Producers use these events to refill ring buffers without corrupting the decoded stream.

**What the references say**

The Hudson manual describes transfer in HBlank and flags as the specified words are sent. Mednafen compares the incremented next pointer for half and prioritizes inclusive end. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Use distinct nibble patterns per word, program coincident and adjacent half/end pointers, and capture SoundBox transfer and IRQ relative to HSYNC.

**Current implementation choice**

Use inclusive end and the reference's next-pointer half comparison and end precedence pending a hardware trace.
