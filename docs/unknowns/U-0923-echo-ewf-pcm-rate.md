---
system: md
component: "Echo EWF"
question: "Which PCM rate applies to the targeted release?"
impact: medium
impact_note: determines exported sample pitch and duration
filed_from: "[M14 music editor](../adr/0018-music-editor.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0923 — Echo EWF PCM playback rate

- System — `md`
- Impact — medium — determines exported sample pitch and duration
- Source keys and contract — [ADR-0018](../adr/0018-music-editor.md) and M14

## Question

Which playback rate applies to the Echo release targeted by the
M14-15 data exporter?

## Why it matters

An incorrect rate changes the pitch and duration of exported PCM.

## What the references say

- The [upstream EWF format specification](https://raw.githubusercontent.com/sikthehedgehog/Echo/master/doc/ewf.txt)
  gives **10,250 Hz** (single-source).
- The [MegaDrive Wiki Echo page](https://md.railgun.works/index.php?title=Echo)
  gives **10,650 Hz** (single-source).

## How it could be settled

In M14-15, identify an authorized release and measure playback duration
or strobe cadence with an authored synthetic sample and a named clock
profile. Record the release, timing and result. Public documentation that
states the rate for that release, the driver's source read as evidence, or a
measured playback would each settle it.

## Current implementation choice

No export resampling rate selected pending M14-15 qualification. Echo
export is data-only.
