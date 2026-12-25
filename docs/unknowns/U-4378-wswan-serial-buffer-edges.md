---
system: wswan
component: "Serial port"
question: "Is the send buffer separate from the shift register, and what happens to a byte written or received while a buffer is full, or while the port is off?"
impact: low
impact_note: "programs wait for the status bits; matters for link play"
filed_from: "[system chip crate](../../crates/top-wswan/src/serial.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4378 — Edges of the WonderSwan serial buffers

- **Question** — Is the send buffer separate from the shift register, and what happens to a byte written or received while a buffer is full, or while the port is off?
- **Why it matters** — With a separate shift register the buffer would be free almost at once after the first byte, and the send interrupt would come one byte earlier. A link partner would see a different byte after an early write.
- **What the references say** — The WSdev "UART" page gives a one-byte buffer each way, the status bits and the two level interrupts, which work only while the port is on (single-source). It does not mention a shift register, a write to a full buffer or a port that is off.
- **What the reference emulator does** — `single-source (Mesen2)`. One stage: the send buffer is full for the ten bits of the byte, and another write replaces the byte and starts the time again. Status bit 2 reads zero while the port is off `ref: Mesen2@b9fa69dd:Core/WS/WsSerial.cpp:11-76`. It never receives a byte.
- **How it could be settled** — On a console, time the send interrupt after one and after two quick writes. With two consoles linked, write twice in a row and read what arrives; let the receive buffer overflow and read which byte stays.
- **Current implementation choice** — As the reference for sending. For receiving, `inferred`: the byte that finds the buffer full is lost, a port that is off does not listen, and reading the data port empties the buffer (`crates/top-wswan/src/serial.rs`).
