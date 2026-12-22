---
system: a7800
component: "MARIA colour RAM access"
question: "Which bits does a retail MARIA drive when the CPU reads a palette address, and which active dots does a CPU colour access disturb?"
impact: medium
impact_note: "Raster effects and dummy reads can change otherwise unrelated dots."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1804 — MARIA colour RAM access

**Question** — Which bits does a retail MARIA drive when the CPU reads a palette address, and which active dots does a CPU colour access disturb?

**Why it matters** — Raster effects and dummy reads can change otherwise unrelated dots.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). The original guide lists R/W and the updated guide lists W (period document \[1] and \[2]). A7800 and MAME return zero outside MSTAT. TailChao reports unstable readback on a console \[6]. The 1984 schematic model has a shared single-port colour RAM and predicts short visible transients during access \[11].

**How it could be settled** — Trace the data bus and colour outputs during reads, dummy reads, writes and RMW sequences at the 25 colour addresses and adjacent control addresses. Repeat with different precharged bus data and beam positions.

**Current implementation choice** — Use zero readback outside MSTAT. Apply colour writes to all eligible subsequent dots without simulating access contention.
