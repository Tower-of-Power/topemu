---
system: gba
component: "AGB-015 local wireless link"
question: "How do serial ready edges, clock reversal and the radio frame phase interact on two Wireless Adapters?"
impact: medium
impact_note: "discovery deadlines, retries and games waiting for serial IRQs"
filed_from: "[RFU specification](../../crates/top-gba/src/sio/rfu.rs) (#641)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3403 — Wireless link timing

## Question

Which radio opportunity follows a command, when does the received packet
become readable, and exactly when does each adapter change SI and drive SC?
What are the retry and disconnect thresholds when a peer stops replying?

## Why it matters

Software may poll the pins or arm a serial IRQ on the boundary of a radio
exchange. With a missed acknowledgement a game can time out or lose a packet.

## What the references say

The [serial observations](https://github.com/afska/gba-link-connection/blob/e4095caec70e778c351542a48bc35c7d2d2f3a50/docs/wireless_adapter.md#waiting)
describe the handoff and a delay between inverted words. The
[RF captures](https://github.com/davidgfnet/gba-rfu-docs/blob/7b06f8c4b2d69a54e26e256aec5eb49f87428e93/docs/RF_LAYER.md#timing-retransmission-and-collision-avoidance)
give approximate frames and slot offsets. Both are single-source. They do
not establish an exact common timebase across both serial ports and the air.

## How it could be settled

Capture both connectors and RF packet timestamps together. Vary the send
phase over four frames, length, setup parameters and signal strength. Record
ready edges, first and last clocks, poll results and IRQs including after
one console resets. Repeat with host and client swapped.

## Current implementation choice

Use the GBA reference grid, a fixed 60 Hz device frame with six opportunities,
a beacon every fourth frame and a slot-zero response after 334 microseconds.
Publish both receive buffers and events together at the slot-zero response.
Use a fast reverse clock and settle ready lines on pin writes. Freeze a
stopped console's reverse clock until its oscillator resumes. Model an
isolated pair with deterministic IDs and no interference. Out-of-range
loss, signal decay, RF retries and sub-bit ready delays remain unmeasured.
