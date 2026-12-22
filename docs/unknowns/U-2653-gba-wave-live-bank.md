---
system: gba
component: "Native wave bank selection and live writes"
question: "Does a 64-sample retrigger always start in bank zero and how does a live bank/dimension write interact with the current fetch?"
impact: unrated
filed_from: "[GBA sound specification](../../crates/top-core/src/gba/sound.rs) (S-GBA-SOUND #470)"
---
# U-2653 — Native wave bank selection and live writes

**Question.** Does a 64-sample retrigger always start in bank zero and how does a live bank/dimension write interact with the current fetch?

**Why it matters.** Streaming new wave data into the CPU-visible bank during playback.

**What the references say.** NanoBoyAdvance restarts 64-sample phase at bank zero and toggles the visible bank after 32 nibbles. GBATEK describes the opposite-bank access rule and automatic bank changes, with less detail about edge timing.

**How it could be settled.** Use distinctive ramp patterns in both banks and record CPU window reads and audio samples when changing bank and dimension around fetch 32 and retrigger.

**Current implementation choice.** Use the NanoBoyAdvance fetch order and trigger bank, and apply live bank writes to subsequent fetches without restarting phase. Gain applies to the latched nibble as soon as it is written. A retrigger holds the previous nibble until its first fetch, and a channel that has not fetched since power-on is silent.

Reference revisions and line numbers are in the [sound spec](../../crates/top-core/src/gba/sound.rs) and [native PSG spec](../../crates/top-gb-apu/src/lib.rs).
