---
system: wswan
component: "Link cable"
question: "When does the peer see a received byte, and what happens if either UART changes speed or enable during a frame?"
impact: medium
impact_note: "link synchronization, mismatched speeds and port reconfiguration"
filed_from: "[Cable model](../../crates/top-wswan/src/serial/link.rs) (#2951)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4385 — WonderSwan link receive timing

- **Question** — Which edge raises receive ready relative to the sender's stop bit? Can a receiver enabled late, a speed mismatch, or a mid-frame control write produce a byte?
- **Why it matters** — A program may poll ready or change direction as soon as its transmit buffer empties. A partner's interrupt can race that change.
- **What the references say** — The [WSdev UART page](https://ws.nesdev.org/wiki/UART) gives the two speeds, buffers and status bits (single-source). Mesen2 models the transmit interval but has no peer receiver (`ref: Mesen2@b9fa69dd:Core/WS/WsSerial.cpp:11-76`, single-source). Neither settles the receive phase. [U-4378](U-4378-wswan-serial-buffer-edges.md) covers overrun and buffer replacement.
- **How it could be settled** — Connect two consoles, transmit alternating and constant patterns at both rates, and capture TX and a cartridge pin toggled by the receive handler. Sweep the receiver enable and speed writes across the frame and log the data and status ports.
- **Current implementation choice** — The last tick of the ten-bit interval drives a byte. One crystal tick later the peer accepts it before its next processor step. The send countdown keeps its initial duration. Sample enable and speed at completion and reception, ignoring disabled, mismatched and diagnostic rates. No corrupted bits are synthesized.
