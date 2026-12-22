---
system: md
component: "topsound YM strobes"
question: "What YM write gaps are reliable when issued by the Z80?"
impact: high
impact_note: "sets the compiler's write schedule"
filed_from: "[M14 music editor](../adr/0018-music-editor.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0921 — YM write spacing as seen from the MD Z80

- System — `md`
- Impact — high — sets the compiler's write schedule
- Source keys and contract — [ADR-0018](../adr/0018-music-editor.md) and M14

## Question

What address-to-data, data-to-next-address and repeated-data gaps in MCLK
produce reliable writes from the Z80, across chip phases and when FM
traffic interleaves with DAC service?

## Why it matters

The compiler needs to place separate address and data strobes on a
driver schedule that the editor and ROM can both reproduce.

## What the references say

[U-0009](U-0009-md-fm-psg-register-timing-truth.md) tracks wider
FM/PSG register timing. The [YM2612 header in crates/top-opn2/src/lib.rs](../../crates/top-opn2/src/lib.rs)
documents the address and data latches, rotating register writes and
BUSY with claim-specific confidence. A Z80 driver spacing envelope is
still unknown.

## How it could be settled

In M14-2, sweep gaps and starting phases with authored tone and DAC
fixtures. Compare effect-time strobes and resulting chip state after
repeated data and address re-selection. Record supported schedule
constants for the emulated profile and qualify them separately on named
boards.

## Current implementation choice

M14-2 [effect-time schedule](../specs/music/engine.md#time-and-events),
**emulated profile; hardware unqualified**. Keep at least 405 MCLK from
FM address to data, 1,410 from data to next address, and 4,725 between
repeated DAC data. The interleaved path gives 1,440 from DAC to FM
selection, 1,500 from FM data to $2A re-selection and 1,380 from that
selection to the next sample. The harness verifies ordered strobes and
payloads. Shorter gaps, internal register deposition across all phases
and board behaviour remain open.
