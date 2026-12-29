---
system: arcade
component: "ST-V Clock selection and area straps"
question: "Which clock ratios and SMPC area signals does each ST-V board revision supply at reset and after a dot-clock change?"
impact: high
impact_note: "BIOS region checks and field duration"
filed_from: "[ST-V study](../research/stv/README.md) §1"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6040 — ST-V Clock selection and area straps

**Question.** Which clock ratios and SMPC area signals does each ST-V board
revision supply at reset and after a dot-clock change? How do INTBACK
cartridge and reset indications vary with the installed hardware?

**Why it matters.** A correct menu language can hide the wrong field
cadence. The console clock question U-4800 leaves the arcade oscillator and
wiring open.

**Evidence** ([source key](../research/stv/README.md#references))

S pp. 2,21 (official) identifies the assembly and service tests. M
1057–1061,1218–1220,1256–1265, MH 442–443 and MS 466–481 (single-source)
imply 26.8466 MHz narrow and a default Japanese area. D 1404–1428
(single-source) varies the area independently of PAL. T §3 documents the
different nominal Saturn rate. T SMPC pp. 36–41 (official for Saturn)
defines the status bytes but leaves the ST-V inputs open.

**How to settle it.** Record PCB, oscillator markings, jumper positions and
IC8 hash. On Japanese and export units log INTBACK area and status, TVSTAT,
CPU clocks per sync and syncs per field in both widths. Repeat with only the
IC8 revision changed. Compare OREG8–11 across empty and populated
positions and before and after sound and CD commands.

**Current choice.** No ST-V driver yet. Use the Saturn NTSC periods for both
widths and keep the area configurable separately from firmware.
