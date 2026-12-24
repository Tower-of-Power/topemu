---
system: cd32
component: "controller ports"
question: "Which mice and joysticks pull their second and third button pins up?"
impact: low
impact_note: "a program that does not drive the pot pins first could read a button as held"
filed_from: "[CD32 controller ports](../../crates/top-cd32/src/port.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4969 — Pull-ups of the button pins

- **Question** — Pins 5 and 9 of a controller port have no pull-up on the console. Does the mouse sold with the console's relatives pull them up, and do common joysticks leave them open?
- **Why it matters** — An open pin keeps its level. A program that reads the second button without driving the pin high first gets a different value with and without a pull-up in the device.
- **What the references say** — The Hardware Reference Manual, chapter 8, tells the program to drive the pins high before it reads them (official); it does not describe the devices. WinUAE, at the revision of the [reference note](../research/cd32/references.md), pulls the pins up for a mouse and says in a comment that mice of other makers may not have the resistors. It leaves the pins of a plain joystick open (single source).
- **How it could be settled** — A resistance measurement between pins 5, 9 and 7 of the devices.
- **Current implementation choice** — `Port` in `crates/top-cd32/src/port.rs` pulls up for the mouse and leaves the pins of the joystick open.
