---
system: nes
component: "Hwang Shinwei 3D-BLOCK (mapper 355)"
question: "What clocks and resets the PIC16C54 of the 3D-BLOCK cartridge, and in which phase does it sample the address bus?"
impact: medium
impact_note: "moves the interrupt by a few CPU cycles; Block Force splits the screen with it"
filed_from: "[3D-BLOCK microcontroller specification](../../crates/top-nes/src/three_d_block.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3926 — 3D-BLOCK microcontroller clock and reset

## Question

- Is the oscillator input of the PIC16C54 wired to M2, so that one instruction cycle takes four CPU
  cycles?
- Which CPU cycle of the four has the address that the program reads, and how does that phase
  start at power-on?
- Where does the /MCLR pin go: to a supply pull-up, or to a console signal? How long does the
  device reset timer hold the chip?
- Is the watchdog timer enabled in the configuration fuses, and what level does T0CKI have?

## Why it matters

The program watches the address bus and pulls /IRQ low when it sees what it expects. Another phase
or another clock moves the interrupt. A console reset that also resets the chip would change what
the program sees next.

## What the references say

- The [NESdev page](https://www.nesdev.org/wiki/NES_2.0_Mapper_355) gives the port wiring and says
  that the microcontroller runs at a quarter of the CPU clock or M2 rate (single-source). It does
  not say if that is the oscillator rate or the instruction rate. It also says that the status
  bar of *Block Force* jumps slightly on some CPU/PPU alignments.
- The [board analysis](https://forums.nesdev.org/viewtopic.php?f=3&t=16267#p222579) shows the PCB.
- The PIC16C5X data sheet (DS30453D) defines an instruction cycle as four oscillator clocks, with
  the port read in the second and the port write in the fourth.

## How it could be settled

Trace OSC1, /MCLR and T0CKI on an original board. Record M2, the address bus and /IRQ with a logic
analyser from power-on and through a console reset. Read the configuration word of the chip.

## Current implementation choice

M2 is the oscillator, so an instruction cycle takes four CPU cycles. The address is sampled in the
second and /IRQ changes in the fourth. The first group starts with the first CPU cycle after
power-on, without a reset delay. A console reset does not affect the chip. The watchdog timer is
off and T0CKI stays low.
