---
system: a7800
component: "MARIA read mode and pair transparency"
question: "Do retail parts alias RM=01 to RM=00, and which cell bit patterns still cover an older object in each WM/RM pairing?"
impact: medium
impact_note: "Layered high-resolution objects expose differences from pixel-level transparency."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1814 — MARIA read mode and pair transparency

**Question** — Do retail parts alias RM=01 to RM=00, and which cell bit patterns still cover an older object in each WM/RM pairing?

**Why it matters** — Layered high-resolution objects expose differences from pixel-level transparency.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). A7800/MAME and js7800 alias RM=01 to 00 and gate the Line RAM write by the low two bits or KM \[3]–\[5]. ProSystem skips RM=01 and has a different WM=1 transparency decision \[5]. The corrected 1984 gate model aliases RM=01 \[11].

**How it could be settled** — Draw all 256 data bytes and eight palette fields over an opaque marker in each WM/RM combination, then repeat with Kangaroo. Capture a board in each region.

**Current implementation choice** — Use the bit-layout tables and low-two-bit/KM cell gate in §5, including the 160-mode alias.
