---
system: wswan
component: "Sound"
question: "What are the four levels of the speaker main volume in port 0x9E?"
impact: low
impact_note: "loudness of the built-in speaker path on colour consoles"
filed_from: "[top-wswan](../../crates/top-wswan/src/sound.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4365 — Speaker main volume levels

**Question** — What are the four levels of the speaker main volume in port 0x9E?

**Why it matters** — The speaker output level of a colour console depends on it.

**What the references say** — The WSdev wiki ("Sound", https://ws.nesdev.org/wiki/Sound, single-source) says the two bits set the built-in speaker volume, do not affect the headphones, and that the levels are not verified (it guesses 0, 25, 50, 100 percent or 0, 33, 67, 100 percent).

**How it could be settled** — Record the speaker of a colour console at the four settings with a constant tone.

**Current implementation choice** — The register is stored; no scaling is applied yet. The speaker path arrives with ticket SND1 and takes the reference emulator's levels as contract.
