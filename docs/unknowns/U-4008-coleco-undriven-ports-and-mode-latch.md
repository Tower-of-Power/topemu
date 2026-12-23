---
system: coleco
component: "port decode"
question: "What does the processor read from an unconnected port, what is the controller mode latch after power-on, and can an interrupt acknowledge raise a port strobe?"
impact: low
impact_note: "software that reads a port before setting the mode"
filed_from: "[top-coleco](../../crates/top-coleco/src/io.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4008 — Undriven port reads, mode latch at power-on, strobes during interrupt acknowledge

- **Question** — What does the processor read from an unconnected port, what is the controller mode latch after power-on, and can an interrupt acknowledge raise a port strobe?
- **Why it matters** — They decide what unusual software sees; the firmware sets the mode before every read.
- **What the references say** — The decoder leaves two read outputs unconnected and does not include the M1 signal, per a community schematic redraw. Nothing documents the values.
- **How it could be settled** — A probe program on hardware; the reference emulators.
- **Current implementation choice** — The latch starts in joystick mode. Unconnected reads are reported as such and the machine assembly supplies the value.
