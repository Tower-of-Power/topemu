---
system: channelf
component: "F8 memory devices"
question: "What does the data bus carry when devices with and without DC1 disagree about DC0 after XDC?"
impact: medium
impact_note: "cartridges with a 3853 next to the console's 3851 firmware chips"
filed_from: "[F8 processor specification](../../crates/top-f8/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4063 — DC0 divergence between devices with and without DC1

**Question** — The 3851 has no DC1 and ignores ROMC state 1D; the 3852 and 3853 exchange DC0 and DC1. After `XDC` the copies of DC0 differ between device kinds. When a later DC0 read (states 02, 06, 09) is answered by two devices, or a register read-back by a device whose copy is stale, what value reaches the CPU? Do released cartridges avoid the situation by convention?

**Why it matters** — The console's firmware chips are 3851s. Any cartridge built with a 3853 that executes `XDC` creates the divergence, and a wrong model reads wrong data.

**What the references say** — The *F8 User's Guide* (§4.3.3) documents that devices without DC1 do nothing on state 1D and warns that the system designer must avoid conflicting drivers (official, no electrical result given).

**How it could be settled** — A test cartridge with a 3853 that runs `XDC` and then reads through DC0 at addresses inside the firmware chips' space and outside it.

**Current implementation choice** — Each device keeps its own registers (`AddressRegisters` with `has_dc1`). The bus value when two devices answer is the board's choice and is recorded when the console board is written; until measured, the device whose own copy points into its space answers.
