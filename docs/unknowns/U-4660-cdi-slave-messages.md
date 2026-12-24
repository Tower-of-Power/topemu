---
system: cdi
component: "SLAVE microcontroller"
question: "What are the complete SLAVE channel messages, their bit packing, the acknowledge and stall behaviour, and the internal ROM versions?"
impact: high
impact_note: "no pointer, key, front panel or drive control without them; the system software talks to the SLAVE during start-up"
filed_from: "[SLAVE interface](../../crates/top-cdi/src/slave.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4660 — SLAVE channel messages, packing and ROM versions

## Question

What are the complete SLAVE channel messages, their bit packing, the acknowledge and stall
behaviour, and the internal ROM versions?

## Why it matters

The system software queries the SLAVE while it starts and receives every pointer movement and
key through it. The microcontroller's own program is a firmware image that must be identified
by hash per player model if it is ever run instead of modelled by its messages.

## What the references say

cdifan, *cdichips*, `mc6805slave.md` (write-up, single source) gives the base addresses, four
channels at odd offsets, five commands and three responses on channels A and C, and a
level-type interrupt while a response byte waits. It marks as still to be added: further
messages on channels A and C, everything on channels B and D, and the control key codes. It
does not state the interrupt level, how a byte is acknowledged, the timing of the delayed bus
acknowledge, the ROM versions or the clock. Its table for enabling key events contradicts
itself about the reply. The bit packing of the pointer coordinates and of the key code was not
read in detail in this run.

MAME, `src/mame/philips/cdislavehle.cpp:55-415` at commit
`6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (emulator, single source) answers the messages without
running the microcontroller's program. It gives the messages of channel D, the audio, display and
status messages of channel C, the packing of the pointer coordinates, and chosen answer delays.
Channel B, three messages of channel D, the key code packing and the real delays stay open.

## Current behaviour

`top_cdi::slave::Slave` answers as that model does. It produces no key events, and it accepts the
messages with no known effect without acting on them.

## How to resolve

Take a reference emulator's documented message set as the contract; confirm lengths and
packing with a logic capture of the channel registers on a real player; record the internal
ROM by hash from a player owner.
