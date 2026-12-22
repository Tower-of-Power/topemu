---
system: jaguar
component: "Physical Memory Track decode and handoff"
question: "Which flash lane, ROM priority and mirrors are visible on retail Memory Track boards during detection, bootstrap and real save operations? Trace address and byte strobes on original Atmel and AMD cartridges through cold boot, ID entry/exit, the RAM routine handoff, save, soft reset and reload."
impact: high
impact_note: "guest Memory Track save and restore"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2866 — Physical Memory Track decode and handoff

- **Question** — Which flash lane, ROM priority and mirrors are visible on retail Memory Track boards during detection, bootstrap and real save operations?
- **Why it matters** — A successful host-dispatched save cannot demonstrate that the real cartridge code boots and completes flash writes.
- **What the references say** — Atari specifies the NVM RAM entry and both flash vendors specify busy behavior. Historical Virtual Jaguar models the strided flash window, while current Virtual Jaguar/MiSTer select a Romulator-style backing store. See note 11. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — Trace address and byte strobes on original Atmel and AMD cartridges through cold boot, ID entry/exit, the RAM routine handoff, save, soft reset and reload.
- **Current implementation choice** — Keep guest cartridge code and physical flash independently mapped. When Butch releases its ROM window, 16-bit ROM1 cycles select the flash in the strided window. Other ROM widths select the cartridge ROM. The upper byte of the flash word reads zero and the lower word reads all ones. The flash uses chip-specific program and status behavior. Incomplete Atmel page loads leave unloaded bytes erased, and writes to another page during the load are ignored. These selections, lane values and incomplete-page behavior are provisional.
