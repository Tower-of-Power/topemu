---
system: md / pbc
component: "Compatibility-mode byte routing"
question: "Which physical block decodes the I/O address and steers each data lane on discrete and integrated hosts? The distinction matters for partially driven reads."
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0502 — Compatibility-mode byte routing

## Question and impact

Which physical block decodes the I/O address and steers each data lane on discrete and integrated hosts? The distinction matters for partially driven reads.

## What the references say

The [PAL service manual, block diagram p. 5](https://manuals.plus/m/53e9753d6be5836a97a326a31bcf39a125b080f93d82059cff7b7685ee65cb69.pdf#page=5) connects the buses, arbiter, VDP and I/O chip (official). [MacDonald §3](https://www.smspower.org/uploads/Development/smstech-20021112.txt) gives the external byte port map (single-source). Neither identifies the internal lane path for each port.

## How it could be settled

Trace /IORQ, /RD, /WR, chip selects and data pins for isolated control, data, PSG and pad operations on a discrete MD1, then compare an integrated MD2.

## Current implementation choice

Decode in the host arbiter/system ASIC model and deliver one byte per strobe. Keep the two-byte control latch in the VDP.
