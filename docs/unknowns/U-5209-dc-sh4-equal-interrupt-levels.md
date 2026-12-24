---
system: dc
component: "SH-4 interrupt controller"
question: "Where do GPIO, DMAC and REF stand in the order that resolves equal interrupt levels?"
impact: low
impact_note: "programs that give two modules the same level and get both requests at once"
filed_from: "[SH-4 interrupt controller](../../crates/top-sh7750/src/intc.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5209 — SH-4 order of equal interrupt levels

- **Question** — When two on-chip modules request at the same level, a fixed order decides. Where do the general port (GPIO), the DMA controller (DMAC) and the refresh counter (REF) stand in it?
- **Why it matters** — The order decides which handler runs first. Programs usually give the modules different levels.
- **What the references say** — Table 4 of STMicroelectronics, *SH-4, ST40 System Architecture, Volume 1: System* (ADCS 7153464G) lists IRL, H-UDI, TMU0, TMU1, TMU2, RTC, the serial ports and the watchdog, in this order (*official* for a licensed SH-4, high). That chip has no GPIO, DMAC or REF source in this table.
- **How it could be settled** — Read the table of interrupt codes and priorities in the INTC chapter of the SH7750 hardware manual.
- **Current implementation choice** — GPIO and DMAC between H-UDI and TMU0, REF last. This is remembered from the SH7750 table and not checked against it.
