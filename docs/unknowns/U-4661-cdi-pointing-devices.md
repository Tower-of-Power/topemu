---
system: cdi
component: "Pointing devices and SLAVE serial ports"
question: "What are the exact RTS/CTS timing bounds, Mono-I SLAVE 10-bit absolute coordinate scaling, 0xF3 per-class codes, and simultaneous dual-port arbitration rules?"
impact: medium
impact_note: "affects absolute tablet/screen coordinate mapping, pen-up reporting, and dual-controller games"
filed_from: "[Pointing devices specification](../../crates/top-cdi/src/pointing.rs) (epic #2801)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4661 — Pointing-device RTS/CTS timing, absolute scaling, and dual-port arbitration

## Question

What are the exact `RTS` low-pulse hold width and identification response delay, Mono-I `CTS`
pin wiring, SLAVE firmware conversion from 10-bit absolute coordinates (`0..=1023`) to Channel A
coordinates (`0..=767`, `0..=559`), `pen_down == 0` mapping to `POINTER_ACTIVE`, maneuvering
integration semantics, `RequestPointerType` (`0xF3`) return values per device class, and
simultaneous front/rear port arbitration?

## Why it matters

Green Book Appendix VII.2 §2.5.1.1 defines four pointing-device classes (`M` relative, `J`
maneuvering, `T` absolute coordinate, `S` absolute screen) connected to two serial ports on the
player. While the 1200-baud 7N2 wire framing and 3-byte / 4-byte packet formats come from the
Philips pointing-device note, the Mono-I SLAVE MC68HC05 firmware that terminates both ports and
translates packets into Channel A messages has no public datasheet.

## What the references say

- Philips, *CD-i pointing devices* note, August 1990 (**official**): specifies RS-232 levels on
  8-pin mini-DIN, 1200 baud (9600 baud optional), 7 data bits, 2 stop bits, `RTS` negation then
  assertion for 1-byte identification (`M`, `J`, `T`, `S`), the 3-byte signed 8-bit packet layout
  for `M`/`J` (up to 40 packets/s), and the 4-byte unsigned 10-bit packet layout with `pd` and
  reserved bit 4 (`0`) for `T`/`S` (up to 30 packets/s). It does not document Mono-I SLAVE
  internal Channel A scaling, bit-4 receive tolerance, or dual-port arbitration.
- Philips / Sony, *CD-i Full Functional Specification* (Green Book), Appendix VII.2, §2.5.1.1
  (**official**): defines the four pointing-device classes (relative coordinate, maneuvering,
  absolute coordinate, absolute screen) without disclosing Mono-I SLAVE microcontroller register
  semantics.
- cdifan, *cdichips*, `mc6805slave.md` (**write-up**, single source) and MAME
  `cdislavehle.cpp` (**emulator**, single source): document Channel A 4-byte pointer state
  messages (`0..=767`, `0..=559`, `POINTER_ACTIVE` bit 3) and `0xF3 0x01`, without modelling the
  serial wire protocol, `T`/`S` absolute packets, or Channel B (see [U-4660](U-4660-cdi-slave-messages.md)).

## How it could be settled

Capture `RTS`, `CTS`, and `RXD` on both mini-DIN ports of a Mono-I player alongside SLAVE Channel A
and Channel B bus traffic while connecting real `M`, `J`, `T`, and `S` controllers (individually
and in pairs), and verify `0xF3` responses for each class.

## Current implementation choice

- `Board::poll_pointers` keeps `RTS` negated until the next `1/120 s` byte edge after power-on,
  connect, or `reset_handshake` (`0..8.333 ms` depending on tick phase; one full `8.333 ms` byte
  period from tick 0), then asserts `RTS`, raises `CTS`, and clocks out the 1-byte class ID
  (`M`, `J`, `T`, `S`) on the next byte edge.
- Relative (`M`) devices saturate pending `(dx, dy)` deltas to `-128..=127` per packet and clear
  the accumulator on latch; maneuvering (`J`) devices repeat at 40 pkt/s while deflected without
  clearing deflection, and `Slave::apply_packet` integrates maneuvering packets onto `(0..=767,
  0..=559)` identically to relative motion.
- Absolute (`T`) and screen (`S`) devices stream at 30 pkt/s while `pen_down == true` and emit a
  final packet on lift (`pen_down: true -> false`) or button change, remaining silent while lifted.
- `Absolute::decode` rejects a non-zero reserved bit 4 in byte 1; whether SLAVE ignores it is open.
- `Slave::apply_absolute` maps `(0..=1023, 0..=1023)` onto `(0..=767, 0..=559)` via nearest-integer
  scaling `(coord * max + 511) / 1023` and mirrors `pen_down` onto `POINTER_ACTIVE`, updating the
  pointer coordinates on pen-up packets as well.
- The session (`crates/top-session/src/cdi/input.rs`) sets `pen_down` while the host pointer is over
  the picture, with or without a button, and clears it off the picture with the last position kept.
  Whether a real tablet sets `pd` for a pen that hovers is open.
- A device that replaces another one identifies itself and is then silent until it moves or a button
  changes. `Slave` keeps the last report of the old device until then, a button that was down
  included. What the real SLAVE makes of the exchange is open.
- `Slave` continues to answer `0xF3 0x01` until per-class SLAVE response codes are verified.
- `Board::poll_pointers` clocks Port 1 then Port 2 in deterministic order on every `1/120 s` byte
  edge, forwarding completed packets to `Slave::apply_packet`.
