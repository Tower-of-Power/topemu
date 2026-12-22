---
system: mcd
component: "PCM / CD-DA analogue path"
question: "What are PCM versus CD-DA gain, filter and clipping on each board?"
impact: medium
impact_note: "the DAC width does not set the jack level"
---
# U-0232 — PCM versus CD-DA gain and reconstruction per board

- System: `mcd`
- Component: PCM / CD-DA analogue path
- Impact: **medium** — VISION needs a per-board mix; the 16-bit DAC interface does not set the jack levels
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

For each Mega CD board and revision, what are the PCM and CD-DA gains, the reconstruction filters, the relative phase, and the combined clipping level at each output jack?

## Why it matters

Model 1 and Model 2 use different PCM codecs from the CD-DA codec. Later boards are identified and still uncalibrated. Host FM/PSG mix ratios are [U-0007](U-0007-md-analog-audio-per-board.md). CD-DA fader, de-emphasis and mute behaviour are the CD-drive spec's N3 (prior discussion). This entry is the PCM-side level and filter.

## What the references say

- **Mega CD maintenance and service manuals** — name the codec parts and a line-out mix on the boards the PCM spec lists (`official` for the parts that those manuals print). They do not publish a gain table (`unknown`).
- **jgenesis, MAME, GPGX** — expose a 7.97 kHz option, a 0.50 speaker route, and a percentage scale (`single-source` each). Those are emulator settings.
- **MDFourier** — has published captures. They are not a per-revision PCM-versus-CD-DA isolation table (`unknown` for the missing rows).

## How it could be settled

Record line-out and headphone, board and revision written down, with PCM-only, CD-DA-only and summed sweeps at a known digital amplitude. Note the fader, the mixer cable and the load. Compare against the 240p Test Suite sweeps after the same normalization.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
