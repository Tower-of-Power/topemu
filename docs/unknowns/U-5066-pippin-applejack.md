---
system: pippin
component: "Controller ports"
question: "Which address, handler IDs, report lengths and trackball resolution does a real AppleJack have?"
impact: medium
impact_note: "the driver in the ROM reads these; a wrong length or handler ID leaves the controller a plain mouse"
filed_from: "[AppleJack](../../crates/top-machine-pippin/src/applejack.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5066 — Pippin: details of the AppleJack controller

- **Question** — (a) Default address and handler ID, and which other handler IDs the controller takes. (b) Whether the full form of register 0 always has four bytes or only after a switch has changed. (c) Counts per inch of the trackball and the most counts in one report. (d) What a Flush does with a switch that changed. (e) Whether the switch numbers 3 to 7 stand for anything.
- **Why it matters** — The driver in the ROM finds the controller by its default address, selects the full form with a handler ID and reads the switches from the packet.
- **What the references say** — Apple's Pippin technical note on the controller: a custom ADB device whose register 0 is a four-byte packet with the trackball and 18 switches, 0 for pressed, with the numbers of three switches; it prints neither the address nor the handler ID (official, read in a reproduction without the figures). `DingusPPC`: address 3, handler ID `0x01` after a reset and `0x46` for the full form, 300 counts per inch, at most 63 counts in a report, and two bytes unless a switch has changed; it also takes the other handler IDs of a mouse (reference). `ClassicMac` follows it and takes only the two handler IDs (reference, not independent).
- **How it could be settled** — The driver in the ROM, the figures of the technical note, or a recording of the desktop bus with a real controller.
- **Current implementation choice** — `applejack.rs`: address and handler IDs, resolution and the limit as the reference has them; only the two handler IDs; the 13 switches that the references name, with the numbers 3 to 7 always released; four bytes in every report of the full form; a Flush drops the motion and keeps the switches.
