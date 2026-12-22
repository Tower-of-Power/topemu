---
system: sms / gg
component: "NTSC extended height"
question: "What H/V sequence, sync waveform and IRQ timing actually repeat after selecting 240 lines on NTSC SMS2 or GG?"
impact: medium
impact_note: "240-line timing"
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0402 — Counter period and sync in NTSC 240-line selection

**Question.** What H/V sequence, sync waveform and IRQ timing actually repeat after selecting 240 lines on NTSC SMS2 or GG?

**Why it matters.** A fabricated stable frame or wrong terminal count can keep software waiting for an interrupt indefinitely.

**What the references say.** MacDonald §11 reports rolling output on the switched NTSC SMS2 and lists 00–FF then 00–06 (hw-measured report, but 263 samples inclusively). ares uses 262 physical lines and returns the low byte, ending at 05 (single-source). Bock's V-counter tests confirm the bad display. MacDonald's follow-up reports an IRQ after wrap to zero. The GG LCD wiki reports a frozen display (single-source for the broader GG claim). [MacDonald](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20Master%20System%20VDP%20documentation.txt), [Bock’s counter runs](https://www.smspower.org/forums/1489-VCounterStuff), [GG LCD](https://www.smspower.org/Development/GGLCD).

**Implementation evidence.** [`ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/io.cpp:1-17`](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/io.cpp#L1-L17), [`ref: ares-emulator/ares@99a40a486770:ares/ms/vdp/vdp.cpp:170-182`](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/vdp.cpp#L170-L182).

**How to settle it.** Log $7E once per HSYNC with an external line index for several repetitions, including any IRQ at wrap. Vary entry phase. Record sync, LCD line drive on GG, and recovery after restoring 192. Identify die and oscillator on each capture.

**Current implementation choice.** For demo NTSC 240, run the provisional 262-line low-byte sequence through $05 and withhold a stable new picture. Use a frame IRQ at the wrap on SMS2. Hold the native GG LCD image. The test target is the observed failure to produce a stable new picture. Endpoint and recovery on hardware remain open. `VDP specification` (`crates/top-vdp/src/sms/mod.rs`).
