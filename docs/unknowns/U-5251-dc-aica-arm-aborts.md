---
system: dc
component: "AICA sound processor"
question: "What does the ARM7DI inside the AICA do on an access outside its memory and registers, and does anything on the board raise a data abort?"
impact: low
impact_note: "defensive behaviour only"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5251 — AICA: aborts and out-of-range accesses of the ARM

- **Question** — Whether out-of-range addresses repeat sound memory, read a fixed value or abort, and whether the 26-bit address exception of the ARMv3 architecture can occur (the processor runs in 32-bit configuration).
- **Why it matters** — A crashed sound driver must fail as on hardware; the processor needs an answer for every address.
- **What the references say** — Sega §4.2.2.1 gives the two windows (`official`). [R-04 address decode](../research/dc/aica.md#arm-clock-and-address-decode) adopts Flycast's repeating 2 MiB RAM and 32 KiB registers in the two halves of a 16 MiB map (`single-source`). MAME instead leaves gaps reading all ones. Neither establishes the abort pin wiring.
- **How it could be settled** — Install a data-abort handler on the console. Read a known RAM pattern at offsets 0, 2 MiB and 16 MiB and compare a stable register at `00802800` and `0080A800`. Record faults and values separately.
- **Current implementation choice** — [ARM7DI](../../crates/top-arm/src/arm7di.rs) selects 32-bit program and data spaces (no 26-bit address exception) and writes back the base on aborted transfers. The [bus](../../crates/top-aica/src/arm_bus.rs) mirrors RAM and masks to 24 bits but returns zero above the first register window. It signals no abort.
