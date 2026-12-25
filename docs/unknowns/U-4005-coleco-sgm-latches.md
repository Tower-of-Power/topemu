---
system: coleco
component: "Super Game Module mapping"
question: "What are the reset values of the two mapping latches, do they read back, are the ports mirrored, and does RAM keep its contents while disabled?"
impact: medium
impact_note: "module detection and soft reset"
filed_from: "[top-coleco](../../crates/top-coleco/src/sgm.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4005 — Super Game Module latch details

- **Question** — What are the reset values of the two mapping latches, do they read back, are the ports mirrored, and does RAM keep its contents while disabled?
- **Why it matters** — Detection code and games that reset without a power cycle depend on these.
- **What the references say** — The vendor's notes, relayed second-hand, give the two ports, the bits, that the upper RAM is off by default and that software should not touch the enable port again.
- **How it could be settled** — The vendor's technical notes, the reference emulators, a probe program on hardware.
- **Current implementation choice** — Both latches clear at power-on and when the console's reset signal goes active (firmware visible, upper RAM off), as in the reference emulator, the five ports are matched exactly, nothing reads back and RAM keeps its contents.
