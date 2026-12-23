---
system: wswan
component: "Key matrix"
question: "Does a held button read as one or zero at port 0xB5, and on which bits of the third group do Start, A and B sit?"
impact: high
impact_note: "every input"
filed_from: "[top-wswan](../../crates/top-wswan/src/keys.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4373 — Key matrix polarity and the bits of Start, A and B

**Question** — Does a held button read as one or zero at port 0xB5, and on which bits of the third group do Start, A and B sit?

**Why it matters** — Every input read depends on it.

**What the references say** — The WSdev wiki ("Keypad", https://ws.nesdev.org/wiki/Keypad, single-source) draws the matrix with Start on bit 1, A on bit 2 and B on bit 3 of the group selected by bit 6, while its 12-bit mask convention lists Start, A, B on bits 0, 1, 2. It does not state the polarity. It says the boot ROM leaves the port at 0x40.

**How it could be settled** — Any reference emulator trace of a button press, or the public test suite's input screen on hardware.

**Current implementation choice** — `keys::MATRIX` follows the drawing and `PRESSED_READS_ONE` is true. Both are one table and one constant, to be confirmed against the reference before the first input test.
