<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2866 — Physical Memory Track decode and handoff

- **Question** — Which flash lane, ROM priority and mirrors are visible on retail Memory Track boards during detection, bootstrap and real save operations?
- **Why it matters** — A successful host-dispatched save cannot demonstrate that the real cartridge code boots and completes flash writes.
- **What the references say** — Atari specifies the NVM RAM entry and both flash vendors specify busy behavior. Historical Virtual Jaguar models the strided flash window, while current Virtual Jaguar/MiSTer select a Romulator-style backing store. See note 11. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — Trace address and byte strobes on original Atmel and AMD cartridges through cold boot, ID entry/exit, the RAM routine handoff, save, soft reset and reload.
- **Current implementation choice** — Keep guest cartridge code and physical flash independently mapped. Use chip-specific program and status behavior and treat mapping details as provisional.
