---
system: 32x
component: "SH-2 SCI"
question: "Can an externally clocked RXI wake a sleeping CPU on the frame-completion clock?"
impact: low
impact_note: "one clock of interrupt-entry timing"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0331 — SH7604 sleep wake on an external synchronous SCI clock

## Question

Can a sleeping SH7604 accept RXI on the CPU clock that completes an externally
clocked SCI frame, or is the first acceptance opportunity one clock later?

## Why it matters

The choice moves interrupt entry and its first bus request by one SH-2 clock.
The 32X pair diagnostic exercises the SCI link. Retail pin routing is tracked
separately in [U-0057](U-0057-x32-sci-master-slave-link.md).

## What the references say

- Hitachi SH7604 Hardware Manual ADE-602-085C rev. 4.0, H §13.3.4 and
  fig. 13.19, pp. 375–377 (official): synchronous reception sets RDRF on
  completion and can request RXI. The diagram does not show the CPU clock or
  the CPU's interrupt sample.
- H §14.3.1–2, p. 389 (official): peripherals continue in sleep and an enabled
  interrupt above the SR mask cancels it. This gives no RXI-to-wake latency.
- The [SH7604 spec](../../crates/top-sh7604/src/lib.rs) describes the SCI clock and interrupt
  sources without pinning a sample edge. No clock-resolved hardware capture
  was found in the cited material.

## How it could be settled

Drive RXD and the final synchronous SCK edge from a CKIO-locked source on a
fixture with accessible SCI pins. Use an uncached vector and stack, keep the
external bus idle, and capture CKIO, SCK, and the first exception bus select.
Sweep SCK phase across the CPU clock and compare the latency with a calibrated
interrupt-entry trace. Repeat with an internally clocked receiver and a
running receiver to distinguish input synchronization from sleep wake latency.

## Current implementation choice

U-0331/1 is the hypothesis that the external bit can wake the CPU on the
same modeled SH-2 edge. The pair already services SCI before CPU phases at
that edge. The diagnostic expects RXI acceptance at reference tick 13,167.
Deferring the wake by one SH-2 clock would move it to 13,174. This is a timing
default without a registered hack.

A running receiver falls under the same default. Its SCI request carries no
timestamp, so the ID sample taken one S clock before the SCK accepts it: with
the eighth SCK at reference tick 13,027 the pair records acceptance at 13,020
(`cached_receiver_takes_rxi_on_the_peer_clock_edge`). The chip delays only
FRT requests by the two states of H table 5.8. Whether that rule also covers
SCI is a question for the spec side.
