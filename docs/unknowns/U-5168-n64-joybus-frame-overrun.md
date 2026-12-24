---
system: n64
component: PIF joybus frame
question: "Does a joybus frame end at byte 63 or byte 64 of PIF RAM, and what does the PIF do with a length byte that holds only a flag?"
impact: low
impact_note: "only malformed frames; test ROMs may probe it"
filed_from: "[Joybus specification](../../crates/top-joybus/src/lib.rs) (family plan, ticket S0-JOY)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5168 — Joybus frames that overrun PIF RAM

## What is known

The N64brew wiki page *PIF-NUS* (read 2026-12-24, community documentation,
which cites a disassembly of the PIF firmware) says that a transfer that does
not fully fit in PIF RAM is ignored and ends the parsing. It gives `0x01` to
`0x3F` as the valid transmit lengths, with the upper two bits ignored while
parsing. Two details stay open:

- whether the last byte, which is the command byte, counts as room for a
  transfer;
- what a transmit length of `0x40`, `0x80` or `0xC0` does. These are not
  escape codes, and their length field is zero;
- whether the command of a transfer still goes out after the reset flag of
  its transmit length reset the device.

## Current code path

`top_joybus::parse` ends the frame area before the command byte and treats
those three values as a transfer that sends no bytes. `top_joybus::run` sends
no command after a reset flag.

## How to settle

The disassembly the page cites answers all of them. Ticket R-SPEC-PIF reads it.
