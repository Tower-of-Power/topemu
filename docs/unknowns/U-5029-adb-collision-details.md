---
system: pippin
component: "Apple Desktop Bus"
question: "What does the host receive when two devices at one address answer with a different number of bytes, and do Apple's own devices send a random number in register 3?"
impact: low
impact_note: "only matters while two devices share an address"
filed_from: "[Apple Desktop Bus](../../crates/top-adb/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5029 — ADB: details of a collision

- **Question** — (a) Two devices at one address start with the same bytes and one sends more of them. Does the host see the short answer, the long one, or an error? (b) Do Apple's mouse, keyboard and controller return a random number in the address field of register 3, or the address itself?
- **Why it matters** — Two controllers of the same kind share an address after a reset. The host tells them apart only if their answers differ.
- **What the references say** — Apple Technical Note HW01: a device "should" return a random value, and some devices pick equal numbers and cannot be separated (official). Microchip AN591 returns a random address (official for its own part). MAME and QEMU have at most one device of a kind and return the address or the status bits (one emulator each). None covers (a).
- **How it could be settled** — *Guide to the Macintosh Family Hardware*, chapter 8, the ADB specification, or a recording of the wire with two controllers.
- **Current implementation choice** — `crates/top-adb`: (a) the short answer wins; (b) a random number from a generator in the state of each device.
