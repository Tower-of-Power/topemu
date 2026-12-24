---
system: psx
component: "Controllers and memory cards"
question: "How long after each byte does every device pull the acknowledge line, and for how long?"
impact: medium
impact_note: "controller drivers that wait with a short timeout"
filed_from: "[Controller port specification](../../crates/top-psx/src/sio0.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4550 — Acknowledge timing per device

- **Question** — How long after each byte does every device pull the acknowledge line, and for how long?
- **Why it matters** — The firmware driver waits for the acknowledge interrupt with a timeout. Too late means "no controller"; too early can hide the edge.
- **What the references say** — The register page of `psx-spx` ("Serial Interfaces") describes the acknowledge input and its interrupt without times (`doc (psx-spx)`). Its controller page says that a memory card interrupts about 1,500 clocks after the first bit of a byte, that original cards take about 31,000 more after the seventh byte of a read, and that the line stays low for about 100 clocks. For pads it only gives limits: the firmware ignores a pulse in the first 100 clocks or so after a byte and gives up after 100 µs. Mednafen uses 64 clocks after the byte for pads and 256 for cards, and says that it leaves the long delay out (`single-source (Mednafen)`).
- **How it could be settled** — Record the acknowledge line of each device with a logic analyser.
- **Current implementation choice** — The documented times. A pad gets the time of a memory card, 412 clocks after the last bit (`choice`).
