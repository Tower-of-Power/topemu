---
system: ngage
component: "ARM920T"
question: "Do the recalled ARM920T values (ID code, cache type, control bits that read as one, register reset values and write masks, cache geometry, ARM9TDMI cycle counts) match the manuals, and what does the macrocell do for the reserved permission encoding, the reserved domain value and the random cache replacement?"
impact: medium
impact_note: "the firmware-booting research machine and the time model; the product path does not execute CP15 accesses"
filed_from: "[ARM920T additions](../../crates/top-arm/src/arm920t/mod.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5310 — ARM920T values recalled, not read

- **Question** — Do the recalled ARM920T values match the manuals, and what happens in the cases the manuals call reserved or unpredictable?
- **Why it matters** — The CP15 register file, the table walk and the future cache and cycle models are written from them.
- **What the references say** — The ARM920T and ARM9TDMI manuals and the architecture manual hold the answers for every documented value. They were not opened in the session that wrote the structures. The sequence of the random cache replacement is not in the manuals as far as the author recalls.
- **How it could be settled** — Read ARM DDI 0151C chapters 2 to 4 and ARM DDI 0180A (instruction cycle times) and correct the constants; the reserved cases need a hardware test or the reference emulator as contract.
- **Current implementation choice** — Constants are named or documented as recalled. Registers are stored whole on write. The reserved permission encoding and the reserved domain value refuse the access. No cache model and no cycle table are written.
