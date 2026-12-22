---
system: sms / gg
component: "VDP mode selection"
question: "Which addresses and pixels do the four mixed legacy selections and the invalid text selections generate on each Sega VDP, including nonstandard R3/R4 masks?"
impact: medium
impact_note: "mixed-mode rendering"
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0408 — Undocumented mode combinations and legacy address masks

**Question.** Which addresses and pixels do the four mixed legacy selections and the invalid text selections generate on each Sega VDP, including nonstandard R3/R4 masks? On SMS1, do the proposed R3/R4 gates operate on separate plane pairs in ordinary Mode 4?

**Why it matters.** A 224-line program on SMS1 can retain 192-line counters yet show corrupted glyphs. Aliased legacy pattern banks change which tiles appear.

**What the references say.** TI §2.4 defines four standard modes (official). MacDonald's early table and the later version reproduced in the Franky manual differ for SMS1 M4+M1. The later account describes text-cell repetition and limited scroll (single-source). The SMS Power! mode table agrees with the later decode. MacDonald §15 describes revision-dependent address masking, but does not publish per-fetch traces for these selections. [TI data manual](https://peacockmedia.software/tms/TMS9918datasheet.pdf), [MacDonald](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20Master%20System%20VDP%20documentation.txt), [Later mode table](https://supersoniqs.com/wp-content/uploads/2009/11/franky-9.pdf#page=20), [SMS Power! mode table](https://www.smspower.org/Development/Modes).

In ordinary Mode 4 MacDonald §7 calls R3/R4 inert. SMS Power! specifies masks on the SMS1 pattern fetches for planes 0/1 and 2/3 respectively. MacDonald’s later note on that page calls for tests. This is a separate question from their use as legacy table registers (`single-source` for each account). [Register diagrams](https://www.smspower.org/Development/VDPRegisters), [MAME fetch model](https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1024-L1107).

**Implementation evidence.** [`ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:1549-1586`](https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1549-L1586).

**How to settle it.** Load distinguishable names, colour bytes, glyphs and sprites into each page. Sweep all mode bits, R3/R4, and scrolling with distinct CRAM banks. Record source-address probes, status and visible output for each chip and mixed selection. In ordinary SMS1 Mode 4, clear one R3 or R4 gate at a time with four separately identifiable planes.

**Current implementation choice.** Use the later height selection table. The two demo chips ignore R3/R4 in Mode 4. Keep SMS1 plane-pair gating provisional and keep unsupported mixed legacy fetches open. `VDP specification` (`crates/top-vdp/src/sms/mod.rs`).

**Standard legacy renderer.** Nonstandard Graphics II table selections provisionally gate the offset with the lower two R4 bits on A12–A11 and the lower seven R3 bits on A12–A6. Each register's A13 selection is independent. Measure the addresses on each Sega revision before treating these gates as confirmed. The text field is provisionally centred with an eight-dot margin on either side. Mixed M4-clear selections emit blank; the existing unsupported Mode 4 selections keep their prior handling.
