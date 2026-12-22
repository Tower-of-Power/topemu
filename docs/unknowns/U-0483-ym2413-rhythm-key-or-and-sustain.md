---
system: sms
component: "YM2413 rhythm keys"
question: "What do the `$26`–`$28` sustain bits do to a rhythm voice, and what is audible if rhythm mode switches mid-note? The key OR is specified."
impact: medium
impact_note: rhythm parts that also write the channel keys
filed_from: "YM2413 spec (S-SMS-FM, prior discussion) on 2026-12-07"
---
# U-0483 — YM2413 rhythm sustain and mid-note mode changes

- System: `sms`
- Component: YM2413 rhythm key and sustain
- Impact: **medium** — rhythm parts that also write `$26`–`$28`, and a mode switch while a note is releasing
- Source keys: see *What the references say*.

## Question

What do the sustain bits of `$26`, `$27` and `$28` do to bass drum, snare, tom, top cymbal and high-hat? What is audible if rhythm mode is switched on or off while a note on channels 7–9 is still releasing?

## Why it matters

The key OR and the one-step rhythm-enable delay are specified. The manual's "key bits must stay 0" is a software rule. Games and rips do not all obey it. Sustain-in-rhythm and a mode switch mid-note are the remainder. Do not invent a click or a mute for them beyond the OR, the delay, and the ordinary release rules.

## What the references say

- **YM2413 Application Manual, rhythm paragraph** — `official`. `$0E` D4–D0 are the percussion key bits. "Key-ON bits `$26`, `$27`, `$28` must always be cleared to 0." Sustain is specified for melody release (the rate becomes 5 when the sustain bit is set). The manual does not say how that bit combines with a rhythm voice.
- [andete’s rhythm notes](https://github.com/andete/ym2413/blob/master/results/rhythm/rhythm.md) — `single-source` for the unfinished key-OR observation. He recorded that the `$0E` key bits OR with the channel key bits and left the experiment as a TODO. He also left open the result of switching rhythm on or off while notes are sounding.
- **`ref: Nuked-OPLL@1269cf5a783b65583b50fa2464d08be75830aaa0:opll.c:394-418,761-816,1068-1076`** — `single-source`. Bass drum ORs `$0E` D4 into both bass-drum operators. Snare, tom, top cymbal and high-hat each OR the matching bit. The newest enable bit selects the rhythm phase base. Patch and key follow the `rhythm-record walker` (`crates/top-ym2413/src/lib.rs`). Enabling on step 12 leaves a parked walker parked until the next enabled step 11. Disabling during a walk lets it finish. Pin gates read the one-step-older bit. The sustain flag feeds the `rate selector` (`crates/top-ym2413/src/envelope.rs`). That path was not separated out for rhythm in the notes that were read.

## How it could be settled

On a YM2413, with rhythm on, hold the `$0E` keys clear and toggle the `$26`–`$28` sustain bits one at a time. Then key a melody note on channel 7 and set rhythm mode while it is audible, and the reverse.

## Current implementation choice

none yet (no SMS FM code). The provisional choice follows the walker, enable ages and rate priorities above. Sustain-in-rhythm and a mid-note mode switch stay open.
