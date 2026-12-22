---
system: gba
component: "FIFO reset, pipe and sample hold"
question: "Does the reset strobe, queue overflow or master disable clear a partially consumed playback word or the held DAC sample? What does an empty pop output?"
impact: unrated
filed_from: "[GBA sound specification](../../crates/top-core/src/gba/sound.rs) (S-GBA-SOUND #470)"
---
# U-2647 — FIFO reset, pipe and sample hold

**Question.** Does the reset strobe, queue overflow or master disable clear a partially consumed playback word or the held DAC sample? What does an empty pop output?

**Why it matters.** A reset between samples or an underrun can leak a tail or add an audible step.

**What the references say.** NanoBoyAdvance resets the queue but keeps the pipe and hold and sets the hold to zero on a fully empty pop. Mesen2 clears the pipe on FIFO reset and retains the hold on empty (each single-source).

**How it could be settled.** Play a signed ramp and issue each reset operation after one byte. Observe both output through the next four clocks and behavior after a pause/re-enable.

**Current implementation choice.** Preserve pipe and hold on soft clears and use zero on an empty pop. Hard reset initializes all three states deterministically.

Reference revisions and line numbers are in the [sound spec](../../crates/top-core/src/gba/sound.rs) and [native PSG spec](../../crates/top-gb-apu/src/lib.rs).
