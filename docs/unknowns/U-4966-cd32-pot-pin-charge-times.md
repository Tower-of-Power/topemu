---
system: cd32
component: "Paula pot pins"
question: "How fast do the pot pins of the CD32 change level, and what does the counter of a pin that is an output do?"
impact: low
impact_note: "a pad read that switches pin 5 and reads at once could differ"
filed_from: "[Paula pot pins](../../crates/top-paula/src/pot.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4966 — Charge times of the pot pins

- **Question** — How many lines does a pot pin need to go from low to high through an output, through a pull-up in a device, and while it floats? Does a counter run while its pin is an output?
- **Why it matters** — The CD32 pad is switched to its shift mode with pin 5 of the port, which is a pot pin. A program that switches it and reads at once depends on the delay.
- **What the references say** — Hardware Reference Manual, chapter 8: "large capacitors on these lines", up to 300 microseconds for a change, which is about five lines; an output disconnects the pot circuit (official). WinUAE moves its capacitor value fast for an output and slowly for a resistor, stops the counter of a high output and lets it run while a button holds an output low. It gives no source for the rates.
- **How it could be settled** — The component values from the service manual schematics, or a test program on a console that switches the pin and samples `POTGOR` for some lines.
- **Current implementation choice** — A driven or pulled pin changes at once, an open pin keeps its level, and a counter runs while its pin is low whichever side holds it low. The controllers in `crates/top-cd32/src/port.rs` do the same, so a pad follows pin 5 without a delay.
