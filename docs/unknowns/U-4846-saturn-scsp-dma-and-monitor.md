---
system: saturn
component: "SCSP DMA and slot status"
question: "When does DMA finish, what happens at address limits, and when does a new slot selection reach the monitor?"
impact: medium
impact_note: "sound drivers polling transfer completion or sampling a playing voice"
filed_from: "[SCSP rules 15 and 16](../../crates/top-scsp/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4846 — SCSP internal transfers and slot status

## Question

How long does DEXE stay high and when can a new transfer reuse the
address and length? What does zero length do? What is visible past the
fitted RAM or register file, or when a transfer reaches the DMA controls?
After an MSLC write, which sample supplies the address, stage and level
to a CPU read or a DMA copy of the monitor?

## Why it matters

A driver can start a bank of slots, then poll for completion or wait for
an interrupt. A different completion edge can move key-on by a sample.
A stale address can make a polling loop refill the wrong part of a buffer.

## What the references say

- Sega's [SCSP manual](https://antime.kapsi.fi/sega/files/ST-077-R2-052594.pdf)
  (official, pp. 20–21, 89, 97–98, 101–102) places DMA below the sample
  engines and refresh, above both CPUs. It gives the direction, word
  transfer, zero fill, completion signal and 4096-sample monitor unit.
  It warns against overrunning either region and explicitly prohibits DMA
  access to the controller. It gives no completion schedule. See also
  [U-4844](U-4844-saturn-sound-processor-bus.md) for CPU waits.
- Mednafen at `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc` (single-source,
  `src/ss/scsp.inc:49,580–590,622–673,958–1003,1540–1562,1615–1634,1658–1659`)
  completes at the command write, even for an empty block. The programmed
  addresses and length survive. The memory counter crosses the unfitted
  half before wrapping. Slot status updates once per sample.
- Ymir at `e12c8689a1fb8d85d679315abc815a6add9fd310` (single-source,
  `libs/ymir-core/src/ymir/hw/scsp/scsp.cpp:849–869` and
  `libs/ymir-core/include/ymir/hw/scsp/scsp.hpp:747–771,977–1064`) advances
  the programmed counters, wraps the RAM address at 512 KiB and reads
  the selected slot directly.

## How it could be settled

On a named board, time the first clear DEXE read and both interrupts
for several in-range blocks with varying slot and DSP loads. Restart
with only a high-byte write and distinguish the addresses with guard
words. Alternate MSLC between a silent slot and one passing sample 4096.
Compare consecutive reads and a copy to RAM at different sample phases.
Look for a chip test report on prohibited transfers.

## Current implementation choice

Rules 15 and 16 follow Mednafen for completion, counter retention and
monitor timing. Unfitted RAM and unmapped ports supply zero and discard
writes. The model skips each prohibited controller word in either
direction while advancing both offsets. This bounds every command and
prevents nested starts. There is no measurement of that case.
