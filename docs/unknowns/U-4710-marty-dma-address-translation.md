---
system: marty
component: "DMA"
question: "How does the console treat the high byte of a DMA address, and which of the computers' 32-bit device addresses does it translate?"
impact: medium
impact_note: "CD or floppy transfers that land in the wrong place"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4710 — DMA addresses on the 24-bit map

**Question** — How does the console treat the high byte of a DMA address, and which of the computers' 32-bit device addresses does it translate?

**Why it matters** — CD or floppy transfers that land in the wrong place.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) translates a list of the computers' high addresses to their 24-bit places. the *FM TOWNS Technical Databook* (3rd ed.) covers only the 32-bit machines. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/mainboard/marty_mainboard.sv`) has the same list of high bytes and destinations: `80h`, `81h`, `40h`, `C0h` and `C2h`. For every other value it ignores the high byte, which also takes the system ROM at `FFFC0000h` to `FC0000h`. It cites no measurement, and it differs from Geartowns in how far some windows repeat.

**How it could be settled** — A test that sends a sector to each candidate address and searches for it.

**Current implementation choice** — The reference emulator's list, with one high byte for each channel at port `00A7h` and no carry into it. The FPGA core has a single byte for all four. A value outside the list is ignored. The windows of 512 KiB repeat as in the FPGA core; in Geartowns an offset above 512 KiB runs into the next window. `C2000000h` goes to `E00000h`, where this console shows nothing: its operating system ROM is at `600000h`, and no source says that the translation follows it. See `crates/top-marty/src/dma.rs`.
