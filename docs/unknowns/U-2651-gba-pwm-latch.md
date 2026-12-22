---
system: gba
component: "PWM quantizer, rate changes and coincident edges"
question: "When does a resolution change take effect, and which input state is seen when a timer pop, PSG edge or bus write lands on a PWM latch tick?"
impact: unrated
filed_from: "[GBA sound specification](../../crates/top-core/src/gba/sound.rs) (S-GBA-SOUND #470)"
---
# U-2651 — PWM quantizer, rate changes and coincident edges

**Question.** When does a resolution change take effect, and which input state is seen when a timer pop, PSG edge or bus write lands on a PWM latch tick?

**Why it matters.** Resolution modulation and timer-driven PCM at integer multiples of the PWM rate.

**What the references say.** GBATEK describes high-bit truncation. Mesen2 masks after clipping. NanoBoyAdvance changes cadence on the next mixer event and exports the clamped input without clearing low bits. The host samples are not direct PWM measurements.

**How it could be settled.** Capture the AGB PWM pin while writing BIAS resolution and injecting timer/register transitions at every tick around a latch. Count high clocks and compare phase before and after each write.

**Current implementation choice.** Use high bits of the clamped input for duty, retain the pending event on mode changes, and use oscillator/timer edges before PWM and bus effects after it for ties.

Reference revisions and line numbers are in the [sound spec](../../crates/top-core/src/gba/sound.rs) and [native PSG spec](../../crates/top-gb-apu/src/lib.rs).
