---
system: gba
component: "e-Reader capture timing, polarity and line overwrite"
question: "What is the line period at each camera mode, how do overrun, resync and gating behave, and what waveform does the PGA deliver for a known black/white edge?"
impact: unrated
filed_from: "e-Reader spec (#475)"
---
# U-2667 — e-Reader capture timing, polarity and line overwrite

**Question.** What is the line period at each camera mode, how do overrun, resync and gating behave, and what waveform does the PGA deliver for a known black/white edge?

**Why it matters.** Software may leave ready uncleared, poll instead of using DMA or change intensity boundaries mid-frame. The camera and LED clock relationship determines whether a model stays synchronized with the guest.

**What the references say.** GBATEK documents ready, Game Pak IRQ and black as a cleared scanline bit. It warns that slow transfers can lose a line. The pinned mGBA source delivers lines on register writes and emits a set bit for synthetic black RAW dots. Neither reference provides a measured line schedule for the supported boards.

**How it could be settled.** Capture PHI, camera sync, LED and IRQ with a fixed black/white target. Vary blanking and resync and delay DMA or ready acknowledgements. Compare window contents and extrema with the resulting trace.

**Current implementation choice.** Use acknowledgement-driven line delivery, GBATEK bus polarity and a synthetic constant-speed swipe in camera coordinates. The model respects bus-cycle order and latches LED and timing registers.
