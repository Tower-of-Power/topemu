---
system: gba
component: "DMA residue"
question: "What seeds DMA residue after power-on, and which boundaries end its visibility?"
impact: medium
impact_note: "Invalid-source transfers and the first CPU read after DMA can expose stale values."
---
# U-2618 — DMA residue

**Question.** What seeds DMA residue after power-on, and which boundaries end its
visibility?

**Why it matters.** Invalid-source transfers and the first CPU read after DMA can expose
stale values.

**What the references say.** NanoBoyAdvance tracks per-channel and shared words plus
previous DMA provenance, with no explicit initialization of the shared word in DMA reset.
See the [dma header](../../crates/top-core/src/gba/dma.rs) for pinned line citations and the
confidence of the baseline.

**How it could be settled.** Probe an invalid first read after cold reset, then vary DMA
channel, CPU idle, CPU data/execute traffic and a preemption using distinct words.

**Current implementation choice.** Seed zero and use previous transaction provenance
thereafter.
