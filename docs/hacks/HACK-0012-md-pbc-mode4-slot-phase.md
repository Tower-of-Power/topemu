# HACK-0012 — MD Mode 4 PBC slot phase

- Status: replaced-by-model (2026-12-22). See *Slot schedule* in the PBC VDP documentation (`crates/top-vdp/src/ports/pbc.rs`).
- Component: `top-vdp`, `HackId::PbcMode4SlotPhase`. The id stays reserved. It has no switch, never fires and is off in every profile.
- Affects: Power Base Converter software using MD Mode 4.
- Former symptom with the switch disabled: strict execution stopped before the first Mode 4 dot.
- Former interim model: slot 14 at d=295, taken from an original SMS sync measurement; active schedule on whole raster rows; every two-dot slot free for the CPU on other lines and with the display disabled.
- Replacement: slot 14 at d=293, five refresh slots on blanked lines, and a schedule switch at slot 29. The active slot set and its alignment to /HSYNC are `hw-measured` in the published Genesis capture. The distance from sync to the picture is `consensus` of a die-derived netlist and BlastEm. The refresh positions and the switch point are `single-source` (the netlist). No new console measurement was made.
- Tests: `crates/top-vdp/src/ports/pbc/tests.rs` (schedule), `crates/top-core/src/md/pbc.rs` (strict execution and Fast/Exact agreement).
- Still open: bus waits, overrun, commit latency, fetches with the display disabled and the V, line-event and frame-flag phase are in [U-0503](../unknowns/U-0503-pbc-bus-timing.md). The 512-entry queue limit is a guard that a Z80 cannot reach, not a claim about hardware.
- Savestates: PBC behaviour epoch 11. Files from epochs 5, 7 and 9 still load.
- Issue: #247
