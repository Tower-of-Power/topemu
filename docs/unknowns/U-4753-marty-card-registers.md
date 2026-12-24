---
system: marty
component: "IC card"
question: "What do the high bits of port 0491h, the battery and ready bits of port 048Ah and the attribute memory of a card read?"
impact: low
impact_note: "a program that asks the slot for the kind of the card or for its battery"
filed_from: "[#3803](https://github.com/Tower-of-Power/topemu/issues/3803)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4753 — Registers of the IC card slot

**Question** — Does bit 7 of port `0491h` read as one without a card? What do the battery bits (5 and 4) and the ready bit (3) of port `048Ah` read with a card in the slot? What does the attribute memory of a card read?

**Why it matters** — A program can use them to refuse a card, or to warn about its battery.

**What the references say** — The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc4-input-storage/t49_card.c`, `disc5-pass-fail/c49_card.c`) expect of a console without a card: status `07h`, port `0491h` equal to `01h` after a write of `01h`, and ones in the parts of the window that they read, the first 4 KiB of banks 0 to 3 and the first 32 bytes of the attribute memory. They print the values with a card and expect none. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/drive/memory_card.cpp`), by the same author, reads zero in the battery and ready bits, and ones in the attribute memory. It cites no measurement. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/towns_iccard.sv`) reads the same there, but sets bit 7 of port `0491h` without a card, and reads the protection bit as zero without a card; both disagree with the tests.

**How it could be settled** — The same test on a console with a memory card, with a good and with an empty battery, and with a card that has attribute memory.

**Current implementation choice** — As in the tests and Geartowns. See `crates/top-marty/src/card.rs`.
