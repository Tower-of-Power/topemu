---
system: sms
component: "YM2413 test register"
question: "What format and timing does the documented D0/D1 test output use, and which `$0F` masks are confirmed on a YM2413?"
impact: low
impact_note: diagnostic, no known title programs it
filed_from: "YM2413 spec (S-SMS-FM, prior discussion) on 2026-12-07"
---
# U-0481 — YM2413 test readout, and confirmation of the test masks

- System: `sms`
- Component: YM2413 `$0F` and the bus-inhibited read
- Impact: **low** — diagnostic only; no known SMS title programs `$0F`
- Source keys: see *What the references say*.

## Question

With `CS` = 0, `WE` = 1 and `A0` = 0, what serial waveform appears on D0 and D1 of a YM2413, at what timing? Do the four bit-level outcomes in the spec match that package?

## Why it matters

The datasheet pin table says the combination drives test data. The format was not captured. Games that leave `$0F` at 0 never take the path. An implementation that honours the bits will diverge from one that ignores them as soon as a test ROM sets them.

## What the references say

- [Yamaha YM2413 datasheet, pin functions, p. 3](https://bitsavers.trailing-edge.com/components/yamaha/YM2413_198604.pdf#page=3) — `official` for the pin-table sentence that the bus-inhibited combination drives D0 and D1. Serial format is not in that citation.
- **YM2413 Application Manual** — `official`. Register `$0F` exists and normal software writes 0. The mode table calls the same pin combination "bus inhibited".
- **Grauw, openMSX issue 581, comment 568574905** — `single-source`. Groups the four bits as an envelope override, LFO suppression, a phase restart, and a changed envelope clock. https://github.com/openMSX/openMSX/issues/581#issuecomment-568574905
- **`ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:286-287,478-479,594-596,634-637,1005-1058`** — `single-source` on a YM2413. Bit 0 forces the post-clamp envelope output to 0 (full amplitude, not a mute). Bit 1 forces the LFSR input to 1 and, each step, clears the vibrato position, the vibrato sample counter and AM direction, and clears bit 8 of the AM word while keeping bits 7–0. Bit 2 selects a zero phase base before the increment. Bit 3 replaces envelope-timer bit 16 with D2 of the bus byte, forces a vibrato step every sample, and forces an AM update on steps 0–8 of every sample.
- **siliconpr0n and the Nuke.YKT pastebin** — not re-read (HTTP 403, pastebin not fetched). Not a measurement.

## How it could be settled

On a YM2413, set each `$0F` bit alone and record phase, envelope and the AM/vibrato period. Then hold `CS` low, `WE` high, `A0` low, and sample D0 and D1 against φM.

## Current implementation choice

none yet (no SMS FM code). The spec follows the four die-schedule outcomes and tags a test of them `single-source`. The serial pins are not part of the golden.
