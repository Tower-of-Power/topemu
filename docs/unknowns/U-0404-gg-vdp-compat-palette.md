---
system: gg
component: "Compatibility palette"
question: "Which LCD-channel values do the four SMS component codes select, and which palette contents survive a switch of cartridge mode or legacy display mode?"
impact: medium
impact_note: legacy colours
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0404 — GG compatibility colour mapping

**Question.** Which LCD-channel values do the four SMS component codes select, and which palette contents survive a switch of cartridge mode or legacy display mode?

**Why it matters.** Dark/bright steps and legacy-mode colours differ even if tile and sprite indices match.

**What the references say.** MacDonald §§5, 14 identifies one-byte SMS writes, no automatic GG legacy palette, and retained colours on a switch (single-source). The TMS colour tests support programmable GG colours. ares duplicates two-bit codes and synthesizes a fixed legacy palette. MAME shifts the codes up two bits and uses CRAM (single-source each). Neither cited model includes a hardware trace. [MacDonald](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20Master%20System%20VDP%20documentation.txt), [Palette](https://www.smspower.org/Development/Palette), [GG colour tests](https://www.smspower.org/forums/8224-TMS9918ColorsForSMSVDP).

**Implementation evidence.** [`ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/dac.cpp:29-56`](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/dac.cpp#L29-L56), [`ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1852-1895`](https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1852-L1895).

**How to settle it.** Capture native 0–15 ramps and SMS 0–3 ramps at the same LCD digital pins. Write different colours to both banks, switch display and cartridge modes under controlled reset, and distinguish decoded panel values from optical brightness. Repeat on twin and single ASICs.

**Current implementation choice.** For GG use programmable legacy entries $10–$1F in both cartridge modes, retain CRAM across mode selection and use nibble levels 0,5,10,15 for SMS-format writes. This selects among the cited models until there is a panel capture. `VDP specification` (`crates/top-vdp/src/sms/mod.rs`).
