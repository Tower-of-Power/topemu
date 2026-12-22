---
system: ngp
component: "Reset domains and RAM retention"
question: "What survives software reset and what is visible at cold boot?"
impact: medium
impact_note: boot and reset state
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1344 · Reset domains and RAM retention

**Question.** What does writing `$52` to `$87E0` reset on K2GE and which RAM, latches and signal
phases persist on either chip? Which values can software observe before BIOS graphics setup?

**Why it matters.** Cold boot and graphics resets can expose different IRQ enables, visible
shade defaults and stale RAM.

**Evidence.** Reference numbers refer to the [K1GE/K2GE
spec](../../crates/top-k2ge/src/lib.rs#L1).
SNK lists K1GE register reinitialization and undefined K2GE color RAM at reset (official [1]
§3-10, [2] §4-15, [4]). ares resets timing/IRQ state only for the command, distinct from its
power-up initialization ([7], `kge/memory.cpp:170–172`, `kge/kge.cpp:89–103`). Mednafen resets
its registers and preserves video RAM for the command ([9], `gfx.cpp:35–77,292–297`). MAME and
Mednafen reset interrupt enables to zero at device reset, while ares sets both ([8],
`k1ge.cpp:459–497`, [9], `gfx.cpp:59–63`, [7], `kge/kge.hpp:165–173`).

**Current choice.** Use the SNK register table where explicit, including the K1GE reset command.
Seed undefined power-on RAM with zero, following ares. Keep K2GE soft reset and per-chip
retention open.

**Implemented (#333).** `$87E0 = $52` restores the register defaults (window, outside index, sprite
offset, plane order, scroll, shade LUTs, background, LED, REF and the interrupt enables) on both
chips. RAM, the RGB palette, the sprite selectors and MODE are untouched. Any other value is ignored.
Power-on RAM is zero except the register defaults of quirk 1.

**Experiment.** Fill tile RAM, maps, sprite memory, palette RAM and display registers with
distinguishable sentinels. Compare register reads and LCD/IRQ traces after the software command,
board reset and cold power-on before ordinary BIOS setup.
