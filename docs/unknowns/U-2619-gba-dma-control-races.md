---
system: gba
component: "DMA control races"
question: "What happens when a control byte is mirrored or a DMA is disabled during startup or its own write?"
impact: medium
impact_note: "DMA-to-MMIO programs can observe a missing or extra unit or an enable race."
---
# U-2619 — DMA control races

**Question.** What happens when a control byte is mirrored or a DMA is disabled during
startup or its own write?

**Why it matters.** DMA-to-MMIO programs can observe a missing or extra unit or an enable
race.

**What the references say.** NanoBoyAdvance cancels a pending activation and completes the
current unit before reselecting. Its source flags unresolved low-byte mirroring and
self-disable. See the [dma header](../../crates/top-core/src/gba/dma.rs) for pinned line
citations and the confidence of the baseline.

**How it could be settled.** Sweep byte versus halfword enable, cancellation clocks and
writes by the active DMA to its own control. Record committed units and IRQ.

**Current implementation choice.** Use byte-lane decoding and reference
cancellation/arbitration.
