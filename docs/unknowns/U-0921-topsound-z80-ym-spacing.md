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
FM/PSG register timing. The [YM2612 spec](../specs/md/ym2612.md)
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

The [engine spec](../specs/music/engine.md) leaves all three spacings
pending M14-2 measurement.
