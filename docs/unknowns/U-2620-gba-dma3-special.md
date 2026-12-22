---
system: gba
component: "DMA3 capture and DRQ"
question: "When exactly does video capture arm across frames, and what clocks and limits apply to pin-driven DRQ?"
impact: medium
impact_note: "Capture accessories and cartridges with external requests depend on the allowed window."
---
# U-2620 — DMA3 capture and DRQ

**Question.** When exactly does video capture arm across frames, and what clocks and limits
apply to pin-driven DRQ?

**Why it matters.** Capture accessories and cartridges with external requests depend on the
allowed window.

**What the references say.** GBATEK documents capture lines 2–161 and a shared DREQ/IRQ pin.
NanoBoyAdvance samples arming near line 162 and exposes DRQ storage without a pin trigger.
See the [dma header](../../crates/top-core/src/gba/dma.rs) for pinned line citations and the
confidence of the baseline.

**How it could be settled.** Vary enable relative to line 162 and repeat across frames. Use
a controllable cartridge pin to timestamp DRQ and observe beats.

**Current implementation choice.** Use reference capture scheduling and ordinary trigger
modes with stored DRQ.
