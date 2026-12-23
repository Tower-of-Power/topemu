---
system: jag
component: "CD unit boot ROM player"
question: "Where do the CD player and the Virtual Light Machine in the CD boot ROM keep their state, such as the current track and effect?"
impact: low
impact_note: "debugger view only"
filed_from: "[CD BIOS calls](../../crates/top-core/src/jag/cd_bios.rs) (issue #770)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3764 — VLM and audio player state in the CD unit

- **Question** — Where do the CD player and the Virtual Light Machine in the CD boot ROM keep their state, such as the current track and effect?
- **Why it matters** — Issue #770 asks for the state of the VLM and of the audio player in the debugger.
- **What the references say** — Neither the manual nor the published developer files describe an interface or a memory layout. The boot notes only say that the developer CD emulator does not support the VLM.
- **How it could be settled** — Find a published Atari or VLM author document. Study of the ROM itself would need its own research task and would give addresses that apply to one ROM hash only.
- **Current implementation choice** — None. The existing CD, Jerry and DSP views show the hardware that both programs drive.
