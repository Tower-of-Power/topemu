---
system: marty
component: "Video"
question: "What do bits 6-0 of port 05C8h read, and does a write to CB000h set the flag in bit 7?"
impact: low
impact_note: "a program that compares the whole byte, not bit 7"
filed_from: "[#3773](https://github.com/Tower-of-Power/topemu/issues/3773)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4745 — Port 05C8h below bit 7

**Question** — What do bits 6-0 of port `05C8h` read, and does a write to `CB000h`-`CFF7Fh` set the flag in bit 7?

**Why it matters** — A program that compares the whole byte instead of bit 7 would take the wrong branch.

**What the references say** — Bit 7 tells that the text window was written, and a read clears it, in both. Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/video/video.cpp`) reads all bits as bit 7: `FFh` or `00h`. The FPGA core (`ref: Marty_MiSTer@06075787a98427c88db447717e09fb4b066de097`, `rtl/gatearray/towns_vram_ctrl.sv`) reads the others as zero: `80h` or `00h`. A write to `CB000h`-`CFF7Fh` does nothing in Geartowns and sets the flag in the FPGA core (`rtl/mainboard/marty_mainboard.sv`). The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) do not read the port.

**How it could be settled** — Write a byte at `C8000h` on a console and read the port twice. Then the same with a write to `CB000h`.

**Current implementation choice** — As in Geartowns. See `Memory::take_text_written` in `crates/top-marty/src/memory.rs`.
