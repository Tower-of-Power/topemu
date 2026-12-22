---
system: pcfx
component: "KING IRQ acknowledgement"
question: "Which low and high status strobes clear subcode and raster, and which flags are visible when DMA END and phase mismatch coincide?"
impact: medium
impact_note: "The shared IRQ can retrigger indefinitely or lose the next transfer event."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1725 — KING IRQ acknowledgement

**Question**

Which low and high status strobes clear subcode and raster, and which flags are visible when DMA END and phase mismatch coincide?

**Why it matters**

The shared IRQ can retrigger indefinitely or lose the next transfer event.

**What the references say**

The Hudson manual identifies per-source acknowledgements. Mednafen clears raster and subcode via the low status read and masks simultaneous SCSI IRQ reporting when DMA END is set. The Virgin Angel console diagnostic reports repeated IRQ entry while RST stays asserted. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Mask V810 dispatch while setting each pair of causes. Read each status half, R07/R08/R0B/R53 and write R40 individually, recording both flags and the IRQ line before and after each access.

**Current implementation choice**

Use the reference strobes for stable behavior, with the documented and observed SCSI reset cause held while the bus is in reset. Preserve independent pending causes.
