---
system: mcd
component: "RF5C164 PCM"
question: "What shift and limiter rails does the PCM mix use, and how does the 0/127/253 scale sit next to the sign bit?"
impact: medium
impact_note: "quiet products and full-scale sums"
---
# U-0231 — PCM mix shift, limiter rails and the sign figure

- System: `mcd`
- Component: RF5C164 PCM
- Impact: **medium** — quiet partial products and full-scale sums change if the shift or the rails are wrong
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What shift sits between the ENV/PAN product and the accumulator, which codes appear on the limiter rails, and how should the appendix figure's 0 / 127 / 253 scale be read next to the sign bit?

## Why it matters

The comparison cores split. A magnitude truncate of ENV=31, PAN=1, sample `$01` is 0. An arithmetic shift of the signed product is −1. The manual's limiter prose names `$FFFF` and `$0000`, which is not the wording of a signed clamp to −32768…32767. Address width and the sibling DAC width remain [U-0022](U-0022-mcd-rf5c164-vs-rf5c68a-internals.md).

## What the references say

- **RF5C164 appendix DCA figure** — multiplies the wave byte by ENV, then by the PAN nibble, then adds or subtracts, then limits. The drawn channel product is wider than the 16-bit sum. No shift count is printed. The endpoint prose gives `$FFFF` and `$0000` (`official` for that datapath and those labels).
- **Same figure** — `$FF` is the loop marker. A sign bit and a 7-bit magnitude are drawn, and a scale reads 0, 127, 253. The page does not say that a set sign bit is positive (`official` for the marker; the scale versus the sign bit is `unknown`).
- **GPGX, ares and BlastEm** — shift a signed product right by 5 and clamp the sum to signed 16-bit (`single-source` each; the shift count agrees).
- **jgenesis, MAME, MiSTer and PicoDrive** — shift the magnitude product by 5, then apply the sign (`consensus` among those four for the magnitude path). MAME's RF5C164 device keeps 16-bit width; its RF5C68 path is 10-bit.
- **Sign polarity** — GPGX, ares, BlastEm, jgenesis, MiSTer and MAME treat bit 7 set as positive. PicoDrive negates when bit 7 is set (`consensus` for the six, `single-source` for the inversion).

## How it could be settled

Capture the DAC serial stream, with LRCLK, for `$01` and `$81` at ENV=31 and PAN=`$01`, then for eight-channel sums past both rails. Compare the bits with `$FFFF`/`$0000` and with signed 16-bit saturation. One known-amplitude tone also feeds [U-0232](U-0232-mcd-pcm-board-gain.md).

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
