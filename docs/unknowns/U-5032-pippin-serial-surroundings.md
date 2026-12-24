---
system: pippin
component: "Pippin serial controller"
question: "What surrounds the 8530 in the I/O controller: its clocks, its two interrupts, its DMA requests and the LocalTalk support registers?"
impact: low
impact_note: "a serial or network driver that measures the line or waits for a report can take another path at start"
filed_from: "[Pippin serial controller](../../crates/top-machine-pippin/src/serial.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5032 — Pippin: what is around the serial chip

- **Question** — (a) What are PCLK and RTxC, and is anything on TRxC? (b) Does each channel have an interrupt of its own? (c) Which request output of the chip goes to which DMA channel? (d) What do the enhancement registers and the recovery count do? (e) When does the abort detector report, and what does the timer do at zero?
- **Why it matters** — The system software sets up the serial ports and tests for a `LocalTalk` network when it starts.
- **What the references say** — MAME `43299ee9` (`src/mame/apple/heathrow.cpp`) gives RTxC and TRxC as 3.6864 MHz, and in a comment PCLK as 3.672 MHz from an Apple document. It drives both interrupts from the one output of its chip and marks that as doubtful. It lets the output channels always run and drops what they send, and reports an abort as soon as the detector is on; it marks both as a hack. It infers the timer from the behaviour of software. DingusPPC `82aa59be` reports the abort in the same way, has no timer, and gives bit 4 of the enhancement registers as the source of CTS and DCD.
- **How it could be settled** — Apple's documents for the I/O controller or for the earlier part with the same cell; the serial driver in the ROM.
- **Current implementation choice** — `crates/top-machine-pippin/src/serial.rs`: (a) the values of MAME, nothing on TRxC; (b) one for each channel, from its own pending bits; (c) the transmit request on either output, the receive request on its one output; (d) they keep their value; (e) at once, and the timer stays at zero.
