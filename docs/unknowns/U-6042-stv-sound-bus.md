---
system: arcade
component: "ST-V Sound memory and reset wiring"
question: "Is the upper 512 KiB populated, which sound CPU accesses receive an acknowledge and how do PDR2 bits 3 and 4 reset the pair?"
impact: high
impact_note: "Sound startup and sample addressing"
filed_from: "[ST-V study](../research/stv/README.md) §2"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6042 — ST-V Sound memory and reset wiring

**Question.** Is the upper 512 KiB populated, which sound CPU accesses
receive an acknowledge and how do PDR2 bits 3 and 4 reset the pair?

**Why it matters.** A missing acknowledge can stop the sound CPU. Extra
sample RAM and a reset of only one chip give different playback after the
same transfer.

**Evidence** ([source key](../research/stv/README.md#references))

M 37–38,1075,1119–1128,1172–1180,1228 and MS 205–216 (single-source) expose
1 MiB, cite Stress Busters and use bit 4. DS 351–372 and DA 423–548
(single-source) discard upper writes, read zero there and give ST-V an
all-ones response for aligned 200000–7FFFFF sound CPU accesses. I 486–526
also observes bit 3.

**How to settle it.** Identify the RAM parts. With the CPU held, write
distinct lower and upper patterns via SH-2. Then read from sound code and
observe chip selects and acknowledge. Vary each pin separately while a
sustained synthetic slot and a CPU counter are active.

**Current choice.** No ST-V driver yet. Begin with 512 KiB, the D group’s
two distinct upper responses and both pins low to run. Keep reset edges
separate from SMPC sound commands.
