---
system: a5200, a7800
component: "NMI lost at the IRQ/BRK status push"
question: "Is the loss unconditional, or does it depend on the source's pulse width? Does MARIA trigger it?"
impact: medium
impact_note: "SALLY discards the edge"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1902 — NMI lost at the IRQ or BRK status push

- System — `a5200`, `a7800`
- Impact — medium
- Source keys and contract — `crates/top-6502` header, 6502C SALLY variant
  point 5, references 33 and 34; #447

## Question

Is an NMI edge first sampled in cycle 5 of an IRQ or BRK entry always lost on
SALLY, or does it depend on the width of the source's pulse? Does MARIA's NMI
trigger it too?

## Why it matters

A lost interrupt skips a display list handler or a vertical blank handler.
Software that uses POKEY IRQs during display interrupts can observe it.

## What the references say

The Altirra manual records the loss with ANTIC's NMI and an IRQ or BRK
sequence, and notes NMIST is still updated. Its explanation suggests that the
short pulse matters. Altirra 4.40 has the behaviour as an option that is off
by default. The shared NMOS rule would keep the edge pending.

## How it could be settled

Run an exactly timed BRK against a display list interrupt on a 5200 and count
handler entries. Repeat on a 7800 with a MARIA interrupt.

## Current implementation choice

The edge is discarded on SALLY when the entry already selected the IRQ vector.
Oracle captures turn on Altirra's "Allow NMI blocking" option.
