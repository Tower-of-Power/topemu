---
system: marty
component: "CD"
question: "Does the console take the pre-emphasis out of CD audio, and with which curve?"
impact: low
impact_note: "a disc with a track that has the pre-emphasis bit"
filed_from: "[#3903](https://github.com/Tower-of-Power/topemu/issues/3903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4752 — De-emphasis of CD audio

**Question** — Does the console filter an audio track with the pre-emphasis bit, how close is its filter to the 50/15 µs curve, and does it take the bit from the subcode of each frame or from the table of contents?

**Why it matters** — Without the filter such a track sounds too bright. With the wrong source of the bit, a disc whose subcode and table of contents disagree sounds wrong.

**What the references say** — Only Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`, `src/cdrom/cdrom_audio.cpp:150-206`) has the filter. It takes the bit from the track and cites no measurement of a console. The public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`, `disc3-sound-cd/t36_pregap.c`) play two equal tracks, one of them with the bit, for a recording; we found no published result.

**How it could be settled** — That test, recorded from the line output of a console. Then a disc whose subcode has the bit and whose table of contents does not.

**Current implementation choice** — A filter of first order with an error of at most 0.08 dB up to 20 kHz, for each track whose control bits have pre-emphasis. See `crates/top-marty/src/cd/deemphasis.rs`.
