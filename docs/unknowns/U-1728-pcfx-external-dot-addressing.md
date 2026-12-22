---
system: pcfx
component: "KING external dot BG"
question: "How do E/F scale BAT character codes into CG offsets, and what happens outside the documented effective area?"
impact: medium
impact_note: "Modes E/F address directly colored data at pixel or pair granularity, including rotated YUV844."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1728 — KING external dot BG

**Question**

How do E/F scale BAT character codes into CG offsets, and what happens outside the documented effective area?

**Why it matters**

Modes E/F address directly colored data at pixel or pair granularity, including rotated YUV844.

**What the references say**

The Hudson reference documents one BAT entry per dot/pair and one or two CG words respectively. Its cross-reference to block address diagrams does not explicitly describe scaling or high-bit handling. Mednafen leaves E/F transparent. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Fill BAT with nonconsecutive codes and CG with mutually exclusive visible colors at per-dot, per-pair and block-scaled offsets. Sweep across the address wrap and vary odd X scroll.

**Current implementation choice**

Use the inferred per-dot and per-pair indexing in the header as a documented starting point, with common bank/page wrap and the official pixel layout.
