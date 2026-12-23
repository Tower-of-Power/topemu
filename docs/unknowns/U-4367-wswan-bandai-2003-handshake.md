---
system: wswan
component: "Cartridge mapper"
question: "What address sequence unlocks ROM access on the Bandai 2003 after power-up?"
impact: low
impact_note: "needed only when the real boot ROM runs with a 2003 cartridge"
filed_from: "[top-wswan](../../crates/top-wswan/src/cart.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4367 — Power-up handshake of the Bandai 2003

**Question** — What address sequence unlocks ROM access on the Bandai 2003 after power-up?

**Why it matters** — With the boot ROM running, a 2003 cartridge that stays locked would not start.

**What the references say** — The WSdev wiki ("Bandai 2003", https://ws.nesdev.org/wiki/Bandai_2003, single-source) says the chip watches the address lines during a handshake after power-up and inhibits ROM access until it completes, and marks the mechanism as a TODO.

**How it could be settled** — Logic-analyser capture of the address lines of a console starting a 2003 cartridge.

**Current implementation choice** — No lock is modelled: ROM is readable from power-up.
