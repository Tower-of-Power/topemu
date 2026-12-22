---
system: md
component: "Headphone, AV and speaker output calibration"
question: "What gain, response and clipping headroom does each board output have under specified loads?"
impact: medium
impact_note: "capture matched loaded AV, headphone and speaker outputs"
---
# U-0134 — Headphone, AV and speaker output calibration

- System: `md`
- Component: Headphone, AV and speaker output calibration
- Impact: **medium**

## Question

What gain, response and clipping headroom does each board output have under specified loads?

## Why it matters

A common filter with an output gain cannot reproduce all connector differences, and relative spectra do not define absolute headroom.

## What the references say

- [Sega PAL-G maintenance manual](https://gamesx.com/files/Mega_Drive_Maintenance_Manual_-_PAL-G%2C_August%2C_1992%2C_Rev._A.pdf), audio check and board schematics, identifies a stereo headphone path with volume control (`official`).
- [MDFourier §5.2, §5.7 and §5.10](https://junkerhq.net/MDFourier/files/mdfourier.pdf) compares headphone versus AV on VA3 and Nomad and headphone versus line on CDX (`hw-measured` for those configurations). The comparisons do not supply a full matrix of gains, output loads and clipping limits.

## How it could be settled

Extend [U-0007](U-0007-md-analog-audio-per-board.md) with matched, absolute-level captures from every available connector on each board. Record load impedance and slider position, and measure level sweeps, mono/stereo routing, frequency response and clipping. Include the Nomad speaker at a documented measurement position.

## Current implementation choice

The spec exposes output-specific routing and transfer parameters. No code change or hack. See [PSG spec](../../crates/top-audio/src/lib.rs) and R42 review.
