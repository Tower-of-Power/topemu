---
system: wswan
component: "Sound"
question: "How is the 16-bit Hyper Voice sample scaled and added to the four channels in the headphone output, and what is the shift stage in the mixer drawing?"
impact: resolved
impact_note: "answered by the reference emulator; balance between sampled voice and the wave channels"
filed_from: "[top-wswan](../../crates/top-wswan/src/sound.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4369 — Hyper Voice scaling in the headphone mix

**Question** — How is the 16-bit Hyper Voice sample scaled and added to the four channels in the headphone output, and what is the shift stage in the mixer drawing?

**Why it matters** — The relative loudness of sampled sound and music on the headphone output depends on it.

**What the references say** — The WSdev wiki ("Hyper Voice", https://ws.nesdev.org/wiki/Hyper_Voice, single-source) documents the control word and the widening of the 8-bit sample but not the mix. The "Sound" page (https://ws.nesdev.org/wiki/Sound) draws a shift-left-by-five block in the headphone path without text, says no adder clamps, and shows a left input port 0x68 that the port table omits.

**What the reference emulator does** — `single-source (Mesen2)`. Headphones: the sum of the four channels of each side is shifted left by five, the voice output of that side is added at its own 16-bit scale, and the result is clamped to 16 bits. That is the shift stage of the drawing. Speaker: both sides are added, shifted right by the speaker volume, cut to eight bits and shifted left by seven; the voice is not part of it `ref: Mesen2@b9fa69dd:Core/WS/APU/WsApu.cpp:113-158`. The clamp differs from the page, which says that no adder clamps.

**How it could be settled** — Record the headphone output with one wave channel at full volume and a known Hyper Voice sample.

**Current implementation choice** — `HyperVoiceControl::extend` produces the 16-bit sample. The mix arrives with ticket SND3 and takes the reference as contract.
