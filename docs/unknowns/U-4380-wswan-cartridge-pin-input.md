---
system: wswan
component: "Bandai 2003"
question: "What does port 0xCD read for a cartridge pin that is set as an input, and what do ports 0xCC and 0xCD hold at power-on?"
impact: low
impact_note: "only cartridges with a part on the four pins, which are accessories and development boards"
filed_from: "[top-machine-wswan](../../crates/top-machine-wswan/src/cartridge.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4380 — Cartridge pins set as inputs

**Question** — What does port 0xCD read for a cartridge pin that is set as an input, and what do ports 0xCC and 0xCD hold at power-on?

**Why it matters** — A program that looks for a part on the pins would find a different answer.

**What the references say** — The WSdev wiki ("Bandai 2003", https://ws.nesdev.org/wiki/Bandai_2003, single-source) lists a direction register and a level register of four bits each. The research notes hold nothing about input levels or the state after reset.

**What the reference emulator does** — It has no Bandai 2003 ports: from port 0xC9 up every read is open bus `ref: Mesen2@b9fa69dd:Core/WS/Carts/WsCart.cpp:39-60`.

**How it could be settled** — Read both ports after power-on, and port 0xCD with the pins as inputs, on a board with nothing connected to them.

**Current implementation choice** — Both registers start at zero, an input reads zero, and a level written to an input is kept until the pin becomes an output.
