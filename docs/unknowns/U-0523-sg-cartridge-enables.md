---
system: sg1000 / sc3000
component: "SG cartridge and RAM enables"
question: "Which chip enables win on overlapping cartridge and board RAM or ROM?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0523 · Which chip enables win on overlapping cartridge and board RAM or ROM?

**Why it matters.** Alias writes can corrupt independent bytes. An OMV may boot a different device depending on cartridge presence.

**Evidence.** [MAME cartridge models](https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/bus/sega8/rom.cpp#L458-L478) assume repeated Othello RAM. Lines 653–711 question the owner of the Dahjee A upper KiB. [MEKA mapper descriptions](https://github.com/ocornut/meka/blob/master/meka/meka.nam) describe 2 KiB there. The [OMV driver](https://github.com/mamedev/mame/blob/14a711c3e117/src/mame/sega/sg1000.cpp#L174-L193) explicitly assumes cartridge priority. All are `single-source` hypotheses.

For short plain ROMs, [MacDonald's SC notes](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20SC-3000%20hardware%20notes.txt) §3 trace Safari Hunting's ROM enable only at $0000–3FFF (`hw-measured` for that board). Other [split boards](https://www.smspower.org/forums/18196-SG100040KMapping) reportedly repeat a chip (`single-source`). MAME's [16 KiB bank reader](https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/bus/sega8/rom.cpp#L403-L418) describes its Sega mapper model. None establishes a universal alias or the physical byte read in a hole. The default plain loader returns $FF past EOF through $BFFF by project policy.

**How to settle it.** Probe ROM enable and D7:0 just past the populated extent and at subsequent 16 KiB boundaries on identified short boards. Trace enables on identified boards during reads/writes. Probe Othello at $8000/$8800, Dahjee A at $C000/$C400/$C800 on SG and SC, and OMV onboard select with a partially decoded cartridge inserted.

**Current choice.** Use named board profiles. Mirroring and arbitration beyond verified windows are unknown. Stage 1 only. No implementation or hack introduced.
