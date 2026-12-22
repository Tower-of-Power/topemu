---
system: sms
component: "YM2413 envelope"
question: "Does a percussive modulator keep decaying on key-off? The sustained freeze is measured."
impact: medium
impact_note: "the tail of percussive FM notes"
filed_from: "YM2413 spec (S-SMS-FM, prior discussion) on 2026-12-07"
---
# U-0485 — YM2413 percussive-modulator key-off

- System: `sms`
- Component: YM2413 envelope, modulator key-off
- Impact: **medium** — the tail of percussive FM notes
- Source keys: see *What the references say*.

## Question

When a melody modulator with EG type 0 (percussive) keys off, does the level freeze, or does it keep decaying at the release rate it already had?

## Why it matters

The sustained case is closed. andete measured a sustained modulator holding its modulation depth across key-off, and the die schedule freezes that modulator. The same notes say a percussive modulator keeps decaying at the pre-key-off release rate, rather than freezing and rather than adopting the carrier's key-off rate. The die schedule freezes the percussive modulator too. A frozen tail and a thinning tail are easy to hear on a slow release.

## What the references say

- **YM2413 Application Manual §III-3** — `official` for the carrier-shaped envelope and for "when SUS is 1, the RR with key off will be 5". It does not exempt the modulator.
- **andete, `results/20151231/envelope.txt`** — `hw-measured`. EG type 1: after key-off the carrier releases and the modulation depth stays at the sustain value, including long after the carrier has fallen. EG type 0: the modulator keeps decaying at the rate of the phase it was already in (he calls it the first release), and does not switch to the key-off release the carrier takes. https://github.com/andete/ym2413/blob/master/results/20151231/envelope.txt
- **`ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:788-816`** — `single-source`. On key-off, a modulator that is not high-hat or tom has its rate forced to 0, sustained and percussive alike.

## How it could be settled

Program a user instrument with EG type 0, a slow carrier release and a faster modulator release. Key off and record the sidebands. Continuing sidebands that thin at the modulator's release rate confirm andete. Sidebands that hold until the carrier is gone confirm the freeze.

## Current implementation choice

none yet (no SMS FM code). The spec follows the die schedule and freezes both. A golden compares those pin rows with the trace. The percussive disagreement is not a replacement value. The sustained row agrees with the capture and is not an exception.
