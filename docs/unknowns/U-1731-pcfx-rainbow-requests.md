---
system: pcfx
component: "KING Rainbow transfer"
question: "When are REQR, prefetch, block stop, and register relatch visible on the K-R bus?"
impact: medium
impact_note: "Short blocks, split-screen playback and transfers crossing field boundaries can reveal stale stream bytes."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1731 — KING Rainbow transfer

**Question**

When are REQR, prefetch, block stop, and register relatch visible on the K-R bus?

**Why it matters**

Short blocks, split-screen playback and transfers crossing field boundaries can reveal stale stream bytes.

**What the references say**

Hudson requires a three-word guard because data can have been prefetched. Mednafen batches compressed reads, and PCFXemu's newer grant-based models describe emulator results rather than electrical captures. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Supply successive tagged blocks with distinct guard words, vary disable/restart around the block edge, and record KRAM accesses, REQR and HSYNC.

**Current implementation choice**

Preserve the documented 16-raster pipeline and continuous address within a run. KING requests KRAM words when the decoder asks for a byte. A run holds the selected page and continues across strips, including any unread high byte of the last word. The next header search consumes any guard words. Clearing enable cancels later strips while the active window finishes. Board dispatch timing is tracked separately in #691 Part B.
