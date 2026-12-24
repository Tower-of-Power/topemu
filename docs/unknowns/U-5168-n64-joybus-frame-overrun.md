---
system: n64
component: PIF joybus frame
question: "Does a joybus frame end at byte 63 or byte 64 of PIF RAM, and what does the PIF do with a length byte that holds only a flag?"
impact: resolved
impact_note: "answered by the PIF firmware; a console check remains"
filed_from: "[Joybus specification](../../crates/top-joybus/src/lib.rs) (family plan, ticket S0-JOY)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5168 — Joybus frames that overrun PIF RAM

## What is known

The disassembly of the PIF firmware that the N64brew wiki page *PIF-NUS* cites
answers all three questions (`cmodel.c`, commit
`69dfe40baeb806271e55a3bb69733ce08b1390c3`, read 2026-12-24, `doc-verified`):

- The last byte is no room for a transfer. A transfer that would reach it is
  dropped and ends the parsing (`joybusCommandAdvance`).
- A transmit length of `0x40`, `0x80` or `0xC0` is no marker. It takes its
  channel and two bytes, and its flag acts when the frame runs: `0x40` resets
  the channel, the other two skip it (`joybusCopySendCount`).
- After the reset flag no command goes out, and the receive length keeps its
  flags (`joybusCopySendCount`).

The firmware keeps only the position of each transfer. It reads the lengths
and flags from PIF RAM each time the frame runs.

## Current code path

`top_joybus::parse` and `top_joybus::run` do this.

## How to settle

A console check with a test program would confirm it.
