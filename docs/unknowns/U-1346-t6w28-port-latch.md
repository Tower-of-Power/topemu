---
system: ngp
component: "T6W28 port latch"
question: "How do selection and data-only writes behave across PSG ports?"
impact: medium
impact_note: pitch and panning
---
# U-1346 — T6W28 port decode and shared latch

- System: `ngp`
- Component: T6W28
- Impact: **medium**

## Question

Does a latch byte from one port select the target of a data byte sent through the other port? Do unused slots change the selection, and do data-only writes reach the attenuation or noise-control fields?

## Why it matters

Alternating writes can change pitch, panning or noise differently depending on which port owns the selection.

## What the references say

See [T6W28 notes 1–2 and references](../../crates/top-psg/src/t6w28.rs#behaviour-and-quirks). ares shares a latch and limits data-only writes to period fields (`single-source (ares)`). Mednafen and MAME keep a latch per port and accept data-only attenuation and noise-control writes. RACE keeps separate latches and only uses data-only writes for periods. The inspected SNK and Toshiba documents give no decoder details.

## How it could be settled

Run the spec's two-port trace in a synthetic cartridge on NGP and NGPC. Compare stereo captures of the tone and noise period after each alternating-port sequence. Use long dwell intervals and isolated attenuation settings so a change of period, gain or noise seed has a distinct signature.

## Current implementation choice

The spec adopts the ares shared latch and receiving-port decode for the later sound cut. This entry tracks hardware confirmation.
