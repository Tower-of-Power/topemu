---
system: gg
component: "Palette write latch"
question: "Does the saved red/green byte share the read-data buffer, and what happens after an intervening VRAM access or successive odd palette writes?"
impact: medium
impact_note: colour updates
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0409 — GG colour latch across intervening accesses

**Question.** Does the saved red/green byte share the read-data buffer, and what happens after an intervening VRAM access or successive odd palette writes? Which byte does the first data read after an odd commit return?

**Why it matters.** The next odd write could silently commit different red and green values to a palette entry.

**What the references say.** GG manual pp. 19–20 specifies the normal even/odd commit (official). MacDonald §5 permits an intervening address command (single-source). MAME uses a general buffer when committing. ares keeps a distinct colour latch. Genesis Plus GX stages the assembled colour word in the read buffer after an odd write, leaving the previously latched red/green in its low byte (single-source for each model). No inspected source gives a chip trace resolving the disagreement. [MacDonald](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20Master%20System%20VDP%20documentation.txt), [Sega GG manual](https://www.smspower.org/Development/GGOfficialDocs).

**Implementation evidence.** [`ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:791-808`](https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L791-L808), [`ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1930-1949`](https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1930-L1949), [`ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/io.cpp:62-84`](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/io.cpp#L62-L84), [`ref: ekeeke/Genesis-Plus-GX@2499cd3e3d1d:core/vdp_ctrl.c:2986-3028`](https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/vdp_ctrl.c#L2986-L3028).

**How to settle it.** Prime red/green with an even write. Separately insert a VRAM read, a VRAM write or a second odd write before an odd-address commit to another palette entry. Read the data port immediately after an odd commit in a separate run. Compare the echoed byte and displayed colours with safe VBlank spacing on each GG ASIC family.

**Current implementation choice.** For native GG use a red/green latch independent of the VRAM read buffer. Preserve it across VRAM accesses and consecutive odd writes. On an odd commit echo the full CPU byte in the port read buffer. These choices select the ares model for the disputed cases. `VDP specification` (`crates/top-vdp/src/sms/mod.rs`).
