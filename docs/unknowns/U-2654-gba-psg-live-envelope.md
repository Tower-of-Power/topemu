---
system: gba
component: "Native live envelope and DAC gate timing"
question: "When do native NRx2 changes affect current volume, and can a new envelope write wake a channel whose DAC was disabled?"
impact: unrated
filed_from: "[GBA sound specification](../../crates/top-core/src/gba/sound.rs) (S-GBA-SOUND #470)"
---
# U-2654 — Native live envelope and DAC gate timing

**Question.** When do native NRx2 changes affect current volume, and can a new envelope write wake a channel whose DAC was disabled?

**Why it matters.** Native software can use active envelope writes for modulation instead of retriggering.

**What the references say.** The shared GB header records silicon-specific live envelope behavior. NanoBoyAdvance native pulse/noise writes change envelope parameters and disable the generator when the DAC gate clears. Its trigger resumes generation when that gate is enabled (single-source, pinned quad_channel.cc:97–127 and noise_channel.cc:117–150).

**How it could be settled.** Write NRx2 around the 64 Hz envelope step, including period 0 and DAC-disable/re-enable pairs with and without trigger. Observe channel flags and PWM.

**Current implementation choice.** Update native envelope parameters, gate off when the DAC enable expression clears, and require a new trigger to restart a disabled channel. CH4 is silent from its trigger until the first LFSR clock.

Reference revisions and line numbers are in the [sound spec](../../crates/top-core/src/gba/sound.rs) and [native PSG spec](../../crates/top-gb-apu/src/lib.rs).
