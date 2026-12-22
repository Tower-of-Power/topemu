---
system: gba
component: "GBA analog bias and output response"
question: "How do AGB hardware revisions translate the PWM duty and bias to analog level, especially with master sound disabled?"
impact: unrated
filed_from: "[GBA sound specification](../../crates/top-core/src/gba/sound.rs) (S-GBA-SOUND #470)"
---
# U-2652 — GBA analog bias and output response

**Question.** How do AGB hardware revisions translate the PWM duty and bias to analog level, especially with master sound disabled?

**Why it matters.** DC transients, mute and unmute clicks, and comparison of captures from the speaker and headphone jack.

**What the references say.** GBATEK describes the external low-pass path and says bias still works with master off. NanoBoyAdvance centers on 512 and mutes host samples when off. Mesen2 removes a different DC baseline and runs a host filter (each single-source).

**How it could be settled.** Record the PWM pin and headphone output together through bias sweeps, power toggles and steady multitone playback on documented hardware revisions.

**Current implementation choice.** Canonical PCM is the fixed-midpoint, integer projection of the enabled digital path. Analog filtering belongs to presentation.

Reference revisions and line numbers are in the [sound spec](../../crates/top-core/src/gba/sound.rs) and [native PSG spec](../../crates/top-gb-apu/src/lib.rs).
