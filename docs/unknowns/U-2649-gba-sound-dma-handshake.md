---
system: gba
component: "Sound DMA pending requests and channel routing"
question: "How are repeated assertions handled while activation or a burst is outstanding, and does switching the programmed destination alter request routing?"
impact: unrated
filed_from: "[GBA sound specification](../../crates/top-core/src/gba/sound.rs) (S-GBA-SOUND #470)"
---
# U-2649 — Sound DMA pending requests and channel routing

**Question.** How are repeated assertions handled while activation or a burst is outstanding, and does switching the programmed destination alter request routing?

**Why it matters.** Very short timer periods, interrupt timing and unusual DMA1/DMA2 configurations.

**What the references say.** NanoBoyAdvance requests by fixed DMA channel, schedules activation two ticks later and accesses the programmed destination. Its activation scheduler has no explicit coalescing guard. GBATEK describes FIFO destinations and DMA priority without these latch details (each single-source).

**How it could be settled.** Block a sound DMA with DMA0 and issue several drain clocks before granting it. Compare IRQ count and burst addresses, with destinations swapped and with one destination outside sound I/O.

**Current implementation choice.** Coalesce requests until the current activation or burst completes. Requests target DMA1 for A and DMA2 for B, and transfers use the programmed aligned destination.

Reference revisions and line numbers are in the [sound spec](../../crates/top-core/src/gba/sound.rs) and [native PSG spec](../../crates/top-gb-apu/src/lib.rs).
