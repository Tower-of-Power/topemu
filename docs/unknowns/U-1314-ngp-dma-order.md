---
system: ngp
component: "DMA arbitration boundary"
question: "Can terminal count interrupt before the next opcode and how do same-tick requests arbitrate?"
impact: high
impact_note: "raster writes and CPU ordering"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1314 · DMA arbitration boundary

**Question.** Can terminal count interrupt before the next opcode and how do
same-tick requests arbitrate? Can DMA transfer during HALT and can completion wake it?

**Why it matters.** High — raster writes and CPU ordering.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
Official [1] pp. 14, 21, 23–28 defines channel order, consumption and clock
gates. DMA start cannot wake the CPU. The wake table omits INTTC despite its
ordinary maskable priority. [2] rechecks before instruction issue but can sort
by vector. Its common HALT loop transfers and wakes even before terminal count.
[3] checks HDMA after timers. [5] enters completion directly.
[6] can also enqueue the original request.

**How it could be settled.** Arm two one-unit channels with source and channel
priorities reversed. Have both overwrite one RAM marker and the next opcode change
another. Log both in each completion handler. Repeat with DI. In each HALT
mode trigger two HBlank transfers, mask and unmask INTTC in separate runs,
and trace writes and opcode fetches before an independent NMI wake.

**Current implementation choice.** Follow [1] for channel priority,
masking and exclusion of DMA start as a wake source. Use single-source (ares)
[2] for re-arbitration before the next opcode. Provisionally transfer in RUN
without leaving HALT, then wake only for a serviceable completion or independent
wake source. In IDLE and STOP neither transfer nor wake on DMA or INTTC.

**Gear during DMA.** Does a write to `$80` reprice later beats of the
same unit? MCU1 latches the byte at its strobe and defers the CPU divider
change to the last effect of the unit. This keeps the original divider
through every split beat and gives the post-unit poll the new phase.
Compare the final two strobes and first following fetch of a long transfer
to `$80` at two different gear settings on hardware.

**DMA after a late clear (MCU1).** Once a request has been sampled for a micro-DMA route, MCU1 still performs that one unit even if software clears or replaces the request before the unit starts. This differs from the vectored path, which falls back to `$28` when the request is withdrawn. Provisional.

**INT0 as both DMA source and wake (MCU1).** When INT0 is the selected DMA source during HALT RUN, the same pending request feeds the unit and also releases HALT through `int0_wake`. Provisional.

The staged gear change above departs from ADR-0019's "use the new period from the next start" for the remaining beats of the unit; this unknown governs that case.
