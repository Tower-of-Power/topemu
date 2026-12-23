---
system: wswan
component: "Sound"
question: "How is the 16-bit Hyper Voice sample scaled and added to the four channels in the headphone output, and what is the shift stage in the mixer drawing?"
impact: medium
impact_note: "balance between sampled voice and the wave channels on headphones"
filed_from: "[top-wswan](../../crates/top-wswan/src/sound.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4369 — Hyper Voice scaling in the headphone mix

**Question** — How is the 16-bit Hyper Voice sample scaled and added to the four channels in the headphone output, and what is the shift stage in the mixer drawing?

**Why it matters** — The relative loudness of sampled sound and music on the headphone output depends on it.

**What the references say** — The WSdev wiki ("Hyper Voice", https://ws.nesdev.org/wiki/Hyper_Voice, single-source) documents the control word and the widening of the 8-bit sample but not the mix. The "Sound" page (https://ws.nesdev.org/wiki/Sound) draws a shift-left-by-five block in the headphone path without text, says no adder clamps, and shows a left input port 0x68 that the port table omits.

**How it could be settled** — Record the headphone output with one wave channel at full volume and a known Hyper Voice sample.

**Current implementation choice** — `HyperVoiceControl::extend` produces the 16-bit sample. The mix arrives with ticket SND3 and takes the reference emulator as contract.
