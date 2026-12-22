---
system: md / pbc
component: "VDP byte port"
question: "On a Mega Drive in SMS mode, where does the next byte written to $BE go after a valid code-10 register command at $BF?"
impact: medium
impact_note: palette or tile corruption
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0411 — PBC data writes after a register command

**Question.** On a Mega Drive in SMS mode, where does the next byte written to $BE go after a valid code-10 register command at $BF?

**Why it matters.** Software that omits an intervening address command could change a palette entry or overwrite tile memory.

**What the references say.** MacDonald §13 assigns CRAM writes to codes 10 and 11. Genesis Plus GX retains code 10 after the register command. MAME accepts code 10 for CRAM but clears the code after an in-range register write. Each account is single-source for this sequence. [MacDonald §13][CM], [Genesis Plus GX control][PBC-GX] and [data][PBC-data], [MAME control and data ports][Port-M].

**How to settle it.** On a named MD/PBC, seed distinct VRAM and palette values. Issue an in-range register command followed immediately by one data byte. Compare VRAM readback and the displayed palette entry with a run omitting the data write.

**Current implementation choice.** Retain code 10 and write CRAM on PBC. SMS2 and native GG route that write to VRAM. `VDP comparison` (`crates/top-vdp/src/sms/mod.rs`).

[CM]: https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20Master%20System%20VDP%20documentation.txt
[Port-M]: https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L707-L953
[PBC-GX]: https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/vdp_ctrl.c#L919-L960
[PBC-data]: https://github.com/ekeeke/Genesis-Plus-GX/blob/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0/core/vdp_ctrl.c#L2634-L2685
