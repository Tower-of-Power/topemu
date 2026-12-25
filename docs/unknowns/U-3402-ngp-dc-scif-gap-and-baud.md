---
system: ngp / dc
component: "NGP-to-Dreamcast inter-byte gap timeout and retail SCIF configuration"
question: "What inter-byte gap makes Pocket link software abort a Dreamcast upload record, and what SCBRR2/clock-select and flow-control settings (and baud-drift margin) do retail Dreamcast link titles use?"
impact: medium
impact_note: "bounds slice granularity and byte-vs-bit UART fidelity for a future NGP-to-Dreamcast bench cable (#1199)"
filed_from: "[cross-system-link research](../research/cross-system-link.md) (issue #1199)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3402 — NGP-to-Dreamcast inter-byte gap timeout and retail SCIF configuration

## Question

Two timing and configuration facts needed to validate a cross-system `NEOP-22020` bench cable are not settled:

1. **Handheld inter-byte gap timeout:** during a Dreamcast upload, what maximum idle gap between consecutive bytes inside a `0xFF`-delimited record does Pocket software tolerate before aborting the receive?
2. **Retail Dreamcast SCIF setup and drift margin:** which exact `SCBRR2` divider, `SCSMR2` clock-select bits (`n`), and `SCFCR2.MCE` (CTS2/RTS2) mode do retail Dreamcast link menus program, and what total baud-rate / phase error does the TMP95C061 SIO0 receiver accept without framing errors?

Neighbouring electrical, pinout, sense-level (`$B1.2`), clock-gear baud scaling, monochrome compatibility, and remaining-pair payload questions live in [U-1320](U-1320-ngp-inputs.md).

## Why it matters

TopEmu's SH7750 SCIF model ([`crates/top-sh7750/src/scif.rs`](../../crates/top-sh7750/src/scif.rs)) delivers whole bytes at stop-bit boundaries, and a bench cable delivers them across unequal grids on fixed slice boundaries. Knowing the real abort threshold tells us whether a given slice period or byte-level scheduling latency can break retail handheld-to-console exchanges, and confirming `SCBRR2` verifies the calculated `+0.22%` baud mismatch (at `49.875 MHz`, `n = 0`, `SCBRR2 = 80`).

## What the references say

- **SNK *Serial Communication Reference Manual*, rel 1.0 (1998-12-09)** specifies 19,200 bit/s, 8N1, CTS/RTS flow control, and a 64-byte BIOS ring buffer (`official`, cited in [ngp-dreamcast-link.md](../research/ngp-dreamcast-link.md)). It does not specify the abort timeout for a Dreamcast upload record.
- **Renesas SH7750 Hardware Manual, ch. 16** gives the asynchronous bit-time formula `32 · 4^n · (N + 1)` module clocks (`official`, reflected in [`crates/top-sh7750/src/scif.rs`](../../crates/top-sh7750/src/scif.rs)). At TopEmu's `DcTimebase::MODULE_CLOCK = 49.875 MHz` ([ADR-0060](../adr/0060-dreamcast-family.md)), `n = 0` and `SCBRR2 = 80` yields `19,241.90 bit/s` (`+0.22%` vs 19,200 bit/s; `+0.47%` at 50.000 MHz). Which divider retail discs actually write was not confirmed here.
- **2026 community capture log** ([ngp-dreamcast-link.md](../research/ngp-dreamcast-link.md) [P1], `single-source`) reports a ~270 ms total upload for one captured pair and observes that pausing inside a record could make the Pocket reader abandon the transfer, motivating frame coalescing in that author's bridge. No exact millisecond or bit-time threshold was measured.
- Related electrical, pinout, gear, and CTS/RTS questions remain in [U-1320](U-1320-ngp-inputs.md).

## How it could be settled

1. Drive a real Pocket running its link menu from a serial test jig transmitting valid `0xFF`-delimited records with a controllable inter-byte delay and sweep the delay until the handheld aborts.
2. Sweep the jig's baud rate above and below 19,200 bit/s to measure the TMP95C061 SIO0 receiver's framing-error margin across clock gears.
3. Capture or inspect `SCSMR2`, `SCBRR2`, `SCSCR2`, and `SCFCR2` writes across retail Dreamcast link menus (recording hardware register traces, without copying vendor code).

## Current implementation choice

None. Dreamcast work is currently paused by the owner, `top-dc` / `top-machine-dc` do not wire `Scif` to a board connector yet (`BRD-09`), and NGP SIO0 ([`crates/top-core/src/ngp/mcu/serial.rs`](../../crates/top-core/src/ngp/mcu/serial.rs)) is disconnected TX-only (#1194).
