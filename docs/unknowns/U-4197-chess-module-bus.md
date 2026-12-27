---
system: odyssey2
component: "Chess module C7010"
question: "What are the second processor's clock, its ROM and RAM sizes, the addresses of the two latches between the cartridge port and its bus, and the handshake the two programs use?"
impact: medium
impact_note: "the one title that needs the module"
filed_from: "[Odyssey² research note](../research/odyssey2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4197 — Chess module: processor clock, memory sizes, latches and handshake

- **Question** — What are the second processor's clock, its ROM and RAM sizes, the addresses of the two latches between the cartridge port and its bus, and the handshake the two programs use?
- **Why it matters** — The module is a second computer; without the latch protocol the console program waits forever.
- **What the references say** — Public descriptions agree that the module has its own processor and memory and that the console only draws the board and reads the keys (`corroborated`). The processor family and memory sizes were seen only as a search extract of an emulator comment and are treated as unconfirmed. The Philips service manual for the module has the schematic (`official`, not yet read). [MAME's module source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/bus/odyssey2/chess.cpp) gives an NSC800 at 4.433619 MHz, 8 KiB ROM at 0, 2 KiB RAM at `$E000`, port 1 bit 1 low as its reset, and one latch each way: console writes to `$80–$FF` and reads where bits 7 and 5 are set, both with port 1 bits 0 and 4 low.
- **How it could be settled** — Reading the service manual's schematic; then the module's own program gives the handshake.
- **Current implementation choice** — Implemented from the pinned reference in `top-odyssey2::chess` and `top-machine-odyssey2::chess` using `top-z80` (`Silicon::Cmos`, provisionally; MAME's `nsc800.cpp` shares Z80 flag behaviour and the NSC800's extra RSTA/B/C interrupt lines are unused by the C7010). The 4,433,619 Hz figure from MAME is used directly as the T-state clock (whether the real board divides a 4.433619 MHz crystal by 2 is unconfirmed), and unmapped NSC800 reads (`$2000-$DFFF`) return `$FF` as an open-bus assumption (MAME leaves that range unmapped without specifying `$FF`). Schematic confirmation remains open.
