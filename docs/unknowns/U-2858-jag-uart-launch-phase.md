---
system: jaguar
component: "Jerry UART launch and baud-change phase"
question: "When does an idle holding register launch a character, and can a new divider change a character in flight?"
impact: low
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2858 — Jerry UART launch and baud-change phase

- System — `jaguar`
- Impact — low — software timing ASI transmit interrupts
- Source keys and contract — `crates/top-jerry/src/lib.rs`, notes 25–28

## Question

When does the first character move from an idle holding register to the
transmit shifter? Does an ASICLK store take effect during a character?
What happens if software writes ASIDATA while TBE is clear?

## What the references say

The Technical Reference Manual rev. 8, pp. 93–95, defines the bit rate
and the double buffer. The implementation contract also identifies the
holding-register-empty edge as the transmit interrupt source. It does
not specify the launch phase or the effect of a baud change in flight.

## How it could be settled

Time the transmit pin and the ASI interrupt around stores to ASIDATA and
ASICLK on an otherwise idle link. Repeat with a second byte queued.

## Current implementation choice

Move the first byte to the shifter one programmed bit time after the
write. Use the baud setting at launch for its 11-bit character. Move a
queued byte to the shifter at the preceding character's completion. A
write while TBE is clear replaces the queued byte.
