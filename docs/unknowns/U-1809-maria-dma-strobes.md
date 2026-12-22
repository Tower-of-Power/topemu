---
system: a7800
component: "MARIA DMA bus strobes"
question: "What are the per-dot read strobes and HALT handoff phases within startup, list termination and shutdown?"
impact: medium
impact_note: "Accurate bus traces and reads near slow I/O require timing beyond the total cost."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1809 — MARIA DMA bus strobes

**Question** — What are the per-dot read strobes and HALT handoff phases within startup, list termination and shutdown?

**Why it matters** — Accurate bus traces and reads near slow I/O require timing beyond the total cost.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). Atari gives variable startup and shutdown costs \[1]. A7800 evaluates the DMA pass in one callback and charges combined costs \[3]. A scope capture shows transfer after the HALT edge \[6]. A gate model describes an overlapping sequencer and gate-derived fetch order \[11].

**How it could be settled** — Capture A0–A15, R/W, PHI2 and HALT for empty, short and long DLs on normal and slow CPU cycles. Repeat on the last line of a zone and with both character widths.

**Current implementation choice** — Use the charged schedule in the spec, with one logical fetch per required byte. At the DMA event take the bus once any already granted CPU access completes. Budget fetches and CPU wait from the dot-28 request using §6–§8, with the CPU handoff defined by S-A78-SALLY (#569).
