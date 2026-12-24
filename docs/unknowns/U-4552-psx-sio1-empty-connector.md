---
system: psx
component: "Serial port"
question: "What do the transmit flags, the timer field and the internal register of the serial port read with nothing attached, and what does its reset bit clear?"
impact: low
impact_note: "titles with a two-console mode that probe for the cable; hardware test programs"
filed_from: "[serial port specification](../../crates/top-psx/src/sio1.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4552 — Serial port with an empty connector

- **Question** — What do the transmit flags, the timer field and the internal register of the serial port read with nothing attached, and what does its reset bit clear?
- **Why it matters** — A title with a two-console mode may look at the flags to decide whether a cable is present.
- **What the references say** — The community hardware specification says the ready flag "depends on CTS" and the idle flag "depends on TXEN and on CTS" without saying whether the flags read zero or only stop changing. The reset bit resets "most registers" to zero without a list. The timer field is marked with a question mark. The internal register at `0x1f80_105c` returns a rotated and masked form of the value written, described as uncertain (`doc (psx-spx)`).
- **How it could be settled** — A test program on a console with no cable: read the status after a reset, with each combination of the transmit enable bit, before and after a write to the data register; write and read the internal register.
- **Current implementation choice** — The two flags are latches: set after a reset, cleared by a write to the data register, and then left clear because the transfer cannot start. A reset clears every register and flag. The timer field reads zero. The internal register is not modelled.
