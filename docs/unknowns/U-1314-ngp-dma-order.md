<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1314 · DMA arbitration boundary

**Question.** Can terminal count interrupt before the next opcode and how do
same-tick requests arbitrate?

**Why it matters.** High — raster writes and CPU ordering.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L437).
Official [1] pp. 10–16, 21, 23 gives channel order, consumption and HALT exclusion.
[2] rechecks before instruction issue but can sort by vector. [3] checks HDMA after
timers. [5] enters completion directly. [6] can also enqueue the original request.

**How it could be settled.** Arm two one-unit channels with source and channel
priorities reversed. Have both overwrite one RAM marker and the next opcode change
another. Log both in each completion handler. Repeat with DI and HALT.

**Current implementation choice.** Spec only. Follow [1] for channel priority,
masking and HALT. Single-source (ares) [2] for re-arbitration before issuing another
opcode.
