---
system: 32x
component: "Cartridge arbitration"
question: "How often can a proven grant cover multiple MD cycles?"
impact: high
impact_note: join rate
---
# U-0311 — How often can MD retain the cartridge arbiter across several cycles?

**Question.** How many consecutive MD cycles can a proven absence of SH-2 cartridge requests cover before any other boundary intervenes?

**Why it matters.** A short grant can cost more to resolve than the work it overlaps.

**Evidence.** ADR-0008 r3.3 measures 1.42 M ROM/fetch cycles among 1.84 M MD cycles/s on plain MD. The distribution of certified windows on 32X is unknown. R-ADR10 §§1–3

**Settlement.** Instrument the serial windowed driver on pinned polling, rendering and streaming workloads. Count limiting resources, achieved joins/s and useful private work. Require ADR-0002 §7 equivalence and an occupancy mutant that fails.

**Current choice.** Serial reference. [ADR-0010 §2](../adr/0010-island-threads.md) proposes conditional grants.
