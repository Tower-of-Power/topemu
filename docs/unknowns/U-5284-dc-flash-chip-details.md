---
system: dc
component: "Flash ROM"
question: "Which device code does the flash ROM of each board revision report, and what are the undefined status bits?"
impact: low
impact_note: "only programs that identify the chip"
filed_from: "[flash ROM](../../crates/top-dc/src/flash.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5284 — Flash ROM: device code and undefined status bits

- **Question** — Boards carry a 5 V or a 3.3 V part. Which code does each report, and does the boot ROM read it? What do status bits 4, 1 and 0 read during an operation, and what does bit 6 read first?
- **What the references say** — Fujitsu, *MBM29F002TC/MBM29F002BC* data sheet (official): device code `B0` in its tables and `D5` in the text of the autoselect command; the other status bits are not defined. MAME: `40` for the MBM29LV002TC, and a note that the first board has the 5 V part and the later ones the 3.3 V part.
- **Current implementation choice** — `top_dc::flash` reports `40`, the part of the common board; undefined status bits read zero, and the first status read has bit 6 set.
- **How it could be settled** — The data sheet of the 3.3 V part, and a console test that reads the identification.
