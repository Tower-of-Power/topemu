---
system: gba
component: "Reserved PSG gain setting"
question: "What digital PSG gain does SOUNDCNT_H[1:0] = 3 select on AGB hardware?"
impact: unrated
filed_from: "[GBA sound specification](../../crates/top-core/src/gba/sound.rs) (S-GBA-SOUND #470)"
---
# U-2650 — Reserved PSG gain setting

**Question.** What digital PSG gain does SOUNDCNT_H[1:0] = 3 select on AGB hardware?

**Why it matters.** Software can write all ones during a probe or momentarily select the reserved ratio during a live mix.

**What the references say.** GBATEK marks the ratio prohibited. NanoBoyAdvance mutes PSG at code 3. Mesen2 applies a gain based on the numeric code and does not mute (each single-source).

**How it could be settled.** Route one sustained PSG channel and a distinct FIFO tone. Toggle all four codes and measure their relative amplitudes per side.

**Current implementation choice.** Mute the PSG contribution for code 3 and keep the FIFO contribution.

Reference revisions and line numbers are in the [sound spec](../../crates/top-core/src/gba/sound.rs) and [native PSG spec](../../crates/top-gb-apu/src/lib.rs).
