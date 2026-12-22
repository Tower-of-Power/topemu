---
system: snes
component: "NEC DR mode switches and bus strobes"
question: "What is visible on the host bus when DRC changes mid-word or a strobe coincides with a DSP access?"
impact: high
impact_note: "DMA and exact cuts can observe byte-lane changes and RQM transitions even when ordinary polling is stable."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3012 — NEC DR mode switches and bus strobes

- System — `snes`
- Impact — high
- Source keys and contract — [S-SNES-NEC](../../crates/top-core/src/snes/chips/nec_dsp.rs), #908, M-SNES D1/D6 (#651)

## Question

What is visible on the host bus when DRC changes mid-word or a strobe coincides with a DSP access?

## Why it matters

DMA and exact cuts can observe byte-lane changes and RQM transitions even when ordinary polling is stable.

## What the references say

**Consensus** covers low-byte first transfer order and RQM
acknowledgement at the last byte (`Core/SNES/Coprocessors/DSP/NecDsp.cpp:208–273`,
`ares/component/processor/upd96050/memory.cpp:1–42`).
Mesen2 exposes the retained DRS during 8-bit operation if firmware switches
width mid-transfer. ares and bsnes v115 suppress that bit on readback
(`ares/component/processor/upd96050/upd96050.hpp:61–80` and
`bsnes/processor/upd96050/upd96050.hpp:59–78`).
NEC's data sheet documents parallel handshaking. The sources do not settle
the cartridge strobe sampling edge or simultaneous host/DSP RAM writes.

## How it could be settled

Drive a controlled partial word and switch DRC before the second
byte. Read SR, change direction, switch back and record the next lane.
Phase-sweep S-CPU strobes across a known DSP-side update, including SETA
reads and writes to the same word and DMA reads from a fixed DR address.

## Current implementation choice

Retain the DRS phase and expose the raw high SR byte as in Mesen2.
Complete all DSP instructions due at the host strobe before its byte
effect. Apply ordinary S-CPU DMA bus timing with no RQM-dependent wait.
