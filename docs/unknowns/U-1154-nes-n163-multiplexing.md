---
system: nes
component: "Namco 163 audio"
question: "When do writes to the channel-count field or audio enable start a new round, and what does the pin drive during mute and re-enable?"
impact: medium
impact_note: "Stale slots and reset phase change the switching spectrum and transients, including audible high-channel-count whine."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1154 — N163 DAC handoff at mute and live channel-count writes

- System — `nes`
- Impact — medium
- Source keys and contract — S-NES-EXP #740, M-NES epic #353. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` and ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` where cited.

## Question

When do writes to the channel-count field or audio enable start a new round, and what does the pin drive during mute and re-enable?

## Why it matters

Stale slots and reset phase change the switching spectrum and transients, including audible high-channel-count whine.

## What the references say

[NESdev N163 audio](https://www.nesdev.org/wiki/Namco_163_audio) documents one 15-M2 output slot per active channel. Both Mesen2 and ares average their cached channel results (`Core/NES/Mappers/Audio/Namco163Audio.h:79-138` and `ares/fc/cartridge/board/namco-163.cpp:33-73`).

## How it could be settled

Capture the audio pin and M2 while changing count and enable on each phase of a round, with distinct per-channel DAC codes.

## Current implementation choice

Keep 15-M2 slot hold, descending slot order and the actual multiplexed stream. Follow the reference mute freeze and emit zero for the muted interval.
