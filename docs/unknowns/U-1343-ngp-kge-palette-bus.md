---
system: ngp
component: "Palette byte accesses and output latency"
question: "How do color palette byte access and DAC output timing behave?"
impact: medium
impact_note: raster palette changes
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1343 · Palette byte accesses and output latency

**Question.** What values do byte transactions on K2GE RGB RAM return or commit, and what is the
exact delay from an aligned word write to changed RGB output?

**Why it matters.** Raster palette changes require a stable commit time and may expose byte-lane
behavior.

**Evidence.** Reference numbers refer to the [K1GE/K2GE
spec](../../crates/top-k2ge/src/lib.rs#L1).
SNK specifies aligned 16-bit palette access with immediate effect and zero extra waits. It calls
8-bit access unreliable (official [2] §4-15). ares and MAME update each byte independently and
mask the upper nibble ([7], `kge/memory.cpp:242–269`, [8], `k1ge.cpp:134–149`). Mednafen stores
raw bytes and renders whole lines ([9], `gfx.cpp:135–157,245–246,302–305`).

**Current choice.** Treat aligned words as the supported interface and the palette as live
during output. Use the ares byte behavior as a deterministic fallback for access outside SNK's
guarantee.

**Experiment.** Compare even and odd byte writes and reads against aligned words. Sweep bus
phase across a solid test line and capture the LCD RGB transition. Include both foreground banks
and the window table.
