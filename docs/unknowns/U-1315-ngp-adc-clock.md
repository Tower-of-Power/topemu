---
system: ngp
component: "ADC conversion clock"
question: "How do gear, repeat and scan affect ADC duration and request timing?"
impact: medium
impact_note: battery reporting and polling
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1315 · ADC conversion clock

**Question.** How do gear, repeat and scan affect ADC duration and request timing?

**Why it matters.** Medium — battery reporting and polling.

**What the references say.** Numbers refer to the [MCU
specification](../../crates/top-core/src/ngp/mcu.rs#L497).
Official [1] pp. 149–152 gives 160/320 states per sample and recommends masking
repeat. [2] counts master ticks for one selected input. [3] also posts repeated
completions.

**How it could be settled.** Measure busy in raster ticks for slow and fast, one
through four channels and two gears. Log pending before and after low and high reads
in single and repeat modes.

**Current implementation choice.** BOOTIO1 uses the documented scan order and
read effects, single-source (ares) [2] 160/320 master ticks per channel
independent of gear and a completion request per repeated sequence. While
busy, only cancellation of repeat takes effect. Verify writes during a scan
and which channel clears pending after a change of selection on hardware.
