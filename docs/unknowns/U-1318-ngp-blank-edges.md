---
system: ngp
component: "Blanking polarity and capture"
question: "Which blank transitions reach TI0 and INT4, including at wrap, and do shared pins latch captures?"
impact: high
impact_note: "scanline effects and frame IRQ"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1318 · Blanking polarity and capture

**Question.** Which blank transitions reach TI0 and INT4, including at wrap, and do
shared pins latch captures?

**Why it matters.** High — scanline effects and frame IRQ.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
Official [1] pp. 20, 95–104 specifies the pin detectors. [2] drives active-low blank
and bypasses capture inputs. [3] asserts VBlank high and strobes TI0 at line starts.
[5] dispatches at VBlank entry. [4] FF2454 selects falling INT4.

**How it could be settled.** Use T0 compare one and DMA raster samples to RAM.
Alternate T4 capture mode 1 and 2, inspect CAP1/2 and ISR scanlines, and toggle
enables inside blank. Repeat with a short frame and Z80 INT5 pulses.

**Current implementation choice.** Spec only. Single-source (ares) [2] for line
polarity, wrap and direct routing. Do not synthesize extra capture events absent
evidence.

**Capture versus count on the same edge (MCU1).** When an external TI4/TI6 edge both clocks the counter and triggers a capture, MCU1 latches the capture first, so the capture sees the count from before that edge. Provisional; settle with a hardware capture on a single shared edge.
