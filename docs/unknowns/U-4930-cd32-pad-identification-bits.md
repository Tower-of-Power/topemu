---
system: cd32
component: "CD32 pad"
question: "On which edge does the pad shift, and what does it read from the third bit after the buttons on?"
impact: medium
impact_note: "controller type detection by the firmware and by titles"
filed_from: "[CD32 pad specification](../../crates/top-cd32/src/pad.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4930 — Pad identification bits and clock edge

- **Question** — After blue, red, yellow, green, right shoulder, left shoulder and play / pause, software reads further bits to tell a pad from a joystick or mouse. Sources give `1 0 0` and `1 1 0 0` for them. The shifting edge (rising is the documented one) and the highest clock rate the pad follows also need a primary source.
- **Why it matters** — The operating system's controller detection and some titles decide the device type from these bits; a wrong sequence makes the pad look like a joystick.
- **What the references say** — A pin and shift-register description of the pad gives the button order, shifting on the rising edge of pin 6, and a table ending in `1 1 0 0` (secondary). Notes on a third-party adapter quote a test program expecting `1 0 0` (secondary). WinUAE and MAME, at the revisions of the [reference note](../research/cd32/references.md), return 1 once and then 0, and shift on the falling edge. The pad driver of AROS takes a device as a pad only if the two bits after the buttons are 1 and 0; it reads before each whole pulse, so it does not show the edge. The `lowlevel.library` documentation describes the result bits, not the wire sequence (official, silent on the question).
- **How it could be settled** — The pad's schematic (an 8-bit parallel-load shift register with a tied input would settle it), or a capture on real hardware.
- **Current implementation choice** — `Pad` in `crates/top-cd32/src/pad.rs` models an 8-bit register whose eighth input is high and whose serial input is low: one high bit, then low, as the two emulators do. It shifts on the rising edge.
