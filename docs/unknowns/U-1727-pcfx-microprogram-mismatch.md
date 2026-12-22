---
system: pcfx
component: "KING BG program hazards"
question: "What data is retained or fetched by duplicate, misordered, wrong-bank and mode-mismatched slots?"
impact: medium
impact_note: "Malformed but usable BG programs can depend on previous-group or stale data and change CPU contention."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1727 — KING BG program hazards

**Question**

What data is retained or fetched by duplicate, misordered, wrong-bank and mode-mismatched slots?

**Why it matters**

Malformed but usable BG programs can depend on previous-group or stale data and change CPU contention.

**What the references say**

The Hudson manual specifies the valid program and one-group-old BAT selection for early indirect fetches. Mednafen remaps slot order with a zero fallback. The FE_game bank probe observes contention on the base register's bank even when programmed in the other half. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Use different BAT/CG signatures in A and B. Change one slot per scanline and record both pixel colors and CPU wait lengths.

**Current implementation choice**

Use the documented rules for valid schedules. Preserve the reference fallback on malformed programs until the data results are measured.
