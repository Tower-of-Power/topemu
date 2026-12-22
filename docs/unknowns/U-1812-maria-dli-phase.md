---
system: a7800
component: "MARIA DLI pulse and overhead"
question: "How far is the NMI edge from the end of the DLL fetch and CPU release, including a DLI on the first entry?"
impact: medium
impact_note: "A one-cycle change can move a raster write past a palette deadline or into the next WSYNC interval."
filed_from: "[MARIA specification](../../crates/top-maria/src/lib.rs) (issue #572)"
---
# U-1812 — MARIA DLI pulse and overhead

**Question** — How far is the NMI edge from the end of the DLL fetch and CPU release, including a DLI on the first entry?

**Why it matters** — A one-cycle change can move a raster write past a palette deadline or into the next WSYNC interval.

**What the references say** — Numbered references are in the [MARIA specification](../../crates/top-maria/src/lib.rs). The original guide gives one clock after shutdown \[1]. The updated guide reports no lost DMA clocks and NMI at shutdown \[2]. The A7800 callback pulses NMI after scheduling the spin and charges +17 on zone end if the incoming bit is set. js7800 omits that charge \[3], \[5]. The gate model relates assertion to the next DLL read \[11].

**How it could be settled** — Trace NMI, HALT, RDY, PHI2, the last DLL read and the first vector fetch on matching lists with DLI set and clear. Include first-entry, ordinary, WSYNC and overrun cases.

**Current implementation choice** — Queue one NMI per incoming DLI at the profile DMA release. Retain the A7800 +17 charge for an OFFSET-zero pass when the next entry carries DLI.
