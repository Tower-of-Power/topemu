---
system: arcade
component: "TMS34010 HCOUNT / REFCNT"
question: "What is the exact cycle-level phase of HCOUNT, the DPYINT pending edge, and REFCNT DRAM refresh increments?"
impact: low
impact_note: "scanline-synchronized polling and DRAM refresh diagnostics"
filed_from: "[TMS34010 specification](../../crates/top-tms34010/src/lib.rs) ([README](../research/midway-mk/README.md#9-initial-unknowns-list-u-6450u-6489))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6452 — TMS34010 HCOUNT, DPYINT edge, and REFCNT phase

- **Question** — At which exact `VCLK` / `LOCALCLK` phase do `HCOUNT` roll over, `INTPEND.DIP` assert relative to `VCOUNT == DPYINT`, and `REFCNT` (bits `15:2`) increment under `CONTROL.RR`/`RM`?
- **Why it matters** — Tight `VCOUNT`/`HCOUNT` poll loops and self-test diagnostics checking `REFCNT` progression depend on monotonic counter updates and deterministic `DIP` assertion edges.
- **What the references say** — TI *TMS34010 User's Guide* (SPVU001A §§6, 8) specifies `HCOUNT` counting `0..=HTOTAL`, `VCOUNT` counting `0..=VTOTAL`, `DIP` setting on `VCOUNT == DPYINT`, `DPYADR` stepping by `DUDATE` according to `DPYCTL.ORG`, and `REFCNT` incrementing bits `15:2` per DRAM refresh cycle (`official`), without pinning exact internal pipeline phase offsets.
- **How it could be settled** — Capture `VCLK`, `HSYNC`, `VSYNC`, and `HCOUNT`/`VCOUNT`/`INTPEND`/`REFCNT` reads on a physical TMS34010 board.
- **Current implementation choice** — Roll `HCOUNT` at `HTOTAL + 1`, advance `VCOUNT` and `DPYADR` on each line boundary, latch `INTPEND.DIP` immediately when `VCOUNT == DPYINT`, and advance `REFCNT` by `4` every 32 (`RR = 0`) or 64 (`RR = 1`) machine states when `CONTROL.RM != 0`.
