---
system: ngage
component: "ARM920T and ARM1136 data aborts"
question: "After a data abort inside a block transfer, do the ARM920T and the ARM1136 run the remaining beats, and which listed registers has an aborted LDM changed?"
impact: low
impact_note: "only a program that reads the registers of an aborted transfer, or a device beside a refused address, can tell"
filed_from: "[Abort delivery](../../crates/top-arm/src/abort.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5341 — Block transfers that abort on the ARM9 and the ARM11

- **Question** — After a data abort inside `LDM`, `STM`, `LDRD` or `STRD`, do the ARM920T (N-Gage) and the ARM1136 (Zeebo) run the remaining beats, and which listed registers has an aborted `LDM` changed?
- **Why it matters** — A beat after the refused one can still reach memory or a device. A handler that inspects the registers sees the ones already loaded.
- **What the references say** — ARM DDI 0100I, §A2.6, restores the base on these processors and leaves the other loaded registers and the stored words open (official, recalled). The ARM60 runs all beats and stops loading at the fault (official, cited in `crates/top-arm/src/armv3/mod.rs`). The manuals of the two processors were not opened for this.
- **How it could be settled** — Read the data abort sections of ARM DDI 0151 and ARM DDI 0211. On hardware, abort an `LDM` in the middle of its list from a small handler, dump the registers, and watch the words behind the refused one after an `STM`.
- **Current implementation choice** — The core issues nothing after the first refusal and puts every register back, so running the instruction again starts from the same state.
