---
system: cdi
component: "Digital Video Cartridge"
question: "Which addresses do the cartridge's RAM, registers, ROM and decoder memory answer at, and when does the decoder memory appear?"
impact: high
impact_note: "every title that needs the cartridge, and the memory size the system finds at boot"
filed_from: "[CD-i research note](../research/cdi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4680 — Address map of the Digital Video Cartridge

## Question

Which addresses do the cartridge's RAM, registers, ROM and decoder memory answer at, and when does
the decoder memory appear?

## Why it matters

The system measures its memory at boot by probing it. A window that answers when it should not
changes the amount of memory it finds, and the cartridge's driver is loaded from the cartridge ROM.

## What the references say

MAME at commit `6d6de13e5f38`, `src/mame/philips/cdidvc.cpp:95` and `cdi.cpp:112` (reference
behaviour, which itself cites the notes of an FPGA core, so this is one witness):

| Range | Target |
|---|---|
| `0xD00000`–`0xDFFFFF` | 1 MB of system RAM |
| `0xE00000`–`0xE3FFFF` | registers, decoded on 16 bits, so repeated every 64 KB |
| `0xE40000`–`0xE7FFFF` | ROM, 128 KB |
| `0xE80000`–`0xEFFFFF` | 512 KB of memory of the video decoder |

Inside the registers, offset `0x3000` is the audio decoder, `0x4000` the video decoder and `0x1000`
a pixel clock select. The decoder memory gives a bus error until the registers were written 64
times; the source says that this only keeps the memory probe out and that the real mechanism is not
known.

## Current behaviour

Nothing is implemented.

## How to resolve

A bus capture on a cartridge, or the address decoder of the board. For the model, use the table
above.
