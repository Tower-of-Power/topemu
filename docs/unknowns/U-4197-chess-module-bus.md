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
- **What the references say** — Public descriptions agree that the module has its own processor and memory and that the console only draws the board and reads the keys (`corroborated`). The processor family and memory sizes were seen only in a form excluded by the clean-room rule and are treated as unconfirmed. The Philips service manual for the module has the schematic (`official`, not yet read).
- **How it could be settled** — Reading the service manual's schematic; then the module's own program gives the handshake.
- **Current implementation choice** — Nothing in the tree. The plan's CHESS ticket starts with reading the service manual.
