---
system: wswan
component: "Bandai 2003"
question: "What do ports 0xCC and 0xCD hold at power-on, and does port 0xCD read the pin or the register when a part drives a pin that is set as an input?"
impact: low
impact_note: "only cartridges with a part on the four pins, which are accessories and development boards"
filed_from: "[top-machine-wswan](../../crates/top-machine-wswan/src/cartridge.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4380 — Cartridge pins at power-on and as inputs

**Question** — What do ports 0xCC and 0xCD hold at power-on, and does port 0xCD read the pin or the register when a part drives a pin that is set as an input?

**Why it matters** — A program that looks for a part on the pins would find a different answer.

**What the references say** — The WSdev wiki ("Bandai 2003", https://ws.nesdev.org/wiki/Bandai_2003, single-source) lists a direction register and a level register of four bits each, and says that a pin set as an input is pulled down weakly. It does not give the power-on values or say what a read of port 0xCD returns.

**What the reference emulator does** — It has no Bandai 2003 ports: from port 0xC9 up every read is open bus `ref: Mesen2@b9fa69dd:Core/WS/Carts/WsCart.cpp:39-60`.

**How it could be settled** — Read both ports after power-on, and port 0xCD with a pin as input and tied high.

**Current implementation choice** — Both registers start at zero, and an input reads zero because of the pull-down. A level written to an input is kept until the pin becomes an output.
