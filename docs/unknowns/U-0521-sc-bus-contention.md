<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0521 · What does the SC CPU sample when multiple or zero devices drive a read?

**Why it matters.** Reads from aliases can advance the VDP and expose bus history.

**Evidence.** [SC service manual](https://manuals.plus/m/4b9d3d135ea75460aa97ebe3b9a98b7b377636a762f8f276589c4dc070de717d.pdf) §2-9 establishes simultaneous enables (`official`). [MacDonald](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20SC-3000%20hardware%20notes.txt) §4 observed corrupted PPI values and refresh-related residue (`hw-measured` for his test). [MAME](https://github.com/mamedev/mame/blob/14a711c3e117/src/mame/sega/sg1000.cpp#L284-L309) combines responders with AND (`single-source`).

**How to settle it.** Drive complementary VDP/PPI test patterns and sample data pins at /RD release. Vary refresh address, preceding instruction and cartridge pull-ups on an identified board.

**Current choice.** Preserve every selected strobe. [HACK-0017](../hacks/HACK-0017-sc-bus-read.md) supplies $FF on float and combines overlapping reads with AND under ADR-0015 Q-13. The electrical result remains unknown.
