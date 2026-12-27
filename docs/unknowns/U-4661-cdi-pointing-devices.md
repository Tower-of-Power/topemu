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
coordinates (`0..=767`, `0..=559`), `pen_down == 0` mapping to `POINTER_ACTIVE`, `RequestPointerType`
(`0xF3`) return values per device class, and simultaneous front/rear port arbitration?

## Why it matters

Green Book Chapter VI defines four pointing-device classes (`M` relative, `J` maneuvering, `T`
absolute coordinate, `S` absolute screen) connected to two serial ports on the player. While the
1200-baud 7N2 wire framing and 3-byte / 4-byte packet formats are officially documented, the
Mono-I SLAVE MC68HC05 firmware that terminates both ports and translates packets into Channel A
messages has no public datasheet.

## What the references say

- Philips, *CD-i pointing devices* note, August 1990 (**official**): specifies RS-232 levels on
  8-pin mini-DIN, 1200 baud (9600 baud optional), 7 data bits, 2 stop bits, `RTS` negation then
  assertion for 1-byte identification (`M`, `J`, `T`, `S`), the 3-byte signed 8-bit packet layout
  for `M`/`J` (up to 40 packets/s), and the 4-byte unsigned 10-bit packet layout with `pd` and
  reserved bit 4 (`0`) for `T`/`S` (up to 30 packets/s). It does not document Mono-I SLAVE
  internal Channel A scaling or dual-port arbitration.
- Philips / Sony, *CD-i Full Functional Specification* (Green Book), Chapter VI (**official**):
  defines the four device classes and base-case coordinate spaces, without disclosing Mono-I SLAVE
  microcontroller register semantics.
- cdifan, *cdichips*, `mc6805slave.md` (**write-up**, single source) and MAME
  `cdislavehle.cpp` (**emulator**, single source): document Channel A 4-byte pointer state
  messages (`0..=767`, `0..=559`, `POINTER_ACTIVE` bit 3) and `0xF3 0x01`, without modelling the
  serial wire protocol, `T`/`S` absolute packets, or Channel B (see [U-4660](U-4660-cdi-slave-messages.md)).
- Secondary hardware adapter notes report `RTS` low hold >= 10 ms and identification latency up to
  500 ms across third-party controllers (unverified on Philips Mono-I hardware).

## How it could be settled

Capture `RTS`, `CTS`, and `RXD` on both mini-DIN ports of a Mono-I player alongside SLAVE Channel A
and Channel B bus traffic while connecting real `M`, `J`, `T`, and `S` controllers (individually
and in pairs), and verify `0xF3` responses for each class.

## Current implementation choice

- `top_cdi::pointing::SerialLink` models `RTS`/`CTS` handshaking with one 1200-baud byte period
  (`8.333 ms`) of `RTS` low before asserting `RTS`, raising `CTS`, and clocking out the 1-byte
  class ID (`M`, `J`, `T`, `S`) on the next byte period.
- Relative (`M`) devices saturate pending `(dx, dy)` deltas to `-128..=127` per packet and clear
  the accumulator on latch; maneuvering (`J`) devices repeat at 40 pkt/s while deflected without
  clearing deflection; absolute (`T`) and screen (`S`) devices stream at 30 pkt/s while
  `pen_down == true` and emit a final packet on lift (`pen_down: true -> false`) or button change,
  remaining silent while lifted.
- `Absolute::decode` rejects a non-zero reserved bit 4 in byte 1; whether SLAVE ignores it is open.
- `Slave::apply_absolute` maps `(0..=1023, 0..=1023)` onto `(0..=767, 0..=559)` via nearest-integer
  scaling `(coord * max + 511) / 1023` and mirrors `pen_down` onto `POINTER_ACTIVE`.
- `Slave` continues to answer `0xF3 0x01` until per-class SLAVE response codes are verified.
- `Board::poll_pointers` clocks Port 1 then Port 2 in deterministic order on every `1/120 s` byte
  edge, forwarding completed packets to `Slave::apply_packet`.
