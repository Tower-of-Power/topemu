---
system: cd32
component: "Paula audio channels"
question: "At which clock does a Paula channel take a new volume, sample its interrupt request and pass a restart to Alice?"
impact: low
impact_note: "clicks in fast modulation; loss of a word when software reloads a channel by timed waits"
filed_from: "[Paula audio channel](../../crates/top-paula/src/audio.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4990 — Small points of the audio timing

- **Question** — Five points of the channel state machine: whether a new volume takes effect at each period or only at each word; at which clock before the end of the low byte the interrupt request is sampled; whether a word that arrives counts at once or a clock later; whether the pointer returns to the start when the restart is requested or after the word of that request; and whether a period too short for DMA can request the restart twice.
- **Why it matters** — Players that switch DMA off and on by timed waits depend on the clock at which a channel goes idle. Fast volume changes make a buzz whose level depends on the first point.
- **What the references say** — The state diagram of the Hardware Reference Manual names the actions but not their clocks (official). vAmiga, at the revision of the [reference note](../research/cd32/references.md), loads the volume at each word and resets the pointer when the restart is requested. WinUAE loads the volume at each period, samples the interrupt one clock before the end, counts a word one clock after it arrives and resets the pointer after the word. It requests the restart with each request made while one word is left, so two are possible; vAmiga requests it once, when the last word arrives.
- **How it could be settled** — The pictures of the audio timing tests of vAmigaTS settle the interrupt points for the chip of the computers. The volume needs a recording of the output.
- **Current implementation choice** — `AudioChannel` takes the volume at each word, samples the request at the end of the low byte and counts a word when it arrives. The restart goes with the request, and Alice applies it after that word. A second request with one word left carries a second restart, as in WinUAE.
