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

**Current implementation choice.** Spec only. Follow [1] for channel priority,
masking and exclusion of DMA start as a wake source. Use single-source (ares)
[2] for re-arbitration before the next opcode. Provisionally transfer in RUN
without leaving HALT, then wake only for a serviceable completion or independent
wake source. In IDLE and STOP neither transfer nor wake on DMA or INTTC.
