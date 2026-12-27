---
system: pyuta
component: "PSG READY"
question: "Does the SN76489AN stall the TMS9995, and on which edges does the processor see READY?"
impact: high
filed_from: "[Pyūta Jr. board](../../crates/top-pyuta/src/lib.rs) ([Q3](../research/pyuta-jr/README.md#9-open-hardware-questions))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5822 — Pyūta Jr. sound write handshake

- **Question** — Does the SN76489AN stall the TMS9995, and on which edges does the processor see READY?
- **Why it matters** — The answer changes sound loop timing, timer expiry relative to instruction boundaries and video access spacing.
- **What the references say** — TI [S, pp. 4–5, fig. 1] gives about 32 input clocks of busy time (official). MiSTer [F1, F2] samples a return line on CLKOUT (single-source). MAME and ePyuTa [M5, E1, E2] omit that wait.
- **How it could be settled** — AV2 should record chip select, WE, both READY pins, PSG input, CLKOUT and the next fetch for back-to-back writes at each divider phase.
- **Current implementation choice** — Send the byte once at selection. Count the following 32 PSG edges and sample half a CLKOUT before CPU acceptance, counting a coincident PSG edge first. The synchronizer phase is a convention, independent of automatic waits.
